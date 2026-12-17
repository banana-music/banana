//! The Apple worker: one thread that owns the Apple engine and the catalog. It takes the router's Apple requests and the
//! helper's notices, and hands Apple events and log lines back to the core thread.
//!
//! * Player commands go to the [`AppleEngine`]; its upcoming-item lookups and the page's searches go to the [`Catalog`],
//!   one storefront read first when the storefront is not known yet.
//! * Sign in sends `authorize`, which the router queues only for a click that carried the current one-shot value. Sign out
//!   sends `signOut`.
//! * A sign-in reads the storefront for the account evidence. There is no library read path yet, so the library
//!   fingerprint is unknown, and the router treats every later sign-in as a possible account switch (it fails closed).
//! * Only the current Apple item gets art: one fetch per image at a time, off this thread, into the desktop's in-memory
//!   store, reported as an `/art/` path.
//! * W9: after `Recovering` or `Unavailable` the supervisor's new diagnostics lines go to the local log, never to an event.
//! * Logs carry names and codes only. A notice, a helper message or a response is never formatted into a log line.

use super::catalog::{Catalog, CatalogError, MAX_SEARCH_LIMIT, Pending};
use super::engine::{AppleEngine, EngineOut, HelperPort};
use crate::art::{ArtKind, MemoryArt};
use banana_api::apple_json::SongList;
use banana_apple::art::{ArtFetcher, MAX_ART_BYTES, sniff};
use banana_apple::machine::Status;
use banana_apple::protocol::{ArtworkUrl, AuthState, Command as HelperCommand, Event, NowPlaying};
use banana_apple::supervisor::Notice;
use banana_core::account::AccountEvidence;
use banana_core::ids::{CatalogId, EntryId, StorefrontId};
use banana_core::player::WindowRev;
use banana_host::{AppleAccount, AppleEvent, AppleRequest};
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

/// How often the worker looks at its waiting catalog requests and the engine's scrub timer.
const POLL: Duration = Duration::from_millis(50);

/// Messages into the worker.
#[derive(Debug)]
pub(crate) enum WorkerMsg {
    Requests(Vec<AppleRequest>),
    /// A notice the catalog did not take (everything but its own answers).
    Notice(Notice),
    /// An art fetch finished: the route path, or `None` when the image could not be used.
    Art {
        entry: EntryId,
        source: String,
        path: Option<String>,
    },
    Stop,
}

/// What the worker hands to the core thread.
#[derive(Debug, PartialEq)]
pub(crate) enum WorkerOut {
    Event(AppleEvent),
    /// A line for the local log only (stderr), never for the page.
    Log(String),
}

/// Downloads, checks and stores artwork. The real one is the banana-apple fetcher with the desktop's in-memory store.
pub(crate) struct ArtPipe {
    pub(crate) fetcher: Arc<dyn ArtFetcher>,
    pub(crate) store: Arc<MemoryArt>,
}

impl ArtPipe {
    /// The image's `/art/` path, or `None` when it could not be fetched or is not a JPEG or PNG within the size limit.
    fn fetch(&self, url: &ArtworkUrl) -> Option<String> {
        let bytes = self.fetcher.fetch(url).ok()?;
        if bytes.len() as u64 > MAX_ART_BYTES {
            return None;
        }
        let kind = match sniff(&bytes)? {
            banana_apple::art::ArtKind::Jpeg => ArtKind::Jpeg,
            banana_apple::art::ArtKind::Png => ArtKind::Png,
        };
        Some(self.store.insert(url.as_str(), kind, bytes))
    }
}

/// A catalog request waiting for its answer.
enum Waiting {
    Storefront(Pending<StorefrontId>, AfterStorefront),
    Search(u32, Pending<SongList>),
    Lookup(WindowRev, Vec<(EntryId, String)>, Pending<SongList>),
    /// The library read for the evidence of a sign-in in this storefront.
    Library(StorefrontId, Pending<Option<String>>),
}

/// What a storefront read was for.
enum AfterStorefront {
    Account,
    Search(u32, String),
    Lookup(WindowRev, Vec<(EntryId, String)>),
}

pub(crate) struct Worker<P: HelperPort> {
    engine: AppleEngine,
    port: P,
    catalog: Catalog,
    /// The supervisor's diagnostics ring, read after a failure.
    diagnostics: Box<dyn FnMut() -> Vec<String> + Send>,
    logged_diagnostics: Vec<String>,
    art: Arc<ArtPipe>,
    art_in_flight: HashSet<String>,
    /// Art threads report back through this.
    tx: Sender<WorkerMsg>,
    storefront: Option<StorefrontId>,
    waiting: Vec<Waiting>,
    signed_in: bool,
    clock: Instant,
}

/// The lines of `new` that come after what `old` already showed: the ring only grows at its end and drops its oldest lines.
fn unseen<'a>(old: &[String], new: &'a [String]) -> &'a [String] {
    let overlap = (0..=old.len().min(new.len()))
        .rev()
        .find(|&k| old[old.len() - k..] == new[..k])
        .unwrap_or(0);
    &new[overlap..]
}

/// The name of a catalog error for the log: the variant only.
fn error_name(error: &CatalogError) -> &'static str {
    match error {
        CatalogError::InvalidRequest => "invalid request",
        CatalogError::TooManyInFlight => "too many in flight",
        CatalogError::NotReady => "not ready",
        CatalogError::Unwritable => "unwritable",
        CatalogError::Busy => "busy",
        CatalogError::Timeout => "timeout",
        CatalogError::Stopped => "stopped",
        CatalogError::ResponseFiltered => "response filtered",
        CatalogError::ResponseTooLarge => "response too large",
        CatalogError::RequestBlocked => "request blocked",
        CatalogError::RateLimited => "rate limited",
        CatalogError::Unauthorized => "unauthorized",
        CatalogError::Forbidden => "forbidden",
        CatalogError::NotFound => "not found",
        CatalogError::Server => "server",
        CatalogError::Failed => "failed",
        CatalogError::Helper(_) => "helper error",
        CatalogError::Decode => "decode",
    }
}

/// A catalog refusal that asking again later can fix.
fn is_busy(error: &CatalogError) -> bool {
    matches!(
        error,
        CatalogError::TooManyInFlight | CatalogError::Busy | CatalogError::RateLimited
    )
}

impl<P: HelperPort> Worker<P> {
    pub(crate) fn new(
        port: P,
        catalog: Catalog,
        diagnostics: Box<dyn FnMut() -> Vec<String> + Send>,
        art: ArtPipe,
        tx: Sender<WorkerMsg>,
    ) -> Self {
        Self {
            engine: AppleEngine::default(),
            port,
            catalog,
            diagnostics,
            logged_diagnostics: Vec::new(),
            art: Arc::new(art),
            art_in_flight: HashSet::new(),
            tx,
            storefront: None,
            waiting: Vec::new(),
            signed_in: false,
            clock: Instant::now(),
        }
    }

    /// Runs until `Stop`, the channel closes or the core thread is gone. Starts by reporting the card state.
    pub(crate) fn run(mut self, rx: Receiver<WorkerMsg>, mut sink: impl FnMut(WorkerOut) -> bool) {
        let mut out = vec![WorkerOut::Event(self.engine.status_event())];
        loop {
            if !out.drain(..).all(&mut sink) {
                return;
            }
            match rx.recv_timeout(POLL) {
                Ok(WorkerMsg::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(message) => self.handle(message, &mut out),
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.poll(&mut out);
        }
    }

    fn now(&self) -> Duration {
        self.clock.elapsed()
    }

    /// Before [`Worker::run`]: the developer token has `remaining` left now, for the card's early warning. The helper has
    /// not reported yet, so there is no card status to send; `run` starts with the current one.
    pub(crate) fn token_lifetime(&mut self, remaining: Duration) {
        let _ = self.engine.token_lifetime(self.now(), remaining);
    }

    pub(crate) fn handle(&mut self, message: WorkerMsg, out: &mut Vec<WorkerOut>) {
        match message {
            WorkerMsg::Requests(requests) => {
                for request in requests {
                    self.request(request, out);
                }
            }
            WorkerMsg::Notice(notice) => self.notice(notice, out),
            WorkerMsg::Art {
                entry,
                source,
                path,
            } => {
                self.art_in_flight.remove(&source);
                let current = self.engine.current_item().map(|(current, _)| current);
                if let Some(path) = path.filter(|_| current == Some(entry)) {
                    out.push(WorkerOut::Event(AppleEvent::Art { entry, path }));
                }
            }
            WorkerMsg::Stop => {}
        }
    }

    /// Timers: the engine's scrub seek and the catalog answers.
    pub(crate) fn poll(&mut self, out: &mut Vec<WorkerOut>) {
        let engine_out = self.engine.tick(self.now(), &mut self.port);
        self.engine_out(engine_out, out);
        let waiting = std::mem::take(&mut self.waiting);
        for waiting in waiting {
            self.settle(waiting, out);
        }
    }

    fn request(&mut self, request: AppleRequest, out: &mut Vec<WorkerOut>) {
        match request {
            AppleRequest::Player(command) => {
                let engine_out = self.engine.player(self.now(), command, &mut self.port);
                self.engine_out(engine_out, out);
            }
            AppleRequest::SignIn => {
                let engine_out = self.engine.sign_in(self.now(), &mut self.port);
                self.engine_out(engine_out, out);
            }
            AppleRequest::SignOut => {
                self.storefront = None;
                self.send(&HelperCommand::SignOut, out);
            }
            AppleRequest::Retry => {
                let engine_out = self.engine.retry(&mut self.port);
                self.engine_out(engine_out, out);
            }
            AppleRequest::Search { query_id, query } => {
                self.with_storefront(AfterStorefront::Search(query_id, query), out);
            }
        }
    }

    fn send(&mut self, command: &HelperCommand, out: &mut Vec<WorkerOut>) {
        if self.port.send(command).is_err() {
            out.push(WorkerOut::Log("apple command not sent".into()));
        }
    }

    fn notice(&mut self, notice: Notice, out: &mut Vec<WorkerOut>) {
        match &notice {
            Notice::Status(Status::Recovering | Status::Unavailable(_)) => {
                self.drain_diagnostics(out);
            }
            Notice::Event(received) => match &received.event {
                Event::AuthStatus(auth) => {
                    let signed_in = auth.state == AuthState::SignedIn;
                    if signed_in && !self.signed_in {
                        // A new sign-in may be another account: read its storefront for the evidence.
                        self.storefront = None;
                        self.with_storefront(AfterStorefront::Account, out);
                    }
                    if matches!(auth.state, AuthState::SignedIn | AuthState::SignedOut) {
                        self.signed_in = signed_in;
                    }
                }
                Event::NowPlaying(NowPlaying::Item(track)) => {
                    if let (Some((entry, id)), Some(url)) =
                        (self.engine.current_item(), track.artwork.as_ref())
                        && id == track.id
                    {
                        self.fetch_art(entry, url.clone(), out);
                    }
                }
                _ => {}
            },
            Notice::Status(_) | Notice::Dropped { .. } => {}
        }
        let engine_out = self.engine.notice(self.now(), notice, &mut self.port);
        self.engine_out(engine_out, out);
    }

    fn drain_diagnostics(&mut self, out: &mut Vec<WorkerOut>) {
        let lines = (self.diagnostics)();
        out.extend(
            unseen(&self.logged_diagnostics, &lines)
                .iter()
                .map(|line| WorkerOut::Log(line.clone())),
        );
        self.logged_diagnostics = lines;
    }

    fn fetch_art(&mut self, entry: EntryId, url: ArtworkUrl, out: &mut Vec<WorkerOut>) {
        let source = url.as_str().to_owned();
        if !self.art_in_flight.insert(source.clone()) {
            return;
        }
        let key = source.clone();
        let art = Arc::clone(&self.art);
        let tx = self.tx.clone();
        let started = std::thread::Builder::new()
            .name("apple-art".into())
            .spawn(move || {
                let path = art.fetch(&url);
                let _ = tx.send(WorkerMsg::Art {
                    entry,
                    source,
                    path,
                });
            });
        if started.is_err() {
            self.art_in_flight.remove(&key);
            out.push(WorkerOut::Log("apple art fetch not started".into()));
        }
    }

    fn engine_out(&mut self, engine_out: Vec<EngineOut>, out: &mut Vec<WorkerOut>) {
        for item in engine_out {
            match item {
                EngineOut::Event(event) => {
                    // After an expired authorization the next sign-in reads the evidence again, so the router can
                    // confirm the same account and resume.
                    if event == AppleEvent::Account(AppleAccount::Expired) {
                        self.signed_in = false;
                    }
                    out.push(WorkerOut::Event(event));
                }
                EngineOut::Log(line) => out.push(WorkerOut::Log(line.into())),
                EngineOut::Lookup { rev, items } => {
                    self.with_storefront(AfterStorefront::Lookup(rev, items), out);
                }
            }
        }
    }

    /// Runs `then` now when the storefront is known, or after a storefront read.
    fn with_storefront(&mut self, then: AfterStorefront, out: &mut Vec<WorkerOut>) {
        let storefront = match (&then, &self.storefront) {
            (AfterStorefront::Account, _) | (_, None) => None,
            (_, Some(storefront)) => Some(storefront.clone()),
        };
        match storefront {
            Some(storefront) => self.after_storefront(&storefront, then, out),
            None => match self.catalog.storefront() {
                Ok(pending) => self.waiting.push(Waiting::Storefront(pending, then)),
                Err(error) => self.storefront_failed(then, &error, out),
            },
        }
    }

    fn after_storefront(
        &mut self,
        storefront: &StorefrontId,
        then: AfterStorefront,
        out: &mut Vec<WorkerOut>,
    ) {
        match then {
            AfterStorefront::Account => match self.catalog.library_fingerprint() {
                Ok(pending) => self
                    .waiting
                    .push(Waiting::Library(storefront.clone(), pending)),
                Err(error) => self.evidence(storefront, None, Some(&error), out),
            },
            AfterStorefront::Search(query_id, query) => {
                match self
                    .catalog
                    .search_songs(storefront, &query, MAX_SEARCH_LIMIT, 0)
                {
                    Ok(pending) => self.waiting.push(Waiting::Search(query_id, pending)),
                    Err(error) => out.push(Self::search_failed(query_id, &error)),
                }
            }
            AfterStorefront::Lookup(rev, items) => {
                let ids: Vec<CatalogId> = items
                    .iter()
                    .filter_map(|(_, id)| CatalogId::new(id.as_str()).ok())
                    .collect();
                if ids.is_empty() {
                    self.lookup_failed(&items);
                    return;
                }
                match self.catalog.songs(storefront, &ids) {
                    Ok(pending) => self.waiting.push(Waiting::Lookup(rev, items, pending)),
                    Err(error) => {
                        out.push(WorkerOut::Log(format!(
                            "apple lookup not sent: {}",
                            error_name(&error)
                        )));
                        self.lookup_failed(&items);
                    }
                }
            }
        }
    }

    fn storefront_failed(
        &mut self,
        then: AfterStorefront,
        error: &CatalogError,
        out: &mut Vec<WorkerOut>,
    ) {
        out.push(WorkerOut::Log(format!(
            "apple storefront read failed: {}",
            error_name(error)
        )));
        match then {
            // Unknown evidence: the router fails closed on a later sign-in.
            AfterStorefront::Account => {
                out.push(WorkerOut::Event(AppleEvent::Account(
                    AppleAccount::SignedIn(None),
                )));
            }
            AfterStorefront::Search(query_id, _) => out.push(Self::search_failed(query_id, error)),
            AfterStorefront::Lookup(_, items) => self.lookup_failed(&items),
        }
    }

    /// The engine may ask again for these items later.
    fn lookup_failed(&mut self, items: &[(EntryId, String)]) {
        let entries: Vec<EntryId> = items.iter().map(|(entry, _)| *entry).collect();
        self.engine.lookup_failed(self.now(), &entries);
    }

    /// The evidence of a sign-in. A library that could not be read leaves the fingerprint unknown, and the router treats an
    /// unknown as a possible switch of account (it fails closed).
    fn evidence(
        &mut self,
        storefront: &StorefrontId,
        library_fingerprint: Option<String>,
        error: Option<&CatalogError>,
        out: &mut Vec<WorkerOut>,
    ) {
        if let Some(error) = error {
            out.push(WorkerOut::Log(format!(
                "apple library read failed: {}",
                error_name(error)
            )));
        }
        out.push(WorkerOut::Event(AppleEvent::Account(
            AppleAccount::SignedIn(Some(AccountEvidence {
                storefront: storefront.clone(),
                library_fingerprint,
            })),
        )));
    }

    fn search_failed(query_id: u32, error: &CatalogError) -> WorkerOut {
        WorkerOut::Event(AppleEvent::SearchFailed {
            query_id,
            busy: is_busy(error),
        })
    }

    fn settle(&mut self, waiting: Waiting, out: &mut Vec<WorkerOut>) {
        match waiting {
            Waiting::Storefront(pending, then) => match pending.try_result() {
                None => self.waiting.push(Waiting::Storefront(pending, then)),
                Some(Ok(storefront)) => {
                    self.storefront = Some(storefront.clone());
                    self.after_storefront(&storefront, then, out);
                }
                Some(Err(error)) => self.storefront_failed(then, &error, out),
            },
            Waiting::Library(storefront, pending) => match pending.try_result() {
                None => self.waiting.push(Waiting::Library(storefront, pending)),
                Some(Ok(fingerprint)) => self.evidence(&storefront, fingerprint, None, out),
                Some(Err(error)) => self.evidence(&storefront, None, Some(&error), out),
            },
            Waiting::Search(query_id, pending) => match pending.try_result() {
                None => self.waiting.push(Waiting::Search(query_id, pending)),
                Some(Ok(list)) => out.push(WorkerOut::Event(AppleEvent::SearchResults {
                    query_id,
                    tracks: list.songs.into_iter().map(|song| song.track).collect(),
                })),
                Some(Err(error)) => {
                    out.push(WorkerOut::Log(format!(
                        "apple search failed: {}",
                        error_name(&error)
                    )));
                    out.push(Self::search_failed(query_id, &error));
                }
            },
            Waiting::Lookup(rev, items, pending) => match pending.try_result() {
                None => self.waiting.push(Waiting::Lookup(rev, items, pending)),
                Some(Ok(list)) => {
                    let playable: HashSet<String> = list
                        .songs
                        .iter()
                        .filter_map(|song| match &song.track.identity {
                            banana_core::ids::TrackIdentity::Catalog(id) => {
                                Some(id.as_str().to_owned())
                            }
                            _ => None,
                        })
                        .collect();
                    // The playable ones may be queued from the page as well: the router learns them first.
                    out.push(WorkerOut::Event(AppleEvent::Tracks(
                        list.songs.into_iter().map(|song| song.track).collect(),
                    )));
                    for (entry, id) in items {
                        let engine_out = self.engine.confirmed(rev, entry, playable.contains(&id));
                        self.engine_out(engine_out, out);
                    }
                }
                Some(Err(error)) => {
                    out.push(WorkerOut::Log(format!(
                        "apple lookup failed: {}",
                        error_name(&error)
                    )));
                    self.lookup_failed(&items);
                }
            },
        }
    }
}

#[cfg(test)]
#[path = "worker_tests.rs"]
mod tests;
