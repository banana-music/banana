//! Media keys, system playback metadata, key deduplication, tray and close rules.

use crate::OsError;
use banana_core::account::{AccountScoped, WipeReason};
use banana_core::track::PlainText;
use std::cell::Cell;
use std::fmt;

thread_local! {
    static MOCK_HANDLER_ATTACHED: Cell<bool> = const { Cell::new(false) };
}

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
        if self.handler.is_some() || MOCK_HANDLER_ATTACHED.with(Cell::get) {
            return Err(OsError::DuplicateHandler);
        }
        self.handler = Some(handler);
        MOCK_HANDLER_ATTACHED.with(|attached| attached.set(true));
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
        if self.handler.is_some() {
            MOCK_HANDLER_ATTACHED.with(|attached| attached.set(false));
            self.handler = None;
        }
    }
}

impl Drop for MockMediaControls {
    fn drop(&mut self) {
        if self.handler.is_some() {
            MOCK_HANDLER_ATTACHED.with(|attached| attached.set(false));
            self.handler = None;
        }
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

/// Flags the Electron shell MUST pass so Chromium registers no media session
/// or hardware key handler of its own (no duplicate SMTC/MPRIS entry).
pub const CHROMIUM_DISABLE_MEDIA_FEATURES: &str = "HardwareMediaKeyHandling,MediaSessionService";

/// Tray menu actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayAction {
    ShowWindow,
    PlayPause,
    Next,
    Previous,
    Quit,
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
