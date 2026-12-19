//! Settings wire types: what the page may change, and the host's answer.
//!
//! The host is the only source of truth. The page sends `setSetting` or
//! `setVolume` or `requestSettings` and renders the `settings` reply.

use banana_core::track::PlainText;
use serde::{Deserialize, Serialize};

/// The settings the page may change. Everything else is read-only here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SettingKey {
    KeepInTray,
    MediaKeys,
    /// Whether Windows opens Banana when the user signs in. The host reads and writes the system's own setting.
    OpenAtStartup,
    /// Use the cover inside a music file before the picture in its folder.
    PreferEmbedded,
}

/// Which source the app plays from. `Demo` until a folder is added.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LibMode {
    Demo,
    Local,
}

/// Settings that exist in the page but cannot be turned on. They read false. `OpenAtStartup` is listed only where the
/// system cannot register Banana (not Windows, or the registry cannot be read); the others stay locked everywhere for now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LockedSetting {
    OpenAtStartup,
    Discord,
    AutoUpdate,
}

/// Files a scan found but did not list, by reason.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Skipped {
    pub unsupported: u32,
    pub unreadable: u32,
    pub over_cap: u32,
}

/// Folder scan state. Internally tagged: `{"state":"idle",...}`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ScanStatus {
    Idle { songs: u32, skipped: Skipped },
    Scanning { found: u32 },
    Failed,
}

/// The host's complete answer about settings. Sent for `requestSettings`,
/// after settings or volume commands, and when a scan finishes.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsSnapshot {
    pub mode: LibMode,
    pub keep_in_tray: bool,
    pub media_keys: bool,
    /// Whether Windows will open Banana at sign in, read from the system when the snapshot was made. False, and listed in
    /// `locked`, where this PC cannot say.
    pub open_at_startup: bool,
    /// Local artwork: the cover inside a file before the picture in its folder (true), or the other way round.
    pub prefer_embedded: bool,
    pub volume: u8,
    pub muted: bool,
    pub locked: Vec<LockedSetting>,
    /// Folder roots as display text only. Empty until local folders exist.
    pub folders: Vec<PlainText>,
    pub scan: ScanStatus,
}

/// The settings locked off while nothing controls them: every one of them without a shell, as in tests and the demo.
pub const LOCKED_SETTINGS: [LockedSetting; 3] = [
    LockedSetting::OpenAtStartup,
    LockedSetting::Discord,
    LockedSetting::AutoUpdate,
];
