//! The only place the desktop talks to `banana-host` about the local library.
//!
//! Every function takes the router and returns the messages to deliver to the
//! page, so the core thread only moves data between the scan runtime and the
//! host. The host never does I/O: it gets finished results and queues requests
//! for the shell ([`ShellRequest`]).

use banana_core::track::PlainText;
use banana_host::{Router, ShellRequest};
use banana_ipc::{LocalLibrary, Outbound, ScanStatus, Skipped};
use banana_playback::PlaybackEngine;

/// A request the page made of the shell about local folders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibraryRequest {
    /// Open the folder picker.
    PickFolder,
    /// Remove the folder at this position in the saved list.
    RemoveFolder(usize),
    /// Scan the saved folders again.
    Rescan,
    /// Scan again because the artwork choice changed. Runs even right after another scan request.
    RescanArtwork,
    /// Delete the artwork cache and rebuild it.
    ClearArtCache,
}

impl From<ShellRequest> for LibraryRequest {
    fn from(request: ShellRequest) -> Self {
        match request {
            ShellRequest::PickFolder => Self::PickFolder,
            ShellRequest::RemoveRoot(index) => Self::RemoveFolder(usize::from(index)),
            ShellRequest::Rescan => Self::Rescan,
            ShellRequest::RescanArtwork => Self::RescanArtwork,
            ShellRequest::ClearArtCache => Self::ClearArtCache,
        }
    }
}

fn labels(roots: &[String]) -> Vec<PlainText> {
    roots.iter().map(|root| PlainText::sanitize(root)).collect()
}

/// Builds the router at start-up. With saved folders it starts in Local mode
/// over the cached library (empty if there is no cache yet) and shows a scan in
/// progress, since the runtime always rescans on start. With none it starts in
/// Demo with the local engine ready for the first folder.
///
/// The page has not loaded yet, so the settings messages these calls return are
/// dropped: the page asks for the settings itself.
pub fn build_router(
    engine: Box<dyn PlaybackEngine + Send>,
    roots: &[String],
    initial: Option<LocalLibrary>,
) -> Router {
    if roots.is_empty() {
        return Router::with_engines(engine);
    }
    let mut router = Router::with_local(engine, initial.unwrap_or_default());
    let _ = router.set_roots(labels(roots));
    let _ = router.set_scan_status(ScanStatus::Scanning { found: 0 });
    router
}

/// Requests from the page since the last call, in the order it made them.
pub fn take_requests(router: &mut Router) -> Vec<LibraryRequest> {
    router
        .take_shell_requests()
        .into_iter()
        .map(LibraryRequest::from)
        .collect()
}

/// The saved folder list changed. The host switches between Demo (no folders)
/// and Local (some), and returns the settings and, on a switch, the empty queue.
pub fn roots_changed(router: &mut Router, roots: &[String]) -> Vec<Outbound> {
    router.set_roots(labels(roots))
}

/// A scan finished. The library is installed before the Idle status goes out,
/// so a page that pulls on seeing Idle never reads the old library.
pub fn scan_done(router: &mut Router, library: LocalLibrary, skipped: Skipped) -> Vec<Outbound> {
    let songs = u32::try_from(library.songs.len()).unwrap_or(u32::MAX);
    router.set_library(library);
    let mut messages = router.set_scan_status(ScanStatus::Idle { songs, skipped });
    messages.extend(router.restore_paused());
    messages
}

/// The saved folders the finished scan could not reach. Call before [`scan_done`], which sends the settings.
pub fn missing_folders(router: &mut Router, folders: &[String]) {
    router.set_missing_folders(labels(folders));
}

/// A scan is running and has found this many playable files so far.
pub fn scan_progress(router: &mut Router, found: u32) -> Vec<Outbound> {
    router.set_scan_status(ScanStatus::Scanning { found })
}

/// A scan was cancelled with no new one behind it: the previous library stays.
pub fn scan_idle(router: &mut Router, songs: u32, skipped: Skipped) -> Vec<Outbound> {
    router.set_scan_status(ScanStatus::Idle { songs, skipped })
}

/// A scan could not finish. The previous library stays.
pub fn scan_failed(router: &mut Router) -> Vec<Outbound> {
    router.set_scan_status(ScanStatus::Failed)
}
