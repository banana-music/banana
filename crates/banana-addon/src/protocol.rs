//! The stdio protocol between Banana and an add-on process.
//!
//! Each frame is a 4-byte little-endian length, then that many bytes of UTF-8 JSON: one object with a `type`. Unknown
//! types and unknown fields are refused both ways, so any change goes through [`PROTOCOL`] or [`FEATURES`]. Each request
//! carries an `id` Banana chose and gets exactly one answer with that `id`.
//!
//! Signing in is a browser step the sandbox cannot take, so the add-on answers `signIn` at once with a link and
//! usually a code, and Banana asks for `status` until the account answer says it is signed in or drops the link.

use crate::browse::{
    AddonArtist, AddonCollection, AddonCollectionSummary, MAX_COLLECTIONS, MAX_CREDITS, is_cursor,
};
use crate::manifest::Capability;
use crate::track::{AddonTrack, MAX_DURATION_MS};
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};

pub const PROTOCOL: u32 = 1;
/// The environment variable that tells an add-on which optional fields this Banana reads.
pub const FEATURES_ENV: &str = "BANANA_ADDON_FEATURES";
/// The words in [`FEATURES_ENV`], with a space between them. An add-on sends such a field only when its word is there,
/// because a Banana that does not know the field stops the add-on. It is not part of `hello`: released add-ons refuse a
/// `hello` with a field they do not know, and ignore a variable.
///
/// - `artists`: `artists` on a track, a collection summary and a collection.
/// - `releaseDate`: `releaseDate` on a collection summary and a collection.
/// - `trackDates`: `releaseDate` and `uploadDate` on a track.
pub const FEATURES: &str = "artists releaseDate trackDates";
/// The largest frame an add-on may send.
pub const MAX_FROM_ADDON: usize = 1024 * 1024;
/// The largest frame Banana sends.
pub const MAX_TO_ADDON: usize = 64 * 1024;
/// The most tracks one answer may hold.
pub const MAX_TRACKS: usize = 50;
/// The most artists one `catalog` answer may hold.
pub const MAX_SEARCH_ARTISTS: usize = 10;
/// The most albums and playlists together one `catalog` answer may hold.
pub const MAX_SEARCH_COLLECTIONS: usize = 10;
/// A search query, trimmed, in bytes.
pub const MAX_QUERY_BYTES: usize = 120;
/// Requests out at once for one add-on.
pub const MAX_IN_FLIGHT: usize = 4;
/// A sign-in link, in bytes.
pub const MAX_AUTH_URL_BYTES: usize = 500;
/// A sign-in code, in characters.
pub const MAX_USER_CODE_CHARS: usize = 32;

/// Whether `url` may be shown as a sign-in link and opened in the user's browser: `https`, a host with no user name in
/// front, and only characters that need no quoting anywhere on the way to the browser.
pub fn is_sign_in_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    url.len() <= MAX_AUTH_URL_BYTES
        && url
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~:/?#=&%+".contains(&b))
        && host.contains('.')
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
}

fn is_user_code(code: &str) -> bool {
    (1..=MAX_USER_CODE_CHARS).contains(&code.len())
        && code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b' '))
}

/// Banana to the add-on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum HostMessage {
    Hello {
        protocol: u32,
        banana: String,
    },
    Search {
        id: u32,
        query: String,
    },
    /// Asks an add-on with `catalogSearch` for the artists, albums and playlists of `query`. It goes out next to the
    /// `Search` for the tracks and neither waits for the other.
    CatalogSearch {
        id: u32,
        query: String,
    },
    Resolve {
        id: u32,
        url: String,
    },
    Artist {
        id: u32,
        #[serde(rename = "ref")]
        target: String,
    },
    Collection {
        id: u32,
        #[serde(rename = "ref")]
        target: String,
    },
    /// One page of all an artist's tracks, newest first. Only for an add-on whose `hello` listed `browseTracks`.
    /// `cursor` is absent for the first page, and otherwise the `next` of the page before.
    ArtistTracks {
        id: u32,
        #[serde(rename = "ref")]
        target: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        cursor: Option<String>,
    },
    Account {
        id: u32,
        action: AccountAction,
    },
    /// Start a track. `id` names this play: every later playback message and event carries it.
    Play {
        id: u32,
        track: String,
        position_ms: u32,
    },
    Pause {
        id: u32,
    },
    Resume {
        id: u32,
    },
    Stop {
        id: u32,
    },
    Seek {
        id: u32,
        position_ms: u32,
    },
    Volume {
        id: u32,
        percent: u8,
    },
    Shutdown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AccountAction {
    Status,
    SignIn,
    SignOut,
}

/// The add-on to Banana.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum AddonMessage {
    Hello {
        protocol: u32,
        capabilities: Vec<Capability>,
        #[serde(default)]
        name: Option<String>,
    },
    Results {
        id: u32,
        tracks: Vec<AddonTrack>,
    },
    /// The answer to `CatalogSearch`. Both lists are always there, and may be empty.
    Catalog {
        id: u32,
        artists: Vec<AddonArtist>,
        /// Albums and playlists.
        collections: Vec<AddonCollectionSummary>,
    },
    Artist {
        id: u32,
        artist: AddonArtist,
        tracks: Vec<AddonTrack>,
        collections: Vec<AddonCollectionSummary>,
    },
    Collection {
        id: u32,
        collection: AddonCollection,
        tracks: Vec<AddonTrack>,
    },
    /// A page of an artist's tracks. `next` is where the page after it starts, and absent after the last page.
    ArtistTracks {
        id: u32,
        tracks: Vec<AddonTrack>,
        #[serde(default)]
        next: Option<String>,
        /// True when the list goes on past what the add-on could reach, so a missing `next` is not the end.
        #[serde(default)]
        incomplete: bool,
    },
    Account {
        id: u32,
        signed_in: bool,
        #[serde(default)]
        display: Option<String>,
        #[serde(default)]
        needs: Option<AccountNeed>,
        /// Where the user finishes signing in. Present only while a sign-in waits for them.
        #[serde(default)]
        auth_url: Option<String>,
        /// The code to enter there.
        #[serde(default)]
        user_code: Option<String>,
    },
    /// What the play `id` is doing. Not an answer: an add-on sends it whenever this changes, and the position while
    /// the track plays.
    Playback {
        id: u32,
        state: PlaybackState,
        position_ms: u32,
        #[serde(default)]
        duration_ms: Option<u32>,
    },
    Error {
        id: u32,
        code: ErrorCode,
        #[serde(default)]
        retry_after_ms: Option<u64>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlaybackState {
    Playing,
    Paused,
    Ended,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AccountNeed {
    Premium,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ErrorCode {
    Offline,
    RateLimited,
    NotFound,
    Unsupported,
    Failed,
}

fn credits_fit(tracks: &[AddonTrack], collections: &[AddonCollectionSummary]) -> bool {
    tracks
        .iter()
        .all(|track| track.artists.len() <= MAX_CREDITS)
        && collections
            .iter()
            .all(|item| item.artists.len() <= MAX_CREDITS)
}

impl AddonMessage {
    /// One frame's body. Anything that is not exactly one known message within its bounds is an error, and the host
    /// stops an add-on that sends one.
    pub fn decode(body: &[u8]) -> Result<Self, FrameError> {
        let message: Self = serde_json::from_slice(body).map_err(|_| FrameError::Malformed)?;
        let bounded = match &message {
            Self::Hello { name, .. } => name.as_ref().is_none_or(|name| name.chars().count() <= 60),
            Self::Results { tracks, .. } => tracks.len() <= MAX_TRACKS && credits_fit(tracks, &[]),
            Self::Catalog {
                artists,
                collections,
                ..
            } => {
                artists.len() <= MAX_SEARCH_ARTISTS
                    && collections.len() <= MAX_SEARCH_COLLECTIONS
                    && credits_fit(&[], collections)
            }
            Self::Artist {
                tracks,
                collections,
                ..
            } => {
                tracks.len() <= MAX_TRACKS
                    && collections.len() <= MAX_COLLECTIONS
                    && credits_fit(tracks, collections)
            }
            Self::Collection {
                collection, tracks, ..
            } => {
                tracks.len() <= MAX_TRACKS
                    && collection.artists.len() <= MAX_CREDITS
                    && credits_fit(tracks, &[])
            }
            Self::ArtistTracks { tracks, next, .. } => {
                tracks.len() <= MAX_TRACKS
                    && credits_fit(tracks, &[])
                    && next.as_deref().is_none_or(is_cursor)
            }
            Self::Account {
                signed_in,
                display,
                auth_url,
                user_code,
                ..
            } => {
                display
                    .as_ref()
                    .is_none_or(|display| display.chars().count() <= 60)
                    && auth_url.as_deref().is_none_or(is_sign_in_url)
                    && user_code.as_deref().is_none_or(is_user_code)
                    && (user_code.is_none() || auth_url.is_some())
                    && !(*signed_in && auth_url.is_some())
            }
            Self::Playback {
                position_ms,
                duration_ms,
                ..
            } => {
                *position_ms <= MAX_DURATION_MS
                    && duration_ms.is_none_or(|duration| duration <= MAX_DURATION_MS)
            }
            Self::Error { .. } => true,
        };
        if bounded {
            Ok(message)
        } else {
            Err(FrameError::Malformed)
        }
    }

    /// The request this message answers, if any.
    pub fn answers(&self) -> Option<u32> {
        match self {
            Self::Hello { .. } | Self::Playback { .. } => None,
            Self::Results { id, .. }
            | Self::Catalog { id, .. }
            | Self::Artist { id, .. }
            | Self::Collection { id, .. }
            | Self::ArtistTracks { id, .. }
            | Self::Account { id, .. }
            | Self::Error { id, .. } => Some(*id),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum FrameError {
    /// The stream ended inside a frame, or could not be read.
    Broken,
    /// A frame longer than allowed.
    TooLarge,
    /// Not one valid message.
    Malformed,
}

/// A frame ready to write: length, then body. Refuses a message over [`MAX_TO_ADDON`].
pub fn encode_frame(message: &HostMessage) -> Result<Vec<u8>, FrameError> {
    let body = serde_json::to_vec(message).map_err(|_| FrameError::Malformed)?;
    if body.len() > MAX_TO_ADDON {
        return Err(FrameError::TooLarge);
    }
    let length = u32::try_from(body.len()).map_err(|_| FrameError::TooLarge)?;
    let mut frame = Vec::with_capacity(4 + body.len());
    frame.extend_from_slice(&length.to_le_bytes());
    frame.extend_from_slice(&body);
    Ok(frame)
}

/// Writes one message and flushes.
pub fn write_message(writer: &mut impl Write, message: &HostMessage) -> io::Result<()> {
    let frame = encode_frame(message).map_err(|_| io::Error::other("frame too large"))?;
    writer.write_all(&frame)?;
    writer.flush()
}

/// Reads frames from an add-on's standard output.
#[derive(Debug)]
pub struct FrameReader<R> {
    inner: R,
}

impl<R: Read> FrameReader<R> {
    pub fn new(inner: R) -> Self {
        Self { inner }
    }

    /// The next frame's body. `Ok(None)` when the stream ended between frames.
    pub fn next_frame(&mut self) -> Result<Option<Vec<u8>>, FrameError> {
        let mut length = [0u8; 4];
        let mut filled = 0;
        while filled < length.len() {
            match self.inner.read(&mut length[filled..]) {
                Ok(0) if filled == 0 => return Ok(None),
                Ok(0) => return Err(FrameError::Broken),
                Ok(read) => filled += read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => return Err(FrameError::Broken),
            }
        }
        let length = u32::from_le_bytes(length) as usize;
        if length > MAX_FROM_ADDON {
            return Err(FrameError::TooLarge);
        }
        let mut body = vec![0u8; length];
        self.inner
            .read_exact(&mut body)
            .map_err(|_| FrameError::Broken)?;
        Ok(Some(body))
    }
}
