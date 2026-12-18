//! Media keys, system playback metadata, key deduplication, tray and close rules.

use crate::OsError;
use banana_core::account::{AccountScoped, WipeReason};
use banana_core::track::PlainText;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};

static MOCK_HANDLER_ATTACHED: AtomicBool = AtomicBool::new(false);

/// Hardware or tray media key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKey {
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
    Stop,
}

impl MediaKey {
    fn slot(self) -> usize {
        match self {
            Self::Play => 0,
            Self::Pause => 1,
            Self::Toggle => 2,
            Self::Next => 3,
            Self::Previous => 4,
            Self::Stop => 5,
        }
    }
}

/// Playback state reported to the operating system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaPlayback {
    Stopped,
    Paused { position_ms: u32 },
    Playing { position_ms: u32 },
}

/// Metadata shown in the system media panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NowPlayingMeta {
    pub title: PlainText,
    pub artist: PlainText,
    pub album: Option<PlainText>,
    pub duration_ms: Option<u32>,
}

/// Album title reported to the system media panel while in Demo mode.
pub const DEMO_ALBUM_TITLE: &str = "Silent demo";

/// Maps a queue snapshot to system media metadata and playback state.
/// `Locked` and an open queue with no current track clear metadata and stop
/// playback. Demo mode reports [`DEMO_ALBUM_TITLE`] instead of the track album.
pub fn snapshot_to_media(
    snapshot: &banana_core::session::QueueSnapshot,
    demo_mode: bool,
) -> (Option<NowPlayingMeta>, MediaPlayback) {
    use banana_core::session::QueueSnapshot;
    match snapshot {
        QueueSnapshot::Locked { .. } | QueueSnapshot::Open { current: None, .. } => {
            (None, MediaPlayback::Stopped)
        }
        QueueSnapshot::Open {
            current: Some(view),
            playing,
            position_ms,
            ..
        } => {
            let track = &view.entry.track;
            let meta = NowPlayingMeta {
                title: track.title.clone(),
                artist: track.artist.clone(),
                album: if demo_mode {
                    Some(PlainText::sanitize(DEMO_ALBUM_TITLE))
                } else {
                    track.album.clone()
                },
                duration_ms: track.duration_ms,
            };
            let playback = if *playing {
                MediaPlayback::Playing {
                    position_ms: *position_ms,
                }
            } else {
                MediaPlayback::Paused {
                    position_ms: *position_ms,
                }
            };
            (Some(meta), playback)
        }
    }
}

/// Operating system media controls boundary.
pub trait MediaControls {
    /// Exactly one handler per process. A second attach -> DuplicateHandler.
    fn attach(&mut self, handler: Box<dyn FnMut(MediaKey) + Send>) -> Result<(), OsError>;
    fn set_metadata(&mut self, meta: Option<&NowPlayingMeta>) -> Result<(), OsError>;
    fn set_playback(&mut self, state: MediaPlayback) -> Result<(), OsError>;
    fn detach(&mut self);
}

/// Test double that records metadata and playback and delivers presses to the handler.
#[derive(Default)]
pub struct MockMediaControls {
    pub metadata: Option<NowPlayingMeta>,
    pub playback: Option<MediaPlayback>,
    handler: Option<Box<dyn FnMut(MediaKey) + Send>>,
}

impl fmt::Debug for MockMediaControls {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MockMediaControls")
            .field("metadata", &self.metadata)
            .field("playback", &self.playback)
            .field("handler_attached", &self.handler.is_some())
            .finish()
    }
}

impl MockMediaControls {
    /// Simulates the operating system delivering a key press.
    pub fn press(&mut self, key: MediaKey, _now_ms: u64) {
        if let Some(handler) = self.handler.as_mut() {
            handler(key);
        }
    }
}

impl MediaControls for MockMediaControls {
    fn attach(&mut self, handler: Box<dyn FnMut(MediaKey) + Send>) -> Result<(), OsError> {
        MOCK_HANDLER_ATTACHED
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .map_err(|_| OsError::DuplicateHandler)?;
        self.handler = Some(handler);
        Ok(())
    }

    fn set_metadata(&mut self, meta: Option<&NowPlayingMeta>) -> Result<(), OsError> {
        self.metadata = meta.cloned();
        Ok(())
    }

    fn set_playback(&mut self, state: MediaPlayback) -> Result<(), OsError> {
        self.playback = Some(state);
        Ok(())
    }

    fn detach(&mut self) {
        if let Some(handler) = self.handler.take() {
            MOCK_HANDLER_ATTACHED.store(false, Ordering::Release);
            drop(handler);
        }
    }
}

impl Drop for MockMediaControls {
    fn drop(&mut self) {
        self.detach();
    }
}

impl AccountScoped for MockMediaControls {
    fn wipe_account_state(&mut self, _reason: WipeReason) {
        self.metadata = None;
        self.playback = None;
    }
}

/// Drops a repeat of the same key within the window (one action per key).
#[derive(Debug)]
pub struct KeyDeduper {
    pub window_ms: u64,
    last_accepted: [Option<u64>; 6],
}

impl Default for KeyDeduper {
    fn default() -> Self {
        Self {
            window_ms: 250,
            last_accepted: [None; 6],
        }
    }
}

impl KeyDeduper {
    /// Returns true when the press should act; false when it repeats within
    /// `window_ms` of the same key's last accepted press. Different keys never
    /// block each other.
    pub fn accept(&mut self, key: MediaKey, now_ms: u64) -> bool {
        let slot = &mut self.last_accepted[key.slot()];
        match *slot {
            Some(previous) if now_ms.saturating_sub(previous) < self.window_ms => false,
            _ => {
                *slot = Some(now_ms);
                true
            }
        }
    }
}

/// Maps a media key to the tray action sent to the shell.
pub fn media_key_to_tray_action(key: MediaKey) -> Option<TrayAction> {
    match key {
        MediaKey::Play | MediaKey::Pause | MediaKey::Toggle => Some(TrayAction::PlayPause),
        MediaKey::Next => Some(TrayAction::Next),
        MediaKey::Previous => Some(TrayAction::Previous),
        MediaKey::Stop => None,
    }
}

/// Accepts a media key through the deduper and returns its tray action when accepted.
pub fn accept_media_key_action(
    deduper: &mut KeyDeduper,
    key: MediaKey,
    now_ms: u64,
) -> Option<TrayAction> {
    if deduper.accept(key, now_ms) {
        media_key_to_tray_action(key)
    } else {
        None
    }
}

/// Features the desktop shell passes to WebView2 in `AdditionalBrowserArguments`
/// as `--disable-features=HardwareMediaKeyHandling,MediaSessionService`, so the
/// web engine registers no media session or hardware key handler of its own
/// (no duplicate SMTC/MPRIS entry).
pub const CHROMIUM_DISABLE_MEDIA_FEATURES: &str = "HardwareMediaKeyHandling,MediaSessionService";

/// Tray menu actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayAction {
    ShowWindow,
    PlayPause,
    Next,
    Previous,
    ToggleShuffle,
    /// Moves repeat to its next mode (off, all, one), as the player bar's Repeat button does.
    CycleRepeat,
    Quit,
}

/// Tray menu entries as (id, label, action), in display order.
pub const TRAY_MENU_ITEMS: [(&str, &str, TrayAction); 5] = [
    ("show", "Show", TrayAction::ShowWindow),
    ("play_pause", "Play/Pause", TrayAction::PlayPause),
    ("next", "Next", TrayAction::Next),
    ("previous", "Previous", TrayAction::Previous),
    ("quit", "Quit", TrayAction::Quit),
];

/// Maps a tray menu item id to its action; unknown ids return None.
pub fn tray_menu_id_to_action(id: &str) -> Option<TrayAction> {
    TRAY_MENU_ITEMS
        .iter()
        .find_map(|(item_id, _, action)| (*item_id == id).then_some(*action))
}

/// What a window close request should do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseOutcome {
    HideToTray,
    EndSession,
}

/// Window close hides to tray when close_to_tray is on; explicit Quit ends the session.
pub fn on_window_close(close_to_tray: bool) -> CloseOutcome {
    if close_to_tray {
        CloseOutcome::HideToTray
    } else {
        CloseOutcome::EndSession
    }
}
