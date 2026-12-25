//! The look of a Spotify or SoundCloud artist page: what the page tells the host about the artist it opened, so that the
//! host can ask Apple Music for that artist's video, logo and banner (docs/ipc.md, Artist look).

use serde::Deserialize;

/// The most songs of the page that come along to tell the right artist from another of the same name.
pub const MAX_LOOK_SONGS: usize = 20;
/// The longest artist name or song title, in characters.
pub const MAX_LOOK_TEXT: usize = 200;
/// The longest SoundCloud user name in an artist's address.
const MAX_SOUNDCLOUD_USER: usize = 100;
/// A song longer than a day is not a song.
const MAX_SONG_MS: u32 = 24 * 60 * 60 * 1000;

/// The service whose artist page it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
pub enum LookSource {
    #[serde(rename = "spotify")]
    Spotify,
    #[serde(rename = "soundcloud")]
    SoundCloud,
}

/// One song of the artist as the service lists it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct LookSong {
    pub title: String,
    #[serde(default)]
    pub duration_ms: Option<u32>,
}

/// An `artistLook` from the page.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArtistLookAsk {
    pub source: LookSource,
    /// The page's own reference of the artist: `spotify:artist:<id>` or `https://soundcloud.com/<user>`. Answers are kept
    /// by this, never by the name, so two artists of one name never share one.
    pub artist: String,
    pub name: String,
    #[serde(default)]
    pub songs: Vec<LookSong>,
    /// SoundCloud's own mark for a checked account.
    #[serde(default)]
    pub verified: bool,
}

/// Names and titles are shown and compared, so they are plain text of a sane length.
fn is_look_text(text: &str) -> bool {
    !text.trim().is_empty()
        && text.chars().count() <= MAX_LOOK_TEXT
        && !text.chars().any(char::is_control)
}

/// `spotify:artist:` and Spotify's 22-character id.
fn is_spotify_artist(artist: &str) -> bool {
    artist
        .strip_prefix("spotify:artist:")
        .is_some_and(|id| id.len() == 22 && id.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// `https://soundcloud.com/` and one user name, nothing after it.
fn is_soundcloud_artist(artist: &str) -> bool {
    artist
        .strip_prefix("https://soundcloud.com/")
        .is_some_and(|user| {
            (1..=MAX_SOUNDCLOUD_USER).contains(&user.len())
                && user
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        })
}

impl ArtistLookAsk {
    /// Whether every field is within its bounds.
    pub fn is_valid(&self) -> bool {
        let artist = match self.source {
            LookSource::Spotify => is_spotify_artist(&self.artist),
            LookSource::SoundCloud => is_soundcloud_artist(&self.artist),
        };
        artist
            && is_look_text(&self.name)
            && self.songs.len() <= MAX_LOOK_SONGS
            && self.songs.iter().all(|song| {
                is_look_text(&song.title)
                    && song
                        .duration_ms
                        .is_none_or(|ms| (1..=MAX_SONG_MS).contains(&ms))
            })
    }
}

/// Names and titles stay out of logs.
impl std::fmt::Debug for ArtistLookAsk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ArtistLookAsk")
            .field("source", &self.source)
            .field("songs", &self.songs.len())
            .field("verified", &self.verified)
            .finish_non_exhaustive()
    }
}
