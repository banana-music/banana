//! Device preferences: an allowlisted JSON document with clamping and reset-on-bad-input.

use banana_core::{
    discord::DiscordCard,
    sound::{OutputQuality, SoundSettings},
};
use serde::{Deserialize, Serialize};

/// Whether the listener wants their Apple library indexed into local search.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LibrarySyncChoice {
    #[default]
    Ask,
    Enabled,
    Skipped,
}

/// Device preferences. Allowlisted fields only. Never credentials, queue,
/// library, history, artwork or account identifiers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Preferences {
    pub schema: u16,
    pub volume: u8,
    pub muted: bool,
    pub library_sync: LibrarySyncChoice,
    pub tour_dismissed: bool,
    /// "Keep in tray" in the page: closing the window hides it to the tray.
    pub close_to_tray: bool,
    /// Media keys control playback. Files written before this field existed
    /// load as `true`.
    pub media_keys: bool,
    /// Bring back the last local song, its position and Up next, paused, when Banana opens again. On until the user turns it off.
    pub resume: bool,
    /// The equalizer and loudness normalization for local playback. Files written before
    /// these existed load with the equalizer off and normalization off.
    pub sound: SoundSettings,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_device: Option<String>,
    /// Exclusive mode, rate, bit depth and resampler for local files. Files written before this field existed load
    /// with shared mode, the file's own rate and depth, and the balanced resampler Banana always used.
    /// A value this build does not know (from a newer Banana) resets these choices only, not the whole file.
    #[serde(deserialize_with = "or_default")]
    pub output_quality: OutputQuality,
    /// Local artwork: the cover inside a file before cover.jpg in its folder. Files written before this field existed
    /// load as `true`.
    pub prefer_embedded_art: bool,
    /// Scan the library again when files change in a saved music folder. Off until the user turns it on.
    pub watch_folders: bool,
    /// Show the current song in Discord via the local RPC named pipe. Off until the user turns it on.
    pub discord: bool,
    /// What the Discord card shows. Files written before this field existed load with the card's defaults, and so does a
    /// value this build does not know, without touching the rest of the file.
    #[serde(deserialize_with = "or_default")]
    pub discord_card: DiscordCard,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            schema: 1,
            volume: 70,
            muted: false,
            library_sync: LibrarySyncChoice::Ask,
            tour_dismissed: false,
            close_to_tray: true,
            media_keys: true,
            resume: true,
            sound: SoundSettings::default(),
            output_device: None,
            output_quality: OutputQuality::default(),
            prefer_embedded_art: true,
            watch_folders: false,
            discord: false,
            discord_card: DiscordCard::default(),
        }
    }
}

/// Reads a field, or its default when the stored value does not fit this build.
fn or_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(T::deserialize(value).unwrap_or_default())
}

/// Hard cap on the stored preference document in bytes.
pub const MAX_PREFS_BYTES: usize = 16_384;

/// Persistence boundary for the preference document.
pub trait PrefsBackend {
    fn read(&self) -> std::io::Result<Option<Vec<u8>>>;
    /// Write to a temp file then rename.
    fn write_atomic(&mut self, bytes: &[u8]) -> std::io::Result<()>;
}

/// In-memory backend used by tests and the silent demo.
#[derive(Debug, Default)]
pub struct MemoryPrefsBackend {
    bytes: Option<Vec<u8>>,
}

impl PrefsBackend for MemoryPrefsBackend {
    fn read(&self) -> std::io::Result<Option<Vec<u8>>> {
        Ok(self.bytes.clone())
    }

    fn write_atomic(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.bytes = Some(bytes.to_vec());
        Ok(())
    }
}

/// Reason the caller may want to tell the listener their settings were reset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrefsWarning {
    ResetToDefaults,
}

/// Unknown fields are ignored on load and dropped on save. Oversize or invalid
/// files load defaults and return the warning. Values are clamped.
pub fn load_prefs(b: &dyn PrefsBackend) -> (Preferences, Option<PrefsWarning>) {
    let defaults = Preferences::default();
    match b.read() {
        Ok(None) => (defaults, None),
        Ok(Some(bytes)) => {
            if bytes.len() > MAX_PREFS_BYTES {
                return (defaults, Some(PrefsWarning::ResetToDefaults));
            }
            match serde_json::from_slice::<Preferences>(&bytes) {
                Ok(mut prefs) => {
                    if prefs.schema != defaults.schema {
                        return (defaults, Some(PrefsWarning::ResetToDefaults));
                    }
                    prefs.volume = prefs.volume.min(100);
                    prefs.sound = prefs.sound.sanitized();
                    (prefs, None)
                }
                Err(_) => (defaults, Some(PrefsWarning::ResetToDefaults)),
            }
        }
        Err(_) => (defaults, Some(PrefsWarning::ResetToDefaults)),
    }
}

/// Serializes the allowlisted fields only and writes them atomically.
pub fn save_prefs(b: &mut dyn PrefsBackend, p: &Preferences) -> std::io::Result<()> {
    let normalized = Preferences {
        schema: 1,
        volume: p.volume.min(100),
        sound: p.sound.sanitized(),
        ..p.clone()
    };
    let bytes = serde_json::to_vec(&normalized).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "preferences could not be encoded",
        )
    })?;
    if bytes.len() > MAX_PREFS_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "preferences exceed the size limit",
        ));
    }
    b.write_atomic(&bytes)
}
