//! banana-os: media controls, single instance, tray contract, window themes, redacted diagnostics.

mod diagnostics;
mod instance;
mod media;
#[cfg(test)]
mod tests;
mod window_theme;

pub use diagnostics::{DiagnosticsBuilder, DiagnosticsBundle};
pub use instance::{InstanceGuard, InstanceOutcome, MockInstanceGuard};
pub use media::{
    CHROMIUM_DISABLE_MEDIA_FEATURES, CloseOutcome, DEMO_ALBUM_TITLE, KeyDeduper, MediaControls,
    MediaKey, MediaPlayback, MockMediaControls, NowPlayingMeta, TRAY_MENU_ITEMS, TrayAction,
    accept_media_key_action, media_key_to_tray_action, on_window_close, snapshot_to_media,
    tray_menu_id_to_action,
};
pub use window_theme::{
    BLACK_BACKGROUND, CHRISTMAS_BACKGROUND, DARK_BACKGROUND, Frame, LIGHT_BACKGROUND,
};

/// Platform integration failures. Display strings carry no payload values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum OsError {
    #[error("a media key handler is already attached")]
    DuplicateHandler,
    #[error("platform integration unavailable")]
    Unavailable,
    #[error("another instance is running")]
    AlreadyRunning,
    #[error("diagnostics still contain a secret")]
    SecretInDiagnostics,
}
