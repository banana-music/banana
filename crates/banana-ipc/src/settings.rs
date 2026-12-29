//! Settings wire types: what the page may change, and the host's answer.
//!
//! The host is the only source of truth. The page sends `setSetting` or
//! `setVolume` or `requestSettings` and renders the `settings` reply.

use banana_core::discord::{
    CardTime, DiscordCard, LineOrder, MemberName, OpenSongIn, SmallImage, WhenPaused,
};
use banana_core::sound::{
    AppleEqualizer, AppleQuality, BANDS, BitDepthChoice, EqPreset, Loudness, Normalization,
    OutputQuality, ResamplerQuality, SampleRateChoice, SpotifyQuality, Steps, StreamQuality,
};
use banana_core::track::PlainText;
use serde::{Deserialize, Serialize};

/// The settings the page may change. Everything else is read-only here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SettingKey {
    KeepInTray,
    MediaKeys,
    /// Bring back the last local song, its position and Up next, paused, when Banana opens again.
    Resume,
    /// Whether Windows opens Banana when the user signs in. The host reads and writes the system's own setting.
    OpenAtStartup,
    /// Use the cover inside a music file before the picture in its folder.
    PreferEmbedded,
    /// Scan the library again when files change in a saved music folder.
    WatchFolders,
    /// Show the current song in Discord via the local RPC named pipe.
    Discord,
    /// Look up lyrics on LRCLIB for a song that has none of its own, and at Apple Music for its songs LRCLIB does not have.
    OnlineLyrics,
    /// Ask GitHub at launch whether a newer Banana is released.
    AutoUpdate,
    /// Show the Spotify account's library. Requests for it are held back while this is off.
    SpotifyLibrary,
    /// Show SoundCloud on Home. Requests for its Home shelves are held back while this is off.
    SoundcloudHome,
    /// The button that offers SoundCloud on Home was put away. The menu on the SoundCloud row still turns it on.
    SoundcloudHomeHidden,
    /// Ask Apple Music for the video, logo and banner of the Spotify and SoundCloud artists the listener opens.
    AppleArtistLook,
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

/// A change to the sound choices. Only the fields that are present change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SoundChange {
    pub eq_on: Option<bool>,
    pub preset: Option<EqPreset>,
    /// The Custom curve, in half decibels, one value per band.
    pub custom: Option<Steps>,
    /// The listener's answer about Apple Music songs: the equalizer changes them too, or not.
    pub apple_eq: Option<bool>,
    pub normalization: Option<Normalization>,
    /// Fade the end of a local song into the next one.
    pub crossfade: Option<bool>,
    /// The length of that fade in seconds, from 1 to 12.
    pub crossfade_secs: Option<u8>,
}

/// The streaming source that keeps the sound choices from applying.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SoundLock {
    /// Apple Music plays through its own player.
    Apple,
    /// SoundCloud plays in its own embedded player.
    SoundCloud,
    /// An add-on plays the song itself.
    Addon,
}

/// What the page needs to draw the equalizer and normalization controls.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SoundSnapshot {
    /// True when Banana's own engine plays the audio. In the demo nothing is played.
    pub available: bool,
    /// True when songs can fade into each other, so crossfade can be chosen. SoundCloud's own player does that without
    /// Banana's engine.
    pub fades: bool,
    /// Set while a streaming source is playing, because its audio does not pass through Banana.
    pub lock: Option<SoundLock>,
    pub eq_on: bool,
    pub preset: EqPreset,
    /// The curve of the selected preset in half decibels, whether or not the equalizer is on.
    pub steps: Steps,
    /// The saved Custom curve.
    pub custom: Steps,
    /// Whether the equalizer changes Apple Music songs. While this is `ask`, the page asks before the first one it would.
    pub apple_eq: AppleEqualizer,
    pub normalization: Normalization,
    pub crossfade: bool,
    /// The saved fade length in seconds, whether or not crossfade is on.
    pub crossfade_secs: u8,
    /// Where the loudness of the song playing now comes from.
    pub loudness: Loudness,
    /// Band centres in hertz.
    pub bands: [u32; BANDS],
}

/// The host's complete answer about settings. Sent for `requestSettings`,
/// after settings or volume commands, and when a scan finishes.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsSnapshot {
    pub mode: LibMode,
    pub keep_in_tray: bool,
    pub media_keys: bool,
    /// Bring back the last local song, its position and Up next, paused, when Banana opens again.
    pub resume: bool,
    /// Whether Windows will open Banana at sign in, read from the system when the snapshot was made. False, and listed in
    /// `locked`, where this PC cannot say.
    pub open_at_startup: bool,
    /// Local artwork: the cover inside a file before the picture in its folder (true), or the other way round.
    pub prefer_embedded: bool,
    /// Scan the library again when files change in a saved music folder.
    pub watch_folders: bool,
    /// Show the current song in Discord via the local RPC named pipe.
    pub discord: bool,
    /// What the Discord card shows, whether or not it is on.
    pub discord_card: DiscordCard,
    /// Look up lyrics on LRCLIB for a song that has none of its own, and at Apple Music for its songs LRCLIB does not have.
    pub online_lyrics: bool,
    /// Ask GitHub at launch whether a newer Banana is released. False, and listed in `locked`, where the host cannot ask.
    pub auto_update: bool,
    /// Whether the page may ask for the Spotify account's library.
    pub spotify_library: bool,
    /// Whether Home shows SoundCloud.
    pub soundcloud_home: bool,
    /// Whether the button that offers it was put away.
    pub soundcloud_home_hidden: bool,
    /// Whether Banana asks Apple Music for the look of Spotify and SoundCloud artist pages: `null` while the listener was
    /// not asked yet, then `true` or `false`. Left out when this build has no such feature, and then the page asks nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub apple_artist_look: Option<Option<bool>>,
    pub volume: u8,
    pub muted: bool,
    pub locked: Vec<LockedSetting>,
    /// Folder roots as display text only. Empty until local folders exist.
    pub folders: Vec<PlainText>,
    /// The entries of `folders` that cannot be reached just now, such as one on an unplugged drive. Their songs stay.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<PlainText>,
    pub scan: ScanStatus,
    /// Changes when the local library does. A page asks for the library again after a scan only when it did.
    pub library_rev: u32,
    pub sound: SoundSnapshot,
    /// How good streamed songs are. An older host leaves it out, and then the page offers no choice.
    pub stream_quality: StreamQuality,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_output: Option<AudioOutputSnapshot>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioOutputSnapshot {
    pub selected: Option<String>,
    pub devices: Vec<banana_playback::OutputDevice>,
    pub path: Option<banana_playback::OutputPath>,
    pub switch_failed: bool,
    /// The saved output choices for local files. A page that gets this may offer them; an older host leaves it out.
    pub quality: OutputQuality,
    /// The web players that play on the Windows default although another device is chosen. An older host leaves it out.
    pub web_fallback: Vec<WebPlayer>,
}

/// A player that is a web page, which gets its output device by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum WebPlayer {
    #[serde(rename = "appleMusic")]
    AppleMusic,
    #[serde(rename = "soundcloud")]
    SoundCloud,
}

/// The `setSetting` keys that change the output choices for local files.
pub const OUTPUT_QUALITY_KEYS: [&str; 4] = ["exclusive", "sampleRate", "bitDepth", "resampler"];

/// A change to one output choice for local files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputQualityChange {
    Exclusive(bool),
    SampleRate(SampleRateChoice),
    BitDepth(BitDepthChoice),
    Resampler(ResamplerQuality),
}

impl OutputQualityChange {
    /// `quality` with this one change made.
    pub fn applied_to(self, mut quality: OutputQuality) -> OutputQuality {
        match self {
            Self::Exclusive(on) => quality.exclusive = on,
            Self::SampleRate(rate) => quality.sample_rate = rate,
            Self::BitDepth(depth) => quality.bit_depth = depth,
            Self::Resampler(resampler) => quality.resampler = resampler,
        }
        quality
    }
}

/// The `setSetting` key that changes how good streamed songs are. Its value names only the choices that change.
pub const STREAM_QUALITY_KEY: &str = "streamQuality";

/// A change to the quality of streamed songs. Only the fields that are present change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct StreamQualityChange {
    pub highest: Option<bool>,
    pub spotify: Option<SpotifyQuality>,
    pub apple: Option<AppleQuality>,
}

impl StreamQualityChange {
    /// `quality` with this change made.
    pub fn applied_to(self, quality: StreamQuality) -> StreamQuality {
        StreamQuality {
            highest: self.highest.unwrap_or(quality.highest),
            spotify: self.spotify.unwrap_or(quality.spotify),
            apple: self.apple.unwrap_or(quality.apple),
        }
    }
}

/// The `setSetting` key that changes the Discord card. Its value names only the choices that change.
pub const DISCORD_CARD_KEY: &str = "discordCard";

/// A change to the Discord card. Only the fields that are present change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct DiscordCardChange {
    pub small_image: Option<SmallImage>,
    pub time: Option<CardTime>,
    pub order: Option<LineOrder>,
    pub member_name: Option<MemberName>,
    pub when_paused: Option<WhenPaused>,
    pub cover: Option<bool>,
    pub banana_button: Option<bool>,
    pub song_button: Option<bool>,
    pub open_song_in: Option<OpenSongIn>,
    pub live_lyrics: Option<bool>,
}

impl DiscordCardChange {
    /// `card` with this change made.
    pub fn applied_to(self, card: DiscordCard) -> DiscordCard {
        DiscordCard {
            small_image: self.small_image.unwrap_or(card.small_image),
            time: self.time.unwrap_or(card.time),
            order: self.order.unwrap_or(card.order),
            member_name: self.member_name.unwrap_or(card.member_name),
            when_paused: self.when_paused.unwrap_or(card.when_paused),
            cover: self.cover.unwrap_or(card.cover),
            banana_button: self.banana_button.unwrap_or(card.banana_button),
            song_button: self.song_button.unwrap_or(card.song_button),
            open_song_in: self.open_song_in.unwrap_or(card.open_song_in),
            live_lyrics: self.live_lyrics.unwrap_or(card.live_lyrics),
        }
    }
}

/// The settings locked off while nothing controls them: every one of them without a shell, as in tests and the demo.
pub const LOCKED_SETTINGS: [LockedSetting; 3] = [
    LockedSetting::OpenAtStartup,
    LockedSetting::Discord,
    LockedSetting::AutoUpdate,
];
