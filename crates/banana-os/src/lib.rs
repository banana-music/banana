//! banana-os: media controls, single instance, tray contract, redacted diagnostics. Lane: Orca.

mod diagnostics;
mod instance;
mod media;
#[cfg(test)]
mod tests;

pub use diagnostics::{DiagnosticsBuilder, DiagnosticsBundle};
pub use instance::{InstanceGuard, InstanceOutcome, MockInstanceGuard};
pub use media::{
    CHROMIUM_DISABLE_MEDIA_FEATURES, CloseOutcome, KeyDeduper, MediaControls, MediaKey,
    MediaPlayback, MockMediaControls, NowPlayingMeta, TrayAction, on_window_close,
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
