use banana_api::soundcloud::{self, ArtworkKind, HttpOEmbed};
use banana_core::player::{PlayerCommand, PlayerReport};
use banana_core::{ids::EntryId, session::ResumeState};
use banana_host::{
    AppleEvent, AppleRequest, HostMode, LinkRequest, ResolvedLink, Router, StartupRegistration,
    resolve_link,
};
use banana_ipc::{
    Inbound, IpcError, Outbound, Sender, TrayActionWire, encode_shell_activate, encode_shell_quit,
    encode_shell_tray_action, encode_shell_window_closed,
};
use banana_store::{
    FileBackend, MemoryPrefsBackend, Preferences, PrefsBackend, load_resume, resume_backend,
    save_prefs, save_resume,
};
use std::{
    io::{self, Write},
    sync::{
        Arc,
        mpsc::{self, RecvTimeoutError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use crate::{
    art::{ArtKind, MemoryArt},
    bridge::ShellIds,
    discord_rpc::{DiscordPresence, presence_from_snapshot},
    library_host::{self, LibraryRequest},
    library_worker::{LibraryRuntime, LibrarySetup, RootsOutcome, ScanResult, WorkerEvent},
    soundcloud_account::{self, AccountCommand, AccountStatus},
};

// The main UI displays the uploader, the linked SoundCloud logo, and the
// original permalink for every SoundCloud item before it can play (queue rows,
// Now playing and the player bar). Tests pair this flag with that UI, so turning
// either off alone fails them.
pub(crate) const SOUNDCLOUD_ATTRIBUTION_READY: bool = true;

/// SoundCloud links resolve only behind the attribution gate, on Windows (the
/// widget transport), and with the desktop art store for their artwork.
pub(crate) const fn soundcloud_route(has_library: bool, has_art: bool) -> bool {
    SOUNDCLOUD_ATTRIBUTION_READY && cfg!(windows) && has_library && has_art
}

/// The Apple Music route: the router's Apple route, the Settings card, the search section and Apple queue rows. It flips
/// together with the helper gate in the Apple helper crate, in one commit; the Apple module's tests pair the two.
pub(crate) const APPLE_ROUTE_READY: bool = false;

/// The Apple side as the core thread sees it: the worker that plays Apple items and reads the catalog. The desktop's Apple
/// module builds it; nothing does while [`APPLE_ROUTE_READY`] is off.
pub trait AppleSide: Send {
    /// The helper starts this run, so the app starts in Local mode even with no folders. Otherwise the route only shows
    /// the Apple status, and only in Local mode.
    fn wants_local(&self) -> bool;
    /// Work the router queued for the Apple worker, in order.
    fn send(&mut self, requests: Vec<AppleRequest>);
}

/// Builds the Apple side, given the way back into the core thread's queue for its events and log lines.
pub type AppleStart = Box<dyn FnOnce(mpsc::Sender<CoreMsg>) -> Box<dyn AppleSide> + Send>;

const TICK_INTERVAL: Duration = Duration::from_millis(250);

struct SoundCloudCatalog;

type CatalogQuery = (u32, String);

struct CatalogSearchQueue {
    jobs: mpsc::SyncSender<CatalogQuery>,
    active: bool,
    pending: Option<CatalogQuery>,
}

impl CatalogSearchQueue {
    fn submit(&mut self, query: CatalogQuery) -> bool {
        if self.active {
            self.pending = Some(query);
            return true;
        }
        self.active = self.jobs.try_send(query).is_ok();
        self.active
    }

    fn complete(&mut self) -> Option<u32> {
        self.active = false;
        let query = self.pending.take()?;
        let id = query.0;
        (!self.submit(query)).then_some(id)
    }
}

#[cfg(test)]
mod catalog_queue_tests {
    use super::*;

    #[test]
    fn slow_search_dispatches_only_the_newest_waiting_query() {
        let (jobs, rx) = mpsc::sync_channel(1);
        let mut queue = CatalogSearchQueue {
            jobs,
            active: false,
            pending: None,
        };
        assert!(queue.submit((1, "old".into())));
        assert_eq!(rx.try_recv().unwrap().0, 1);
        assert!(queue.submit((2, "older".into())));
        assert!(queue.submit((3, "newest".into())));
        assert!(rx.try_recv().is_err());
        assert_eq!(queue.complete(), None);
        assert_eq!(rx.try_recv().unwrap(), (3, "newest".into()));
        assert_eq!(queue.complete(), None);
        assert!(queue.submit((4, "next".into())));
        assert_eq!(rx.try_recv().unwrap().0, 4);
    }

    #[test]
    fn catalog_recovers_after_an_unavailable_probe() {
        let (_jobs, rx) = mpsc::sync_channel(1);
        let (tx, status) = mpsc::channel();
        let mut checks = [false, true].into_iter();
        assert!(wait_for_catalog(&rx, &tx, Duration::from_millis(1), || {
            checks.next().unwrap()
        }));
        assert!(matches!(
            status.try_recv(),
            Ok(CoreMsg::SoundCloudCatalogStatus(false))
        ));
        assert!(matches!(
            status.try_recv(),
            Ok(CoreMsg::SoundCloudCatalogStatus(true))
        ));
        assert!(status.try_recv().is_err());
    }
}

fn wait_for_catalog(
    jobs: &mpsc::Receiver<CatalogQuery>,
    tx: &mpsc::Sender<CoreMsg>,
    mut retry_delay: Duration,
    mut probe: impl FnMut() -> bool,
) -> bool {
    let mut reported_unavailable = false;
    loop {
        let available = probe();
        if (available || !reported_unavailable)
            && tx
                .send(CoreMsg::SoundCloudCatalogStatus(available))
                .is_err()
        {
            return false;
        }
        if available {
            return true;
        }
        reported_unavailable = true;
        if !matches!(
            jobs.recv_timeout(retry_delay),
            Err(RecvTimeoutError::Timeout)
        ) {
            return false;
        }
        retry_delay = (retry_delay * 2).min(Duration::from_secs(600));
    }
}

impl SoundCloudCatalog {
    fn spawn(origin: &str, tx: mpsc::Sender<CoreMsg>) -> Option<CatalogSearchQueue> {
        let catalog = soundcloud::Catalog::new(origin).ok()?;
        let (jobs, rx) = mpsc::sync_channel::<CatalogQuery>(1);
        thread::Builder::new()
            .name("banana-soundcloud-catalog".into())
            .spawn(move || {
                if !wait_for_catalog(&rx, &tx, Duration::from_secs(30), || {
                    catalog.available().unwrap_or(false)
                }) {
                    return;
                }
                let mut cache = std::collections::VecDeque::new();
                while let Ok((id, query)) = rx.recv() {
                    let query = query.trim();
                    let hit =
                        cache
                            .iter()
                            .position(|(key, _, saved): &(String, Vec<_>, Instant)| {
                                key.as_str() == query && saved.elapsed() < Duration::from_secs(30)
                            });
                    let result = if let Some(hit) = hit {
                        Ok(cache[hit].1.clone())
                    } else {
                        let result = catalog.search(query);
                        if let Ok(tracks) = &result {
                            if cache.len() == 24 {
                                cache.pop_front();
                            }
                            cache.push_back((query.to_owned(), tracks.clone(), Instant::now()));
                        }
                        result
                    };
                    if tx
                        .send(CoreMsg::SoundCloudSearchResults(id, result))
                        .is_err()
                    {
                        return;
                    }
                }
            })
            .ok()?;
        Some(CatalogSearchQueue {
            jobs,
            active: false,
            pending: None,
        })
    }
}

fn catalog_result(
    query_id: u32,
    result: Result<Vec<banana_core::track::TrackMeta>, banana_api::ApiError>,
) -> Outbound {
    let failed = result.is_err();
    Outbound::SoundCloudSearchResults {
        query_id,
        tracks: result.unwrap_or_default(),
        failed,
    }
}

/// The system's open-at-sign-in entry on its way to the router. Only the shell makes one, so tests never register Banana.
pub struct StartupControl(pub Box<dyn StartupRegistration>);

impl std::fmt::Debug for StartupControl {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StartupControl")
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub enum CoreMsg {
    Frame(Sender, Vec<u8>),
    /// The shell's open-at-sign-in control. Without one the setting stays locked.
    Startup(StartupControl),
    ReplyError(IpcError),
    SoundCloudLink(ResolvedLink),
    SoundCloudReport(PlayerReport),
    SoundCloudCatalogStatus(bool),
    SoundCloudAccountStatus(AccountStatus),
    SoundCloudAuthUrl(String),
    SoundCloudCallback(String),
    SoundCloudSearchResults(
        u32,
        Result<Vec<banana_core::track::TrackMeta>, banana_api::ApiError>,
    ),
    /// The main thread picked and validated a folder. The core thread saves the
    /// list and rescans.
    RootAdded(String),
    /// A folder request from the page (see [`library_host::take_requests`]).
    Library(LibraryRequest),
    /// The folder dialog is closed, whatever the outcome. Until then a repeat
    /// request for it is ignored.
    PickerClosed,
    /// From the scan worker.
    Scan(WorkerEvent),
    /// From the Apple worker.
    Apple(AppleEvent),
    /// A line for the local log from the Apple worker. It never reaches the page.
    AppleLog(String),
    Stop,
}

#[derive(Debug)]
pub enum CoreEvent {
    Deliver(Vec<Outbound>),
    SoundCloud(Vec<PlayerCommand>),
    /// The shell settings changed. Sent before the file is written, so the
    /// change applies for this run even when the write fails.
    Settings {
        keep_in_tray: bool,
        media_keys: bool,
    },
    /// Open the folder picker on the main thread. `roots` is the saved list, so
    /// the pick can be checked against it.
    PickFolder {
        roots: Vec<String>,
    },
    /// Open a checked SoundCloud OAuth URL in the user's browser.
    OpenAuthUrl(String),
    Quit,
}

#[derive(Clone, Debug)]
pub struct CoreHandle {
    tx: mpsc::Sender<CoreMsg>,
    ids: Arc<ShellIds>,
}

impl CoreHandle {
    /// Starts the core worker. `mode` picks the Router mode; the desktop app
    /// passes `HostMode::Demo`.
    pub fn spawn(
        mode: HostMode,
        sink: impl FnMut(CoreEvent) -> bool + Send + 'static,
        on_tick: impl FnMut(u64) + Send + 'static,
    ) -> io::Result<(Self, JoinHandle<()>)> {
        Self::spawn_with_prefs(
            mode,
            Preferences::default(),
            Box::new(MemoryPrefsBackend::default()),
            sink,
            on_tick,
        )
    }

    /// Like [`CoreHandle::spawn`], with the preferences loaded at startup and
    /// the backend that saves them. The core thread writes after every change.
    pub fn spawn_with_prefs(
        mode: HostMode,
        prefs: Preferences,
        store: Box<dyn PrefsBackend + Send>,
        sink: impl FnMut(CoreEvent) -> bool + Send + 'static,
        on_tick: impl FnMut(u64) + Send + 'static,
    ) -> io::Result<(Self, JoinHandle<()>)> {
        Self::spawn_with_library(mode, prefs, store, None, sink, on_tick)
    }

    /// Like [`CoreHandle::spawn_with_prefs`], with the local library. The scan
    /// worker reports back through this handle's own queue, so the core thread
    /// ends on `Stop` (a handle that is only dropped no longer stops it).
    pub fn spawn_with_library(
        mode: HostMode,
        prefs: Preferences,
        store: Box<dyn PrefsBackend + Send>,
        library: Option<LibrarySetup>,
        sink: impl FnMut(CoreEvent) -> bool + Send + 'static,
        on_tick: impl FnMut(u64) + Send + 'static,
    ) -> io::Result<(Self, JoinHandle<()>)> {
        Self::spawn_desktop(mode, prefs, store, library, None, sink, on_tick)
    }

    /// Like [`CoreHandle::spawn_with_library`], with the in-memory store that
    /// serves SoundCloud artwork on the art route. SoundCloud links resolve
    /// only when [`soundcloud_route`] allows it.
    pub fn spawn_desktop(
        mode: HostMode,
        prefs: Preferences,
        store: Box<dyn PrefsBackend + Send>,
        library: Option<LibrarySetup>,
        soundcloud_art: Option<Arc<MemoryArt>>,
        sink: impl FnMut(CoreEvent) -> bool + Send + 'static,
        on_tick: impl FnMut(u64) + Send + 'static,
    ) -> io::Result<(Self, JoinHandle<()>)> {
        Self::spawn_desktop_with_apple(
            mode,
            prefs,
            store,
            library,
            soundcloud_art,
            None,
            sink,
            on_tick,
        )
    }

    /// Like [`CoreHandle::spawn_desktop`], with the Apple side (see [`AppleSide`]).
    #[expect(
        clippy::too_many_arguments,
        reason = "the startup parts, each optional"
    )]
    pub fn spawn_desktop_with_apple(
        mode: HostMode,
        prefs: Preferences,
        store: Box<dyn PrefsBackend + Send>,
        library: Option<LibrarySetup>,
        soundcloud_art: Option<Arc<MemoryArt>>,
        apple: Option<AppleStart>,
        sink: impl FnMut(CoreEvent) -> bool + Send + 'static,
        on_tick: impl FnMut(u64) + Send + 'static,
    ) -> io::Result<(Self, JoinHandle<()>)> {
        let (tx, rx) = mpsc::channel();
        let apple = apple.map(|start| (start, tx.clone()));
        let scan_tx = library.is_some().then(|| tx.clone());
        let soundcloud = soundcloud_art
            .filter(|_| soundcloud_route(library.is_some(), true))
            .zip(scan_tx.clone());
        let worker = thread::Builder::new()
            .name("banana-core".into())
            .spawn(move || {
                let start = Startup {
                    mode,
                    prefs,
                    store,
                    library,
                    scan_tx,
                    soundcloud,
                    apple,
                };
                run(start, rx, sink, on_tick);
            })?;
        Ok((
            Self {
                tx,
                ids: Arc::default(),
            },
            worker,
        ))
    }

    pub fn send(&self, msg: CoreMsg) -> io::Result<()> {
        self.tx
            .send(msg)
            .map_err(|_| io::ErrorKind::BrokenPipe.into())
    }

    pub fn activate(&self) -> io::Result<()> {
        self.shell_frame(encode_shell_activate(self.ids.next()))
    }

    pub fn tray_action(&self, action: TrayActionWire) -> io::Result<()> {
        self.shell_frame(encode_shell_tray_action(self.ids.next(), action))
    }

    pub fn window_closed(&self) -> io::Result<()> {
        self.shell_frame(encode_shell_window_closed(self.ids.next()))
    }

    pub fn quit(&self) -> io::Result<()> {
        self.shell_frame(encode_shell_quit(self.ids.next()))
    }

    pub fn shutdown(&self) -> io::Result<()> {
        self.send(CoreMsg::Stop)
    }

    fn shell_frame(&self, frame: Result<Vec<u8>, IpcError>) -> io::Result<()> {
        self.send(CoreMsg::Frame(
            Sender::Shell,
            frame.map_err(io::Error::other)?,
        ))
    }
}

/// Drops `Outbound::Error` replies to Shell frames. Tray and media keys are
/// fire and forget, so a `NotAllowed` reply (Live mode, for example) must not
/// reach the page.
pub fn drop_shell_errors(sender: Sender, messages: &mut Vec<Outbound>) {
    if sender == Sender::Shell {
        messages.retain(|message| !matches!(message, Outbound::Error { .. }));
    }
}

/// Writes the router log lines to stderr. Lines carry error names only.
fn drain_log(router: &mut Router) {
    for line in router.drain_log() {
        log_line(&line);
    }
}

/// One line for the local log (stderr), never for the page.
fn log_line(line: &str) {
    let _ = writeln!(io::stderr().lock(), "core {line}");
}

/// Hands a changed preference document to the main thread, then writes it.
/// The change applies even when the write fails; the page is told once with
/// `SettingsSaveFailed`. Returns false when the sink is gone.
pub fn flush_prefs(
    router: &mut Router,
    store: &mut dyn PrefsBackend,
    sink: &mut impl FnMut(CoreEvent) -> bool,
) -> bool {
    let Some(prefs) = router.take_prefs_to_save() else {
        return true;
    };
    if !sink(CoreEvent::Settings {
        keep_in_tray: prefs.close_to_tray,
        media_keys: prefs.media_keys,
    }) {
        return false;
    }
    if save_prefs(store, &prefs).is_err() {
        let _ = writeln!(io::stderr().lock(), "core settings save failed");
        return sink(CoreEvent::Deliver(vec![Outbound::SettingsSaveFailed]));
    }
    true
}

/// How long a repeated rescan or art-cache clear is ignored for.
pub const SCAN_REQUEST_DEBOUNCE: Duration = Duration::from_secs(1);

/// Drops repeated folder requests. The host queues whatever the page sends
/// (unbounded per message), so the shell must not open the dialog twice or
/// restart a scan on every click.
#[derive(Clone, Copy, Debug, Default)]
pub struct RequestGate {
    picker_open: bool,
    last_rescan: Option<Instant>,
    last_clear: Option<Instant>,
}

impl RequestGate {
    /// True when the request should run.
    pub fn admit(&mut self, request: LibraryRequest, now: Instant) -> bool {
        let recent = |last: Option<Instant>| {
            last.is_some_and(|at| now.saturating_duration_since(at) < SCAN_REQUEST_DEBOUNCE)
        };
        match request {
            LibraryRequest::PickFolder => !std::mem::replace(&mut self.picker_open, true),
            // Clearing the cache rescans, so it also counts as a rescan.
            LibraryRequest::Rescan => {
                let run = !recent(self.last_rescan);
                if run {
                    self.last_rescan = Some(now);
                }
                run
            }
            LibraryRequest::ClearArtCache => {
                let run = !recent(self.last_clear);
                if run {
                    self.last_clear = Some(now);
                    self.last_rescan = Some(now);
                }
                run
            }
            LibraryRequest::RemoveFolder(_) | LibraryRequest::RescanArtwork => true,
        }
    }

    pub fn picker_closed(&mut self) {
        self.picker_open = false;
    }
}

/// The fastest the saved queue is written or deleted, so a burst of changes is one write.
const RESUME_WRITE_INTERVAL: Duration = Duration::from_millis(500);
/// How often the position alone is saved while a song plays.
const RESUME_POSITION_INTERVAL: Duration = Duration::from_secs(15);

/// The saved queue and position of the last run (`playback.json` in the data folder), kept up to date from the core thread:
/// on a song or queue change, on pause, on quit, and now and then while a song plays. Nothing from it is logged.
pub(crate) struct PlaybackFile {
    backend: FileBackend,
    saved: Option<ResumeState>,
    cleared_current: Option<Option<EntryId>>,
    delete_pending: bool,
    last_attempt: Option<Instant>,
    observed: Option<u64>,
    was_playing: bool,
    dirty: bool,
}

impl PlaybackFile {
    pub(crate) fn new(backend: FileBackend, saved: Option<ResumeState>, enabled: bool) -> Self {
        Self {
            backend,
            saved,
            cleared_current: None,
            delete_pending: !enabled,
            last_attempt: None,
            observed: None,
            was_playing: false,
            dirty: false,
        }
    }

    pub(crate) fn flush(&mut self, router: &mut Router, now: Instant, quitting: bool) {
        if router.take_clear_resume() {
            self.cleared_current = router.resume_state().map(|(entry, _, _)| entry);
            self.delete_pending = true;
            self.last_attempt = None;
        }
        let elapsed = self
            .last_attempt
            .map_or(Duration::MAX, |last| now.saturating_duration_since(last));
        if self.delete_pending {
            if quitting || elapsed >= RESUME_WRITE_INTERVAL {
                self.last_attempt = Some(now);
                match self.backend.remove() {
                    Ok(()) => {
                        self.delete_pending = false;
                        self.saved = None;
                    }
                    Err(_) => log_line("playback checkpoint delete failed"),
                }
            }
            return;
        }

        // Nothing to save: switched off, or the saved queue has not come back yet, or it has and nothing happened since.
        let Some(revision) = router.resume_revision() else {
            self.observed = None;
            if !router.preferences().resume {
                // Switched off: whatever was cleared stays out of the way of the next time it is switched on.
                self.cleared_current = None;
            }
            return;
        };
        if !quitting && self.observed == Some(revision) && !self.dirty {
            return;
        }
        self.observed = Some(revision);
        let Some((entry, playing, state)) = router.resume_state() else {
            return;
        };

        // Clear Queue keeps the live current song. A position tick, pause, seek
        // or quit on that same occurrence must not bring back the deleted file.
        if self.cleared_current == Some(entry) && state.up_next.is_empty() {
            return;
        }
        self.cleared_current = None;
        let paused = self.was_playing && !playing;
        self.was_playing = playing;
        let changed = self.saved.as_ref() != Some(&state);
        let empty = state.current.is_none()
            && state.up_next.is_empty()
            && !state.shuffle
            && state.repeat == banana_core::queue::RepeatMode::Off;
        if !changed || (empty && self.saved.is_none()) {
            self.dirty = false;
            return;
        }
        let queue_changed = self.saved.as_ref().is_none_or(|saved| {
            saved.current != state.current
                || saved.up_next != state.up_next
                || saved.shuffle != state.shuffle
                || saved.repeat != state.repeat
        });
        let interval = if self.dirty || queue_changed || paused || !playing {
            RESUME_WRITE_INTERVAL
        } else {
            RESUME_POSITION_INTERVAL
        };
        if !quitting && elapsed < interval {
            self.dirty |= queue_changed || paused;
            return;
        }
        self.last_attempt = Some(now);
        let result = if empty {
            self.backend.remove()
        } else {
            save_resume(&mut self.backend, &state)
        };
        self.dirty = result.is_err();
        if self.dirty {
            log_line("playback checkpoint save failed");
        } else {
            self.saved = (!empty).then_some(state);
        }
    }
}

struct Startup {
    mode: HostMode,
    prefs: Preferences,
    store: Box<dyn PrefsBackend + Send>,
    library: Option<LibrarySetup>,
    /// The worker's way back into this thread's queue; present with `library`.
    scan_tx: Option<mpsc::Sender<CoreMsg>>,
    /// Present only when [`soundcloud_route`] allows links: the art store and
    /// the way back into this thread's queue.
    soundcloud: Option<(Arc<MemoryArt>, mpsc::Sender<CoreMsg>)>,
    /// The Apple side's builder and the way back into this thread's queue.
    apple: Option<(AppleStart, mpsc::Sender<CoreMsg>)>,
}

/// Resolves one link on its own worker: oEmbed metadata, then the artwork into
/// the in-memory store. A failed artwork download only leaves the cover blank.
fn resolve_soundcloud(request: LinkRequest, art: &MemoryArt) -> ResolvedLink {
    let http = HttpOEmbed::new();
    resolve_link(request, &http, |remote| {
        let artwork = soundcloud::artwork(&http, remote).ok()?;
        let kind = match artwork.kind {
            ArtworkKind::Jpeg => ArtKind::Jpeg,
            ArtworkKind::Png => ArtKind::Png,
        };
        Some(art.insert(remote, kind, artwork.bytes))
    })
}

/// Delivers messages to the page. False when the sink is gone.
fn deliver(sink: &mut impl FnMut(CoreEvent) -> bool, messages: Vec<Outbound>) -> bool {
    messages.is_empty() || sink(CoreEvent::Deliver(messages))
}

/// Tells the host the saved folders changed. A failed write also tells the page, once.
fn roots_changed(
    router: &mut Router,
    library: &LibraryRuntime,
    outcome: RootsOutcome,
    sink: &mut impl FnMut(CoreEvent) -> bool,
) -> bool {
    if outcome == RootsOutcome::Unchanged {
        return true;
    }
    let mut messages = library_host::roots_changed(router, library.roots());
    // Every folder change starts a scan, so the page shows one at once.
    messages.extend(library_host::scan_progress(router, 0));
    if outcome == RootsOutcome::SaveFailed {
        messages.push(Outbound::SettingsSaveFailed);
    }
    deliver(sink, messages)
}

fn apply_request(
    request: LibraryRequest,
    router: &mut Router,
    library: &mut LibraryRuntime,
    gate: &mut RequestGate,
    sink: &mut impl FnMut(CoreEvent) -> bool,
) -> bool {
    if !gate.admit(request, Instant::now()) {
        return true;
    }
    // Every scan reads the artwork choice as it is now, whichever request starts it.
    library.set_scan_options(banana_library::ScanOptions {
        prefer_embedded: router.preferences().prefer_embedded_art,
    });
    match request {
        LibraryRequest::PickFolder => sink(CoreEvent::PickFolder {
            roots: library.roots().to_vec(),
        }),
        LibraryRequest::RemoveFolder(index) => {
            let outcome = library.remove_root(index);
            roots_changed(router, library, outcome, sink)
        }
        LibraryRequest::Rescan | LibraryRequest::RescanArtwork => {
            library.rescan();
            deliver(sink, library_host::scan_progress(router, 0))
        }
        LibraryRequest::ClearArtCache => {
            if library.clear_art().is_err() {
                let _ = writeln!(io::stderr().lock(), "core art cache clear failed");
            }
            deliver(sink, library_host::scan_progress(router, 0))
        }
    }
}

fn on_scan_event(
    event: WorkerEvent,
    router: &mut Router,
    library: &mut LibraryRuntime,
    sink: &mut impl FnMut(CoreEvent) -> bool,
) -> bool {
    if !library.accept_scan_event(&event) {
        return true;
    }
    match event {
        WorkerEvent::Progress { found, .. } => {
            deliver(sink, library_host::scan_progress(router, found))
        }
        WorkerEvent::Failed { .. } => deliver(sink, library_host::scan_failed(router)),
        WorkerEvent::Done { output, .. } => match library.finish_scan(*output) {
            ScanResult::Cancelled => {
                let (songs, skipped) = library.idle();
                deliver(sink, library_host::scan_idle(router, songs, skipped))
            }
            ScanResult::Ready {
                library: done,
                skipped,
            } => deliver(sink, library_host::scan_done(router, *done, skipped)),
        },
    }
}

/// Runs the page's folder requests that the router queued.
fn apply_queued_requests(
    router: &mut Router,
    library: &mut Option<LibraryRuntime>,
    gate: &mut RequestGate,
    sink: &mut impl FnMut(CoreEvent) -> bool,
) -> bool {
    let requests = library_host::take_requests(router);
    let Some(library) = library.as_mut() else {
        return true;
    };
    requests
        .into_iter()
        .all(|request| apply_request(request, router, library, gate, sink))
}

fn run(
    start: Startup,
    rx: mpsc::Receiver<CoreMsg>,
    mut sink: impl FnMut(CoreEvent) -> bool,
    mut on_tick: impl FnMut(u64),
) {
    let Startup {
        mode,
        prefs,
        mut store,
        library,
        scan_tx,
        soundcloud,
        apple,
    } = start;
    let resume_store = library
        .as_ref()
        .map(|setup| resume_backend(&setup.data_dir));
    // live slice: take_wiped
    let mut library = match (library, scan_tx) {
        (Some(setup), Some(tx)) => {
            match LibraryRuntime::start(setup, move |event| tx.send(CoreMsg::Scan(event)).is_ok()) {
                Ok(runtime) => Some(runtime),
                Err(_) => {
                    let _ = writeln!(io::stderr().lock(), "core library unavailable");
                    None
                }
            }
        }
        _ => None,
    };
    // With a library the saved folders pick the mode: Local over the cached
    // library when there are folders, Demo (with the engine ready) when not.
    let mut router = match library.as_mut().and_then(|runtime| {
        let engine = runtime.take_engine()?;
        let initial = runtime.take_initial();
        Some(library_host::build_router(engine, runtime.roots(), initial))
    }) {
        Some(router) => router,
        None => Router::new(mode),
    };
    router.set_preferences(prefs);
    if soundcloud.is_some() {
        router.enable_soundcloud();
    }
    // Decided once, here: the mode never follows the helper's status later.
    let mut apple = apple.map(|(start, tx)| start(tx));
    if let Some(side) = &apple {
        if side.wants_local() {
            router.start_apple_route();
        } else {
            router.enable_apple();
        }
        // The saved level was applied before the route existed; seed Apple now that it can receive it.
        router.sync_apple_volume();
    }
    let mut playback_file = resume_store.map(|backend| {
        let enabled = router.preferences().resume;
        let saved = enabled.then(|| load_resume(&backend)).flatten();
        router.stage_resume(saved.clone());
        PlaybackFile::new(backend, saved, enabled)
    });
    let mut gate = RequestGate::default();
    let discord = if crate::discord_rpc::configured_client_id().is_some() {
        router.enable_discord();
        Some(DiscordPresence::start())
    } else {
        None
    };
    let mut last_discord_on = false;
    let mut catalog = soundcloud.as_ref().and_then(|(_, tx)| {
        let origin = option_env!("BANANA_SOUNDCLOUD_BROKER_URL")?;
        SoundCloudCatalog::spawn(origin, tx.clone())
    });
    let account_worker = soundcloud.as_ref().and_then(|(_, tx)| {
        let origin = option_env!("BANANA_SOUNDCLOUD_BROKER_URL")?;
        soundcloud_account::spawn(origin, tx.clone())
    });
    let mut catalog_available = false;
    let mut account_status = AccountStatus::unavailable();
    let clock = Instant::now();
    let mut next_tick = clock + TICK_INTERVAL;

    loop {
        match rx.recv_timeout(next_tick.saturating_duration_since(Instant::now())) {
            Ok(CoreMsg::Frame(sender, bytes)) => {
                let decoded = banana_ipc::decode(&bytes, sender);
                if let Ok((id, Inbound::SoundCloudSearch { query })) = decoded {
                    if catalog_available
                        && catalog
                            .as_mut()
                            .is_some_and(|queue| queue.submit((id, query)))
                    {
                        continue;
                    }
                    if !deliver(
                        &mut sink,
                        vec![catalog_result(id, Err(banana_api::ApiError::Offline))],
                    ) {
                        break;
                    }
                    continue;
                }
                if matches!(decoded, Ok((_, Inbound::SoundCloudSignIn))) {
                    if let Some(worker) = &account_worker {
                        let _ = worker.send(AccountCommand::StartSignIn);
                    } else if !deliver(&mut sink, vec![AccountStatus::unavailable().to_outbound()])
                    {
                        break;
                    }
                    continue;
                }
                if matches!(decoded, Ok((_, Inbound::SoundCloudSignOut))) {
                    if let Some(worker) = &account_worker {
                        let _ = worker.send(AccountCommand::SignOut);
                    } else {
                        account_status = AccountStatus::unavailable();
                        if !deliver(&mut sink, vec![account_status.to_outbound()]) {
                            break;
                        }
                    }
                    continue;
                }
                let asked_settings = matches!(decoded, Ok((_, Inbound::RequestSettings)));
                let mut messages = match decoded {
                    Ok((id, message)) => router.relay_with_id(id, message),
                    Err(_) => router.handle(sender, &bytes),
                };
                if asked_settings && catalog.is_some() {
                    messages.push(Outbound::SoundCloudCatalogStatus {
                        available: catalog_available,
                    });
                }
                if asked_settings && soundcloud.is_some() {
                    messages.push(account_status.to_outbound());
                }
                if let (Some((art, tx)), Some(request)) =
                    (&soundcloud, router.take_soundcloud_link())
                {
                    let (art, tx) = (Arc::clone(art), tx.clone());
                    let started = thread::Builder::new()
                        .name("banana-soundcloud-link".into())
                        .spawn(move || {
                            let resolved = resolve_soundcloud(request, &art);
                            let _ = tx.send(CoreMsg::SoundCloudLink(resolved));
                        });
                    if started.is_err() {
                        messages.extend(router.soundcloud_lookup_start_failed());
                    }
                }
                drop_shell_errors(sender, &mut messages);
                drain_log(&mut router);
                if !messages.is_empty() && !sink(CoreEvent::Deliver(messages)) {
                    break;
                }
                if !flush_prefs(&mut router, &mut *store, &mut sink) {
                    break;
                }
                if !apply_queued_requests(&mut router, &mut library, &mut gate, &mut sink) {
                    break;
                }
                if router.quit_requested() {
                    if let Some(file) = &mut playback_file {
                        file.flush(&mut router, Instant::now(), true);
                    }
                    let _ = sink(CoreEvent::Quit);
                    return;
                }
            }
            Ok(CoreMsg::SoundCloudCatalogStatus(available)) => {
                catalog_available = available;
                if let Some(worker) = &account_worker {
                    let _ = worker.send(AccountCommand::BrokerAvailable(available));
                }
                if !deliver(
                    &mut sink,
                    vec![Outbound::SoundCloudCatalogStatus { available }],
                ) {
                    break;
                }
            }
            Ok(CoreMsg::SoundCloudAccountStatus(status)) => {
                account_status = status;
                if !deliver(&mut sink, vec![account_status.to_outbound()]) {
                    break;
                }
            }
            Ok(CoreMsg::SoundCloudAuthUrl(url)) => {
                if !sink(CoreEvent::OpenAuthUrl(url)) {
                    break;
                }
            }
            Ok(CoreMsg::SoundCloudCallback(url)) => {
                if let Some(worker) = &account_worker {
                    let _ = worker.send(AccountCommand::Callback(url));
                }
            }
            Ok(CoreMsg::SoundCloudSearchResults(id, result)) => {
                let mut messages = vec![catalog_result(id, result)];
                if let Some(failed_id) = catalog.as_mut().and_then(CatalogSearchQueue::complete) {
                    messages.push(catalog_result(
                        failed_id,
                        Err(banana_api::ApiError::Offline),
                    ));
                }
                if !deliver(&mut sink, messages) {
                    break;
                }
            }
            Ok(CoreMsg::SoundCloudLink(result)) => {
                if !deliver(&mut sink, router.finish_soundcloud_link(result)) {
                    break;
                }
            }
            Ok(CoreMsg::SoundCloudReport(report)) => {
                if !deliver(&mut sink, router.report_soundcloud(report)) {
                    break;
                }
            }
            Ok(CoreMsg::ReplyError(code)) => {
                if !sink(CoreEvent::Deliver(vec![Outbound::Error { code }])) {
                    break;
                }
            }
            Ok(CoreMsg::RootAdded(root)) => {
                if let Some(runtime) = library.as_mut() {
                    let outcome = runtime.add_root(root);
                    if !roots_changed(&mut router, runtime, outcome, &mut sink) {
                        break;
                    }
                }
            }
            Ok(CoreMsg::Library(request)) => {
                if let Some(runtime) = library.as_mut()
                    && !apply_request(request, &mut router, runtime, &mut gate, &mut sink)
                {
                    break;
                }
            }
            Ok(CoreMsg::Startup(control)) => router.set_startup_registration(control.0),
            Ok(CoreMsg::PickerClosed) => gate.picker_closed(),
            Ok(CoreMsg::Apple(event)) => {
                let messages = router.apple_event(event);
                drain_log(&mut router);
                if !deliver(&mut sink, messages) {
                    break;
                }
            }
            Ok(CoreMsg::AppleLog(line)) => log_line(&line),
            Ok(CoreMsg::Scan(event)) => {
                if let Some(runtime) = library.as_mut()
                    && !on_scan_event(event, &mut router, runtime, &mut sink)
                {
                    break;
                }
            }
            Ok(CoreMsg::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }

        let now = Instant::now();
        if now >= next_tick {
            #[cfg(windows)]
            if let Some(runtime) = library.as_mut()
                && runtime.watch_for_changes(router.preferences().watch_folders, now)
                && !deliver(&mut sink, library_host::scan_progress(&mut router, 0))
            {
                break;
            }
            let now_ms = now
                .duration_since(clock)
                .as_millis()
                .try_into()
                .unwrap_or(u64::MAX);
            let messages = router.tick(now_ms);
            drain_log(&mut router);
            on_tick(now_ms);
            if let Some(presence) = &discord {
                let discord_on = router.preferences().discord;
                if discord_on || last_discord_on {
                    let track = if discord_on {
                        presence_from_snapshot(&router.snapshot())
                    } else {
                        None
                    };
                    presence.update(discord_on, track);
                    last_discord_on = discord_on;
                }
            }
            next_tick = now + TICK_INTERVAL;
            if !messages.is_empty() && !sink(CoreEvent::Deliver(messages)) {
                break;
            }
            if router.quit_requested() {
                if let Some(file) = &mut playback_file {
                    file.flush(&mut router, Instant::now(), true);
                }
                let _ = sink(CoreEvent::Quit);
                return;
            }
        }
        if let Some(file) = &mut playback_file {
            file.flush(&mut router, now, false);
        }
        let commands = router.take_soundcloud_commands();
        if !commands.is_empty() && !sink(CoreEvent::SoundCloud(commands)) {
            break;
        }
        router.sync_queue_art();
        let requests = router.take_apple_requests();
        if let Some(side) = apple.as_mut()
            && !requests.is_empty()
        {
            side.send(requests);
        }
    }
    if let Some(file) = &mut playback_file {
        file.flush(&mut router, Instant::now(), true);
    }
}
