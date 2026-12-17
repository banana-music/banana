//! The Apple worker: one thread that owns the Apple engine and the catalog. It takes the router's Apple requests and the
//! helper's notices, and hands Apple events and log lines back to the core thread.
//!
//! * Player commands go to the [`AppleEngine`]; its upcoming-item lookups and the page's searches go to the [`Catalog`],
//!   one storefront read first when the storefront is not known yet.
//! * Sign in sends `authorize`, which the router queues only for a click that carried the current one-shot value. Sign out
//!   sends `signOut`.
//! * A sign-in reads the storefront for the account evidence. There is no library read path yet, so the library
//!   fingerprint is unknown, and the router treats every later sign-in as a possible account switch (it fails closed).
//! * The current Apple item gets art: one fetch per image at a time, off this thread, into the desktop's in-memory
//!   store, reported as an `/art/` path.
//! * Search results go out at once, without art. Then a small thumbnail of each of the first [`MAX_THUMBS`] results is
//!   fetched, at most [`THUMB_THREADS`] at a time and never more than [`THUMB_QUEUE_CAP`] waiting, and each one is
//!   reported on its own as a `SearchArt` event that names the query and the track. A thumbnail has the size of the now
//!   playing art, so the song that plays from a result reuses it without a second download.
//! * An artist page (`Artist` request) is one catalog read of the artist with its top songs and full albums. The page goes
//!   out at once, without pictures; then the artist's picture, each album's cover and each song's cover are fetched with the
//!   same bounded thumbnail downloads and reported one by one as `ArtistArt` events that name the request, the kind and the
//!   id. After a search, one or two songs lookups that ask Apple for the artists give each result its artist, reported as
//!   `TrackArtists`.
//! * W9: after `Recovering` or `Unavailable` the supervisor's new diagnostics lines go to the local log, never to an event.
//! * Logs carry names and codes only. A notice, a helper message or a response is never formatted into a log line.

use super::catalog::{
    Catalog, CatalogError, MAX_IN_FLIGHT, MAX_LOOKUP_IDS, MAX_SEARCH_LIMIT, Pending,
};
use super::engine::{AppleEngine, EngineOut, HelperPort};
use crate::art::{ArtKind, Held, MemoryArt};
use banana_api::apple_json::{AppleArtist, AppleSong, ArtworkTemplate, SongList};
use banana_apple::art::{ArtFetcher, MAX_ART_BYTES, sniff};
use banana_apple::machine::Status;
use banana_apple::protocol::{ArtworkUrl, AuthState, Command as HelperCommand, Event, NowPlaying};
use banana_apple::supervisor::Notice;
use banana_core::account::AccountEvidence;
use banana_core::ids::{CatalogId, EntryId, StorefrontId, TrackIdentity};
use banana_core::player::WindowRev;
use banana_core::track::TrackMeta;
use banana_host::{AppleAccount, AppleEvent, AppleRequest};
use banana_ipc::{AppleAlbum, AppleArtistFailure, ArtistArtKind};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

/// How often the worker looks at its waiting catalog requests and the engine's scrub timer.
const POLL: Duration = Duration::from_millis(50);

/// How many results of one search get a thumbnail: the first ones, which are the ones in view.
pub(crate) const MAX_THUMBS: usize = 25;
/// How many thumbnail downloads run at once.
pub(crate) const THUMB_THREADS: usize = 4;
/// How many thumbnail downloads may wait for a free thread. The oldest waiting one is dropped first.
pub(crate) const THUMB_QUEUE_CAP: usize = 50;
/// The side of a thumbnail, in pixels. The same as the player's now playing art, so one download serves both.
const THUMB_EDGE: u16 = 300;
/// The largest thumbnail kept. A search row shows a small cover, so this is far above what a real one weighs.
pub(crate) const THUMB_MAX_BYTES: u64 = 256 * 1024;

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
    /// A search thumbnail download finished: the route path, or `None` when the image could not be used.
    Thumb {
        source: String,
        path: Option<String>,
    },
    /// The supervisor minted a developer token for a helper (at start, on renewal, or a rotated one): its time left.
    TokenLifetime(Duration),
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
        self.fetch_with(url, MAX_ART_BYTES, MemoryArt::insert)
    }

    /// Like [`ArtPipe::fetch`], for a search thumbnail: a smaller size limit and the store's thumbnail list.
    fn fetch_thumb(&self, url: &ArtworkUrl) -> Option<String> {
        self.fetch_with(url, THUMB_MAX_BYTES, MemoryArt::insert_thumb)
    }

    fn fetch_with(
        &self,
        url: &ArtworkUrl,
        limit: u64,
        put: fn(&MemoryArt, &str, ArtKind, Vec<u8>) -> String,
    ) -> Option<String> {
        let bytes = self.fetcher.fetch(url).ok()?;
        if bytes.len() as u64 > limit {
            return None;
        }
        let kind = match sniff(&bytes)? {
            banana_apple::art::ArtKind::Jpeg => ArtKind::Jpeg,
            banana_apple::art::ArtKind::Png => ArtKind::Png,
        };
        Some(put(&self.store, url.as_str(), kind, bytes))
    }
}

/// Who is waiting for a downloaded image: a search result row or an item of an artist page.
#[derive(Clone, Debug, PartialEq, Eq)]
enum ThumbFor {
    /// The cover of one result of the search with this id.
    Search(u32, CatalogId),
    /// The picture of the artist, one album or one song on the page of this request.
    Artist(u32, ArtistArtKind, CatalogId),
}

impl ThumbFor {
    fn event(self, path: String) -> AppleEvent {
        match self {
            Self::Search(query_id, id) => AppleEvent::SearchArt { query_id, id, path },
            Self::Artist(request, kind, id) => AppleEvent::ArtistArt {
                request,
                kind,
                id,
                path,
            },
        }
    }
}

/// Catalog slots that the optional artist lookups after a search leave free.
const ARTIST_REF_RESERVE: usize = 2;

/// A catalog request waiting for its answer.
enum Waiting {
    /// A storefront read, with the account generation it was asked in.
    Storefront(u32, Pending<StorefrontId>, AfterStorefront),
    Search(u32, Pending<SongList>),
    /// The page of an artist, for the `Artist` request with this id.
    Artist(u32, Pending<AppleArtist>),
    /// Songs asked for with their artists, to name the artist of search results.
    Artists(Pending<SongList>),
    /// A playback lookup, with the account generation it was asked in.
    Lookup(u32, WindowRev, Vec<(EntryId, String)>, Pending<SongList>),
    /// The library read for the evidence of a sign-in in this storefront.
    Library(StorefrontId, Pending<Option<String>>),
}

/// What a storefront read was for.
enum AfterStorefront {
    Account,
    Search(u32, String),
    Artist(u32, CatalogId),
    Lookup(u32, WindowRev, Vec<(EntryId, String)>),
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
    /// Thumbnail sources waiting for a free thread, oldest first.
    thumb_queue: VecDeque<ArtworkUrl>,
    /// Who wants each thumbnail source that is queued, downloading, or being downloaded for the playing song: a source
    /// is downloaded once, however many tracks name it.
    thumb_waiters: HashMap<String, Vec<ThumbFor>>,
    /// The thumbnail sources downloading now.
    thumb_running: HashSet<String>,
    /// The playing item that asked for a source whose thumbnail download is already running: it takes that download's
    /// image, or fetches the image itself when the thumbnail could not be used.
    play_after_thumb: HashMap<String, EntryId>,
    /// Art threads report back through this.
    tx: Sender<WorkerMsg>,
    /// Test hook: thread names that fail to start.
    #[cfg(test)]
    fail_spawn: Vec<&'static str>,
    storefront: Option<StorefrontId>,
    waiting: Vec<Waiting>,
    /// Changes whenever the account may have changed (sign out, a new sign-in): playback lookups carry it.
    account_gen: u32,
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

/// The thumbnail address of an artwork template, when there is one Banana may fetch.
fn thumb_source(template: Option<&ArtworkTemplate>) -> Option<ArtworkUrl> {
    template
        .and_then(|template| template.resolve(THUMB_EDGE))
        .and_then(|url| ArtworkUrl::parse(&url))
}

/// The first artist of each song that names one, as `(song, artist)`.
fn artist_pairs(songs: &[AppleSong]) -> Vec<(CatalogId, CatalogId)> {
    songs
        .iter()
        .filter_map(|song| match (&song.track.identity, &song.artist) {
            (TrackIdentity::Catalog(id), Some(artist)) => Some((id.clone(), artist.clone())),
            _ => None,
        })
        .collect()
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
            thumb_queue: VecDeque::new(),
            thumb_waiters: HashMap::new(),
            thumb_running: HashSet::new(),
            play_after_thumb: HashMap::new(),
            tx,
            #[cfg(test)]
            fail_spawn: Vec::new(),
            storefront: None,
            waiting: Vec::new(),
            account_gen: 0,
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

    pub(crate) fn handle(&mut self, message: WorkerMsg, out: &mut Vec<WorkerOut>) {
        match message {
            WorkerMsg::TokenLifetime(remaining) => {
                let engine_out = self.engine.token_lifetime(self.now(), remaining);
                self.engine_out(engine_out, out);
            }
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
                // Searches that asked for this image while the playing song was fetching it get it too.
                if path.is_some() {
                    self.search_art(&source, out);
                } else {
                    self.thumb_waiters.remove(&source);
                }
                if let Some(path) = path.filter(|_| current == Some(entry)) {
                    out.push(WorkerOut::Event(AppleEvent::Art { entry, path }));
                }
            }
            WorkerMsg::Thumb { source, path } => {
                self.thumb_running.remove(&source);
                if path.is_some() {
                    self.search_art(&source, out);
                } else {
                    self.thumb_waiters.remove(&source);
                }
                if let Some(entry) = self.play_after_thumb.remove(&source) {
                    self.play_art_after_thumb(entry, &source, path.is_some(), out);
                }
                self.start_thumbs(out);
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
                self.forget_account_work();
                self.send(&HelperCommand::SignOut, out);
            }
            AppleRequest::Retry => {
                let engine_out = self.engine.retry(&mut self.port);
                self.engine_out(engine_out, out);
            }
            AppleRequest::Search { query_id, query } => {
                self.with_storefront(AfterStorefront::Search(query_id, query), out);
            }
            AppleRequest::Artist { request, artist } => {
                self.with_storefront(AfterStorefront::Artist(request, artist), out);
            }
        }
    }

    /// Everything the worker holds for the account that is signing out: its storefront, its work in flight and the images that
    /// its searches were waiting for. Run for the page's Sign out and for a sign-out the helper reports, before any answer is
    /// settled.
    fn forget_account_work(&mut self) {
        self.storefront = None;
        self.drop_old_account_work();
        // Nothing of the signed out account's searches is waiting for an image any more.
        self.thumb_queue.clear();
        self.thumb_waiters.clear();
        self.play_after_thumb.clear();
    }

    /// Searches, artist pages and artist lookups of an earlier account are not answered: the host forgot them with that
    /// account, and a late answer must not give its songs or artists to the next one. Work for the player (the engine's
    /// lookups) and the account's own reads go on.
    fn drop_old_account_work(&mut self) {
        // Playback lookups in flight (or waiting for their storefront) belong to the account that asked: their answers are
        // told apart by this number, since the engine may still be waiting for the item and asks again.
        self.account_gen = self.account_gen.wrapping_add(1);
        self.waiting.retain(|waiting| {
            !matches!(
                waiting,
                Waiting::Search(..)
                    | Waiting::Artist(..)
                    | Waiting::Artists(_)
                    | Waiting::Storefront(_, _, AfterStorefront::Search(..))
                    | Waiting::Storefront(_, _, AfterStorefront::Artist(..))
                    | Waiting::Library(..)
            )
        });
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
                        self.drop_old_account_work();
                        self.with_storefront(AfterStorefront::Account, out);
                    }
                    // A sign-out the helper reports ends the account as much as the page's Sign out does. Also when the worker
                    // took the account for signed out already (an expired authorization), since the router wipes it either way.
                    if auth.state == AuthState::SignedOut {
                        self.forget_account_work();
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

    /// Starts a download thread. `false` when it did not start.
    fn spawn(&self, name: &'static str, job: impl FnOnce() + Send + 'static) -> bool {
        #[cfg(test)]
        if self.fail_spawn.contains(&name) {
            return false;
        }
        std::thread::Builder::new()
            .name(name.into())
            .spawn(job)
            .is_ok()
    }

    /// Reports the image held for `source` to every track that waits for it, when it is small enough to be a search
    /// thumbnail. The same size rule applies whichever download brought the image: a bigger one, valid for the playing
    /// song, gives the search rows nothing.
    fn search_art(&mut self, source: &str, out: &mut Vec<WorkerOut>) {
        let waiters = self.thumb_waiters.remove(source).unwrap_or_default();
        let Held::Path(path) = self.art.store.held_within(source, THUMB_MAX_BYTES as usize) else {
            return;
        };
        out.extend(
            waiters
                .into_iter()
                .map(|waiter| WorkerOut::Event(waiter.event(path.clone()))),
        );
    }

    /// The playing item `entry` was waiting for a thumbnail download of `source`. With the thumbnail it takes a copy of
    /// it; without one (too big for a thumbnail, or a failed download) it fetches the image itself, as it always did.
    fn play_art_after_thumb(
        &mut self,
        entry: EntryId,
        source: &str,
        have_image: bool,
        out: &mut Vec<WorkerOut>,
    ) {
        if self.engine.current_item().map(|(current, _)| current) != Some(entry) {
            return;
        }
        if have_image && let Some(path) = self.art.store.adopt(source) {
            out.push(WorkerOut::Event(AppleEvent::Art { entry, path }));
        } else if let Some(url) = ArtworkUrl::parse(source) {
            self.fetch_art(entry, url, out);
        }
    }

    /// Asks for the thumbnails of the first results of one search. Each one that is already held is reported now; the rest
    /// wait for a download thread. A thumbnail wanted by several tracks is downloaded once.
    fn queue_thumbs(&mut self, query_id: u32, songs: &[AppleSong], out: &mut Vec<WorkerOut>) {
        for song in songs.iter().take(MAX_THUMBS) {
            let TrackIdentity::Catalog(id) = &song.track.identity else {
                continue;
            };
            if let Some(url) = thumb_source(song.artwork.as_ref()) {
                self.want_thumb(url, ThumbFor::Search(query_id, id.clone()), out);
            }
        }
        self.finish_thumb_queue(out);
    }

    /// Asks for the pictures of an artist page: the artist's, each album's and each song's. At most one per item, and the
    /// page itself is capped, so the request stays inside the thumbnail queue cap.
    fn queue_artist_thumbs(&mut self, request: u32, page: &AppleArtist, out: &mut Vec<WorkerOut>) {
        if let Some(url) = thumb_source(page.artwork.as_ref()) {
            self.want_thumb(
                url,
                ThumbFor::Artist(request, ArtistArtKind::Artist, page.id.clone()),
                out,
            );
        }
        for album in &page.albums {
            if let Some(url) = thumb_source(album.artwork.as_ref()) {
                self.want_thumb(
                    url,
                    ThumbFor::Artist(request, ArtistArtKind::Album, album.id.clone()),
                    out,
                );
            }
        }
        for song in &page.songs {
            let TrackIdentity::Catalog(id) = &song.track.identity else {
                continue;
            };
            if let Some(url) = thumb_source(song.artwork.as_ref()) {
                self.want_thumb(
                    url,
                    ThumbFor::Artist(request, ArtistArtKind::Song, id.clone()),
                    out,
                );
            }
        }
        self.finish_thumb_queue(out);
    }

    /// One image for one waiter: reported now when it is held, nothing when it is held but too big for a thumbnail, else
    /// queued (once, whoever else wants it) with the waiter noted.
    fn want_thumb(&mut self, url: ArtworkUrl, waiter: ThumbFor, out: &mut Vec<WorkerOut>) {
        let source = url.as_str().to_owned();
        match self
            .art
            .store
            .held_within(&source, THUMB_MAX_BYTES as usize)
        {
            Held::Path(path) => {
                out.push(WorkerOut::Event(waiter.event(path)));
                return;
            }
            // Held, but too big for a thumbnail: not downloaded again either.
            Held::TooBig => return,
            Held::Missing => {}
        }
        // The image is queued only when nothing else is getting it: not a queued or running thumbnail download (a
        // download can outlive its waiters, after a sign out) and not the playing song's own fetch. The one that is
        // getting it serves these waiters when it finishes.
        let wanted = self.thumb_waiters.contains_key(&source)
            || self.thumb_running.contains(&source)
            || self.art_in_flight.contains(&source);
        if !wanted {
            self.thumb_queue.push_back(url);
        }
        let waiters = self.thumb_waiters.entry(source).or_default();
        if !waiters.contains(&waiter) {
            waiters.push(waiter);
        }
    }

    /// Keeps the queue inside its cap, the oldest waiting image going first, then starts what can start.
    fn finish_thumb_queue(&mut self, out: &mut Vec<WorkerOut>) {
        while self.thumb_queue.len() > THUMB_QUEUE_CAP {
            if let Some(dropped) = self.thumb_queue.pop_front() {
                self.thumb_waiters.remove(dropped.as_str());
            }
        }
        self.start_thumbs(out);
    }

    /// Starts queued thumbnail downloads while there are free threads.
    fn start_thumbs(&mut self, out: &mut Vec<WorkerOut>) {
        while self.thumb_running.len() < THUMB_THREADS {
            let Some(url) = self.thumb_queue.pop_front() else {
                return;
            };
            let source = url.as_str().to_owned();
            let art = Arc::clone(&self.art);
            let tx = self.tx.clone();
            let thread_source = source.clone();
            let started = self.spawn("apple-thumb", move || {
                let path = art.fetch_thumb(&url);
                let _ = tx.send(WorkerMsg::Thumb {
                    source: thread_source,
                    path,
                });
            });
            if !started {
                self.thumb_waiters.remove(&source);
                out.push(WorkerOut::Log("apple thumbnail fetch not started".into()));
                if let Some(entry) = self.play_after_thumb.remove(&source) {
                    self.play_art_after_thumb(entry, &source, false, out);
                }
            } else {
                self.thumb_running.insert(source);
            }
        }
    }

    fn fetch_art(&mut self, entry: EntryId, url: ArtworkUrl, out: &mut Vec<WorkerOut>) {
        let source = url.as_str().to_owned();
        // A thumbnail of the same image from a search is reused: no second download.
        if let Some(path) = self.art.store.adopt(&source) {
            out.push(WorkerOut::Event(AppleEvent::Art { entry, path }));
            return;
        }
        if self.art_in_flight.contains(&source) {
            return;
        }
        // The same image is already downloading as a search thumbnail: wait for that download instead of starting another.
        // When it cannot be used (too big for a thumbnail), the playing item fetches the image itself afterwards.
        if self.thumb_running.contains(&source) {
            self.play_after_thumb.insert(source, entry);
            return;
        }
        // The same image is waiting for a free thumbnail thread: the playing item is more urgent, so it takes the image
        // over, and the waiting tracks get it from this fetch.
        self.thumb_queue.retain(|queued| queued.as_str() != source);
        self.art_in_flight.insert(source.clone());
        let key = source.clone();
        let art = Arc::clone(&self.art);
        let tx = self.tx.clone();
        let retry = url.clone();
        let started = self.spawn("apple-art", move || {
            let path = art.fetch(&url);
            let _ = tx.send(WorkerMsg::Art {
                entry,
                source,
                path,
            });
        });
        if !started {
            self.art_in_flight.remove(&key);
            out.push(WorkerOut::Log("apple art fetch not started".into()));
            // Searches that were waiting for this image (a queued thumbnail the song took over) go back in the queue, so
            // their record is not left behind with nobody downloading for it.
            if self.thumb_waiters.contains_key(&key) {
                self.thumb_queue.push_front(retry);
                self.start_thumbs(out);
            }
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
                    self.with_storefront(
                        AfterStorefront::Lookup(self.account_gen, rev, items),
                        out,
                    );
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
                Ok(pending) => {
                    self.waiting
                        .push(Waiting::Storefront(self.account_gen, pending, then));
                }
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
            AfterStorefront::Artist(request, artist) => {
                match self.catalog.artist(storefront, &artist) {
                    Ok(pending) => self.waiting.push(Waiting::Artist(request, pending)),
                    Err(error) => out.push(Self::artist_failed(request, &error)),
                }
            }
            AfterStorefront::Lookup(generation, rev, items) => {
                // Asked in an earlier account: nothing is read for it. The engine may ask again for what it still waits for.
                if generation != self.account_gen {
                    self.lookup_failed(&items);
                    return;
                }
                let ids: Vec<CatalogId> = items
                    .iter()
                    .filter_map(|(_, id)| CatalogId::new(id.as_str()).ok())
                    .collect();
                if ids.is_empty() {
                    self.lookup_failed(&items);
                    return;
                }
                match self.catalog.songs(storefront, &ids) {
                    Ok(pending) => {
                        self.waiting
                            .push(Waiting::Lookup(generation, rev, items, pending));
                    }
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
            AfterStorefront::Artist(request, _) => out.push(Self::artist_failed(request, error)),
            AfterStorefront::Lookup(_, _, items) => self.lookup_failed(&items),
        }
    }

    /// A storefront read that an account change outdated. A playback lookup behind it may be asked again by the engine; a
    /// search or artist read was dropped with the account, and the evidence of a sign-in is read again by the new sign-in.
    fn stale_storefront(&mut self, then: AfterStorefront) {
        if let AfterStorefront::Lookup(_, _, items) = then {
            self.lookup_failed(&items);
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

    fn artist_failed(request: u32, error: &CatalogError) -> WorkerOut {
        WorkerOut::Event(AppleEvent::ArtistFailed {
            request,
            failure: match error {
                _ if is_busy(error) => AppleArtistFailure::AppleBusy,
                CatalogError::NotFound => AppleArtistFailure::NotFound,
                _ => AppleArtistFailure::AppleUnavailable,
            },
        })
    }

    /// Asks Apple for the artists of the results that did not come with one. Only a lookup that fits the catalog's limits
    /// is sent; one that cannot be sent (too many requests waiting) is simply not made, the links just stay off.
    fn request_artist_refs(&mut self, songs: &[AppleSong]) {
        let Some(storefront) = self.storefront.clone() else {
            return;
        };
        let ids: Vec<CatalogId> = songs
            .iter()
            .filter(|song| song.artist.is_none())
            .filter_map(|song| match &song.track.identity {
                TrackIdentity::Catalog(id) => Some(id.clone()),
                _ => None,
            })
            .collect();
        for chunk in ids.chunks(MAX_LOOKUP_IDS) {
            // The links are a convenience: they leave two of the catalog's slots free for a search, a queue lookup or an
            // artist page, which the user is waiting for.
            if self.catalog.in_flight() + ARTIST_REF_RESERVE >= MAX_IN_FLIGHT {
                break;
            }
            match self.catalog.songs_with_artists(&storefront, chunk) {
                Ok(pending) => self.waiting.push(Waiting::Artists(pending)),
                Err(_) => break,
            }
        }
    }

    fn search_failed(query_id: u32, error: &CatalogError) -> WorkerOut {
        WorkerOut::Event(AppleEvent::SearchFailed {
            query_id,
            busy: is_busy(error),
        })
    }

    fn settle(&mut self, waiting: Waiting, out: &mut Vec<WorkerOut>) {
        match waiting {
            Waiting::Storefront(generation, pending, then) => match pending.try_result() {
                None => self
                    .waiting
                    .push(Waiting::Storefront(generation, pending, then)),
                // The read of an earlier account: its storefront is not kept, and nothing is asked or said for it.
                Some(_) if generation != self.account_gen => self.stale_storefront(then),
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
                Some(Ok(list)) => {
                    // The tracks go out first, without art; the thumbnails follow one by one.
                    out.push(WorkerOut::Event(AppleEvent::SearchResults {
                        query_id,
                        tracks: list.songs.iter().map(|song| song.track.clone()).collect(),
                    }));
                    self.queue_thumbs(query_id, &list.songs, out);
                    let pairs = artist_pairs(&list.songs);
                    if !pairs.is_empty() {
                        out.push(WorkerOut::Event(AppleEvent::TrackArtists(pairs)));
                    }
                    self.request_artist_refs(&list.songs);
                }
                Some(Err(error)) => {
                    out.push(WorkerOut::Log(format!(
                        "apple search failed: {}",
                        error_name(&error)
                    )));
                    out.push(Self::search_failed(query_id, &error));
                }
            },
            Waiting::Artist(request, pending) => match pending.try_result() {
                None => self.waiting.push(Waiting::Artist(request, pending)),
                Some(Ok(page)) => {
                    let songs: Vec<TrackMeta> =
                        page.songs.iter().map(|song| song.track.clone()).collect();
                    let albums: Vec<AppleAlbum> = page
                        .albums
                        .iter()
                        .map(|album| AppleAlbum {
                            id: album.id.clone(),
                            name: album.name.clone(),
                            year: album.year,
                            track_count: album.track_count,
                        })
                        .collect();
                    out.push(WorkerOut::Event(AppleEvent::ArtistPage {
                        request,
                        artist: page.id.clone(),
                        name: page.name.clone(),
                        songs,
                        albums,
                    }));
                    let pairs = artist_pairs(&page.songs);
                    if !pairs.is_empty() {
                        out.push(WorkerOut::Event(AppleEvent::TrackArtists(pairs)));
                    }
                    self.queue_artist_thumbs(request, &page, out);
                }
                Some(Err(error)) => {
                    out.push(WorkerOut::Log(format!(
                        "apple artist failed: {}",
                        error_name(&error)
                    )));
                    out.push(Self::artist_failed(request, &error));
                }
            },
            Waiting::Artists(pending) => match pending.try_result() {
                None => self.waiting.push(Waiting::Artists(pending)),
                Some(Ok(list)) => {
                    let pairs = artist_pairs(&list.songs);
                    if !pairs.is_empty() {
                        out.push(WorkerOut::Event(AppleEvent::TrackArtists(pairs)));
                    }
                }
                Some(Err(error)) => out.push(WorkerOut::Log(format!(
                    "apple artist references failed: {}",
                    error_name(&error)
                ))),
            },
            Waiting::Lookup(generation, rev, items, pending) => match pending.try_result() {
                None => self
                    .waiting
                    .push(Waiting::Lookup(generation, rev, items, pending)),
                // The answer of an earlier account says nothing to the router: no tracks, no artist links, no confirmation.
                Some(Ok(_)) if generation != self.account_gen => self.lookup_failed(&items),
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
                    let pairs = artist_pairs(&list.songs);
                    out.push(WorkerOut::Event(AppleEvent::Tracks(
                        list.songs.into_iter().map(|song| song.track).collect(),
                    )));
                    if !pairs.is_empty() {
                        out.push(WorkerOut::Event(AppleEvent::TrackArtists(pairs)));
                    }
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
