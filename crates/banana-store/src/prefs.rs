//! Device preferences: an allowlisted JSON document with clamping and reset-on-bad-input.

use banana_core::{
    discord::DiscordCard,
    sound::{OutputQuality, SoundSettings, StreamQuality},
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
    /// How good streamed songs are. Files written before this field existed load with High quality streaming on, and so does a
    /// value this build does not know, without touching the rest of the file.
    #[serde(deserialize_with = "or_default")]
    pub stream_quality: StreamQuality,
    /// Local artwork: the cover inside a file before cover.jpg in its folder. Files written before this field existed
    /// load as `true`.
    pub prefer_embedded_art: bool,
    /// Scan the library again when files change in a saved music folder. Off until the user turns it on.
    pub watch_folders: bool,
    /// Show the current song in Discord via its local RPC pipe, or its socket on a Mac. Off until the user turns it on.
    pub discord: bool,
    /// What the Discord card shows. Files written before this field existed load with the card's defaults, and so does a
    /// value this build does not know, without touching the rest of the file.
    #[serde(deserialize_with = "or_default")]
    pub discord_card: DiscordCard,
    /// Look up lyrics on LRCLIB for a song with none of its own. On until the user turns it off.
    pub online_lyrics: bool,
    /// Ask GitHub at launch whether a newer Banana is released. On until the user turns it off.
    pub auto_update: bool,
    /// Whether Banana may show the Spotify account's library (liked songs). Yes or no only. Off in files written before it
    /// existed, so nobody connected before sees it without pressing Show my Spotify library. Connect turns it on, Disconnect
    /// off.
    pub spotify_library: bool,
    /// Whether Home shows SoundCloud. Yes or no only. Off in files written before it existed, so nobody who had the add-on
    /// before is asked about without pressing Show SoundCloud on Home. Installing the add-on turns it on, uninstalling off.
    pub soundcloud_home: bool,
    /// Whether the button that offers SoundCloud on Home was put away. Uninstalling the add-on brings it back.
    pub soundcloud_home_hidden: bool,
    /// The newest version whose notice the user put away.
    #[serde(
        deserialize_with = "or_default",
        skip_serializing_if = "Option::is_none"
    )]
    pub dismissed_update: Option<String>,
    /// The user's local playlist genre labels, in oldest-first order.
    #[serde(deserialize_with = "or_default", skip_serializing_if = "Vec::is_empty")]
    pub playlist_genres: Vec<(String, String)>,
    /// How much earlier (positive) or later (negative) synced lyrics show for a song, in milliseconds, by the song's
    /// key from the page, in oldest-first order. Files written before this field existed load with none.
    #[serde(deserialize_with = "or_default", skip_serializing_if = "Vec::is_empty")]
    pub lyrics_offsets: Vec<(String, i32)>,
    /// An Apple Music sign out that was asked for and not yet answered, so the next start does it. Yes or no only.
    #[serde(
        deserialize_with = "or_default",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub apple_sign_out_owed: bool,
    /// What the Apple Music player last said about a sign-in on this PC: yes, no, or not known. Banana starts the player by
    /// itself only when there may be one. Yes or no only.
    #[serde(
        deserialize_with = "or_default",
        skip_serializing_if = "Option::is_none"
    )]
    pub apple_signed_in: Option<bool>,
    /// Whether Banana may ask Apple Music for the video, logo and banner of the Spotify and SoundCloud artists the
    /// listener opens: yes, no, or not asked yet. Not asked yet in files written before it existed. Yes or no only.
    #[serde(
        deserialize_with = "or_default",
        skip_serializing_if = "Option::is_none"
    )]
    pub apple_artist_look: Option<bool>,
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
            stream_quality: StreamQuality::default(),
            prefer_embedded_art: true,
            watch_folders: false,
            discord: false,
            discord_card: DiscordCard::default(),
            online_lyrics: true,
            auto_update: true,
            spotify_library: false,
            soundcloud_home: false,
            soundcloud_home_hidden: false,
            dismissed_update: None,
            playlist_genres: Vec::new(),
            lyrics_offsets: Vec::new(),
            apple_sign_out_owed: false,
            apple_signed_in: None,
            apple_artist_look: None,
        }
    }
}

const MAX_PLAYLIST_GENRES: usize = 512;
/// The songs with a lyrics timing of their own. A new one drops the oldest.
pub const MAX_LYRICS_OFFSETS: usize = 512;
/// The longest key, in bytes, and the largest timing either way, in milliseconds.
pub const MAX_LYRICS_OFFSET_KEY: usize = 256;
pub const MAX_LYRICS_OFFSET_MS: i32 = 10_000;
/// The timing moves in steps of this many milliseconds.
pub const LYRICS_OFFSET_STEP_MS: i32 = 250;

impl Preferences {
    /// The settings that replace a file which is there but cannot be used: the defaults, with online lyrics off. A
    /// listener who turned the lookups off must not have them back without a word.
    pub fn reset() -> Self {
        Self {
            online_lyrics: false,
            ..Self::default()
        }
    }

    pub fn playlist_genre(&self, key: &str) -> Option<&str> {
        self.playlist_genres
            .iter()
            .find(|(id, _)| id == key)
            .map(|(_, genre)| genre.as_str())
    }

    pub fn set_playlist_genre(&mut self, key: String, genre: Option<String>) -> bool {
        let valid_key = key.strip_prefix("apple:").is_some_and(|id| {
            id.len() == 64
                && id
                    .bytes()
                    .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
        }) || key.strip_prefix("local:").is_some_and(|id| {
            !id.is_empty()
                && id.len() <= 250
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        });
        if !valid_key
            || genre.as_ref().is_some_and(|name| {
                name.trim().is_empty()
                    || name.len() > 384
                    || name.chars().count() > 96
                    || name.chars().any(char::is_control)
                    || name.eq_ignore_ascii_case("music")
            })
        {
            return false;
        }
        self.playlist_genres.retain(|(id, _)| id != &key);
        if let Some(genre) = genre {
            if self.playlist_genres.len() == MAX_PLAYLIST_GENRES {
                self.playlist_genres.remove(0);
            }
            self.playlist_genres.push((key, genre));
        }
        true
    }

    fn normalize_playlist_genres(&mut self) {
        for (key, genre) in std::mem::take(&mut self.playlist_genres) {
            self.set_playlist_genre(key, Some(genre));
        }
    }

    /// The lyrics timing saved for a song, or 0.
    pub fn lyrics_offset(&self, key: &str) -> i32 {
        self.lyrics_offsets
            .iter()
            .find(|(id, _)| id == key)
            .map_or(0, |&(_, ms)| ms)
    }

    /// Saves a song's lyrics timing, rounded to the nearest step and kept within the limit. 0 removes it. A key must be
    /// printable ASCII without spaces, quotes or backslashes, so the file never needs escapes and its size stays known.
    /// Returns false, and changes nothing, for a key that breaks these rules.
    pub fn set_lyrics_offset(&mut self, key: String, ms: i32) -> bool {
        let valid_key = !key.is_empty()
            && key.len() <= MAX_LYRICS_OFFSET_KEY
            && key
                .bytes()
                .all(|b| b.is_ascii_graphic() && b != b'"' && b != b'\\');
        if !valid_key {
            return false;
        }
        // Halves round away from 0. The limit is a whole number of steps, so the result stays within it.
        let clamped = ms.clamp(-MAX_LYRICS_OFFSET_MS, MAX_LYRICS_OFFSET_MS);
        let half = LYRICS_OFFSET_STEP_MS / 2;
        let ms = (clamped + if clamped < 0 { -half } else { half }) / LYRICS_OFFSET_STEP_MS
            * LYRICS_OFFSET_STEP_MS;
        self.lyrics_offsets.retain(|(id, _)| id != &key);
        if ms != 0 {
            if self.lyrics_offsets.len() >= MAX_LYRICS_OFFSETS {
                self.lyrics_offsets.remove(0);
            }
            self.lyrics_offsets.push((key, ms));
        }
        true
    }

    fn normalize_lyrics_offsets(&mut self) {
        for (key, ms) in std::mem::take(&mut self.lyrics_offsets) {
            self.set_lyrics_offset(key, ms);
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

/// Hard cap on the stored preference document in bytes: 360 KiB for the settings and the most playlist genres, and 136 KiB
/// for the most lyrics timings (512 of at most 268 bytes each).
pub const MAX_PREFS_BYTES: usize = 507_904;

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
/// files load [`Preferences::reset`] and return the warning. Values are clamped.
pub fn load_prefs(b: &dyn PrefsBackend) -> (Preferences, Option<PrefsWarning>) {
    let defaults = Preferences::default();
    // The update check asks GitHub, so a file that still says it is off keeps it off. A sign-out of Apple Music that Banana
    // still owes is kept, and so is what the player last said about a sign-in; without them the sign-out never happens.
    let reset = |bytes: &[u8]| {
        let mut prefs = Preferences::reset();
        if let Ok(saved) = serde_json::from_slice::<serde_json::Value>(bytes) {
            prefs.auto_update = saved["autoUpdate"] != false;
            prefs.apple_sign_out_owed = saved["appleSignOutOwed"] == true;
            prefs.apple_signed_in = saved["appleSignedIn"].as_bool();
        }
        (prefs, Some(PrefsWarning::ResetToDefaults))
    };
    match b.read() {
        Ok(None) => (defaults, None),
        Ok(Some(bytes)) => {
            if bytes.len() > MAX_PREFS_BYTES {
                return reset(&[]);
            }
            match serde_json::from_slice::<Preferences>(&bytes) {
                Ok(mut prefs) => {
                    if prefs.schema != defaults.schema {
                        return reset(&bytes);
                    }
                    prefs.volume = prefs.volume.min(100);
                    prefs.sound = prefs.sound.sanitized();
                    prefs.normalize_playlist_genres();
                    prefs.normalize_lyrics_offsets();
                    (prefs, None)
                }
                Err(_) => reset(&bytes),
            }
        }
        Err(_) => reset(&[]),
    }
}

/// Serializes the allowlisted fields only and writes them atomically.
pub fn save_prefs(b: &mut dyn PrefsBackend, p: &Preferences) -> std::io::Result<()> {
    let mut normalized = Preferences {
        schema: 1,
        volume: p.volume.min(100),
        sound: p.sound.sanitized(),
        ..p.clone()
    };
    normalized.normalize_playlist_genres();
    normalized.normalize_lyrics_offsets();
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
