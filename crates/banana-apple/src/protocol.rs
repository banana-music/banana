//! Typed host side of the helper protocol. Mirrors `apps/apple-player/PROTOCOL.md` and `lib/protocol.js`.
//!
//! Wire format, one JSON object per line:
//!
//! * host to helper: `{"v":1,"id":<u32>,"op":"<command>","payload":{...}}`
//! * helper to host: `{"v":1,"op":"<event>","payload":{...},"replyTo":<u32>?}`
//!
//! Every inbound structure rejects unknown fields and out-of-range values. The helper's text is untrusted: titles, artists
//! and messages are sanitised, never trusted to be clean, and the UI must still escape them.

use banana_api::apple_json::{
    CHARTS_MAX_LIMIT, GENRES_LIMIT, HEAVY_ROTATION_LIMIT, LIBRARY_ALBUMS_LIMIT,
    LIBRARY_ARTISTS_LIMIT, LIBRARY_PLAYLISTS_LIMIT, LIBRARY_SONGS_LIMIT, MAX_BROWSE_OFFSET,
    RECENT_PLAYED_LIMIT, RECENT_TRACKS_MAX_LIMIT, RECENTLY_ADDED_LIMIT,
    RECOMMENDATION_CONTENTS_LIMIT, RECOMMENDATIONS_LIMIT, TRACKS_MAX_LIMIT, clean_text,
    is_apple_resource_id, is_catalog_song_id, is_language_tag, is_station_id, is_storefront_code,
};
use banana_core::{secret::Secret, track::PlainText};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::time::Duration;
use zeroize::Zeroizing;

pub const WIRE_VERSION: u8 = 1;
pub const MAX_COMMAND_BYTES: usize = 16 * 1024;
pub const MAX_EVENT_BYTES: usize = 256 * 1024;
pub const MAX_IDS: usize = 300;
pub const MAX_QUEUE_ITEMS: usize = 300;
const MAX_TOKEN_BYTES: usize = 4096;
const MAX_SECONDS: f64 = 86_400.0;
const MAX_DEVICE_NAME_BYTES: usize = 480;
const MAX_DEVICES: u32 = 32;
const MAX_TOKEN_LIFETIME_S: u32 = 366 * 86_400;

/// Failures while building or reading a protocol line. Display strings never carry payload values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ProtocolError {
    #[error("command is not valid for the helper protocol")]
    InvalidCommand,
    #[error("command line is larger than the helper accepts")]
    CommandTooLarge,
    #[error("event line is larger than allowed")]
    EventTooLarge,
    #[error("line is not valid JSON")]
    Json,
    #[error("unsupported protocol version")]
    Version,
    #[error("unknown event")]
    UnknownOp,
    #[error("event has an unexpected field or value")]
    Schema,
}

// ---------- commands ----------

/// A value in `apiRequest` params: text, a finite number or a flag. Nothing nested.
#[derive(Clone, Debug, PartialEq)]
pub enum ParamValue {
    Text(String),
    Number(f64),
    Flag(bool),
}

/// Paging fields every typed browse read carries: a bounded page size, a non-negative offset and an optional language tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageRequest {
    pub limit: u8,
    pub offset: u32,
    pub language: Option<String>,
}

/// The closed list of Home and Library GET shapes. Paths and query parameters are built by the helper from these fields;
/// no path, URL, query string or credential is ever part of the request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BrowseRequest {
    Recommendations(PageRequest),
    RecommendationContents {
        id: String,
        page: PageRequest,
    },
    RecentPlayed(PageRequest),
    RecentTracks(PageRequest),
    HeavyRotation(PageRequest),
    RecentlyAdded(PageRequest),
    LibrarySongs(PageRequest),
    LibraryAlbums(PageRequest),
    LibraryArtists(PageRequest),
    LibraryPlaylists(PageRequest),
    /// The songs of the account's Favorite Songs playlist. The helper finds the playlist.
    FavoriteTracks(PageRequest),
    LibraryPlaylistTracks {
        id: String,
        page: PageRequest,
    },
    LibraryAlbumTracks {
        id: String,
        page: PageRequest,
    },
    LibraryArtistAlbums {
        id: String,
        page: PageRequest,
    },
    CatalogArtistAlbums {
        storefront: String,
        id: String,
        page: PageRequest,
    },
    CatalogAlbumTracks {
        storefront: String,
        id: String,
        page: PageRequest,
    },
    CatalogPlaylistTracks {
        storefront: String,
        id: String,
        page: PageRequest,
    },
    Genres {
        storefront: String,
        page: PageRequest,
    },
    Charts {
        storefront: String,
        genre: Option<String>,
        page: PageRequest,
    },
}

impl PageRequest {
    fn valid(&self, max_limit: u8) -> bool {
        (1..=max_limit).contains(&self.limit)
            && self.offset <= MAX_BROWSE_OFFSET
            && self.language.as_deref().is_none_or(is_language_tag)
    }
}

impl BrowseRequest {
    /// `(shape, id, storefront, genre, page)` in wire order.
    fn parts(
        &self,
    ) -> (
        &'static str,
        Option<&str>,
        Option<&str>,
        Option<&str>,
        &PageRequest,
    ) {
        match self {
            Self::Recommendations(page) => ("recommendations", None, None, None, page),
            Self::RecommendationContents { id, page } => {
                ("recommendationContents", Some(id), None, None, page)
            }
            Self::RecentPlayed(page) => ("recentPlayed", None, None, None, page),
            Self::RecentTracks(page) => ("recentTracks", None, None, None, page),
            Self::HeavyRotation(page) => ("heavyRotation", None, None, None, page),
            Self::RecentlyAdded(page) => ("recentlyAdded", None, None, None, page),
            Self::LibrarySongs(page) => ("librarySongs", None, None, None, page),
            Self::LibraryAlbums(page) => ("libraryAlbums", None, None, None, page),
            Self::LibraryArtists(page) => ("libraryArtists", None, None, None, page),
            Self::LibraryPlaylists(page) => ("libraryPlaylists", None, None, None, page),
            Self::FavoriteTracks(page) => ("favoriteTracks", None, None, None, page),
            Self::LibraryPlaylistTracks { id, page } => {
                ("libraryPlaylistTracks", Some(id), None, None, page)
            }
            Self::LibraryAlbumTracks { id, page } => {
                ("libraryAlbumTracks", Some(id), None, None, page)
            }
            Self::LibraryArtistAlbums { id, page } => {
                ("libraryArtistAlbums", Some(id), None, None, page)
            }
            Self::CatalogArtistAlbums {
                storefront,
                id,
                page,
            } => (
                "catalogArtistAlbums",
                Some(id),
                Some(storefront),
                None,
                page,
            ),
            Self::CatalogAlbumTracks {
                storefront,
                id,
                page,
            } => ("catalogAlbumTracks", Some(id), Some(storefront), None, page),
            Self::CatalogPlaylistTracks {
                storefront,
                id,
                page,
            } => (
                "catalogPlaylistTracks",
                Some(id),
                Some(storefront),
                None,
                page,
            ),
            Self::Genres { storefront, page } => ("genres", None, Some(storefront), None, page),
            Self::Charts {
                storefront,
                genre,
                page,
            } => ("charts", None, Some(storefront), genre.as_deref(), page),
        }
    }

    fn max_limit(shape: &str) -> u8 {
        match shape {
            "recommendations" => RECOMMENDATIONS_LIMIT,
            "recommendationContents" => RECOMMENDATION_CONTENTS_LIMIT,
            "recentPlayed" => RECENT_PLAYED_LIMIT,
            "recentTracks" => RECENT_TRACKS_MAX_LIMIT,
            "heavyRotation" => HEAVY_ROTATION_LIMIT,
            "recentlyAdded" => RECENTLY_ADDED_LIMIT,
            "librarySongs" => LIBRARY_SONGS_LIMIT,
            "libraryAlbums" => LIBRARY_ALBUMS_LIMIT,
            "libraryArtists" => LIBRARY_ARTISTS_LIMIT,
            "libraryPlaylists" => LIBRARY_PLAYLISTS_LIMIT,
            "favoriteTracks"
            | "libraryPlaylistTracks"
            | "libraryAlbumTracks"
            | "libraryArtistAlbums"
            | "catalogArtistAlbums"
            | "catalogAlbumTracks"
            | "catalogPlaylistTracks" => TRACKS_MAX_LIMIT,
            "genres" => GENRES_LIMIT,
            "charts" => CHARTS_MAX_LIMIT,
            _ => 0,
        }
    }

    /// Checks every field against the closed shape list's endpoint rules. The helper repeats these checks on the wire.
    pub fn validate(&self) -> bool {
        let (shape, id, storefront, genre, page) = self.parts();
        let id_ok = match shape {
            "recommendationContents"
            | "libraryPlaylistTracks"
            | "libraryAlbumTracks"
            | "libraryArtistAlbums"
            | "catalogArtistAlbums"
            | "catalogAlbumTracks"
            | "catalogPlaylistTracks" => id.is_some_and(is_apple_resource_id),
            _ => id.is_none(),
        };
        let storefront_ok = match shape {
            "catalogArtistAlbums"
            | "catalogAlbumTracks"
            | "catalogPlaylistTracks"
            | "genres"
            | "charts" => storefront.is_some_and(is_storefront_code),
            _ => storefront.is_none(),
        };
        let genre_ok = if shape == "charts" {
            genre.is_none_or(is_apple_resource_id)
        } else {
            genre.is_none()
        };
        id_ok && storefront_ok && genre_ok && page.valid(Self::max_limit(shape))
    }

    /// Writes the payload fields in a fixed order, without the surrounding braces. The request must be valid.
    fn encode_fields(&self, out: &mut Vec<u8>) -> Result<(), ProtocolError> {
        let (shape, id, storefront, genre, page) = self.parts();
        out.extend_from_slice(b"\"shape\":");
        serde_json::to_writer(&mut *out, shape).map_err(|_| ProtocolError::Json)?;
        if let Some(id) = id {
            out.extend_from_slice(b",\"id\":");
            serde_json::to_writer(&mut *out, id).map_err(|_| ProtocolError::Json)?;
        }
        if let Some(storefront) = storefront {
            out.extend_from_slice(b",\"storefront\":");
            serde_json::to_writer(&mut *out, storefront).map_err(|_| ProtocolError::Json)?;
        }
        if let Some(genre) = genre {
            out.extend_from_slice(b",\"genre\":");
            serde_json::to_writer(&mut *out, genre).map_err(|_| ProtocolError::Json)?;
        }
        out.extend_from_slice(
            format!(",\"limit\":{},\"offset\":{}", page.limit, page.offset).as_bytes(),
        );
        if let Some(language) = &page.language {
            out.extend_from_slice(b",\"language\":");
            serde_json::to_writer(&mut *out, language).map_err(|_| ProtocolError::Json)?;
        }
        Ok(())
    }
}

/// What [`Command::FavoriteAdd`] and [`Command::FavoriteRemove`] can name. A closed list, as in the helper.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FavoriteKind {
    Song,
    Album,
    Playlist,
    Artist,
}

impl FavoriteKind {
    fn wire(self) -> &'static str {
        match self {
            Self::Song => "songs",
            Self::Album => "albums",
            Self::Playlist => "playlists",
            Self::Artist => "artists",
        }
    }
}

/// What [`Command::LibraryAdd`] can save. A closed list, as in the helper.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibraryKind {
    Songs,
    Albums,
}

impl LibraryKind {
    fn wire(self) -> &'static str {
        match self {
            Self::Songs => "songs",
            Self::Albums => "albums",
        }
    }
}

/// The most songs or albums one write names.
pub const MAX_WRITE_ITEMS: usize = 100;
/// The longest name of a new playlist, in characters.
pub const MAX_PLAYLIST_NAME: usize = 100;
/// The longest description that goes back to Apple with a new name, in characters.
pub const MAX_PLAYLIST_DESCRIPTION: usize = 4000;
/// The longest playlist whose order can change, in entries. The whole list goes in one command.
pub const MAX_PLAYLIST_ORDER: usize = 500;

fn write_ids(ids: &[String], min: usize) -> bool {
    (min..=MAX_WRITE_ITEMS).contains(&ids.len()) && ids.iter().all(|id| is_catalog_song_id(id))
}

/// A playlist name the helper takes: 1 to [`MAX_PLAYLIST_NAME`] characters, no control characters, no outer spaces.
/// U+FEFF counts as a space, because it does in the helper.
pub fn is_playlist_name(name: &str) -> bool {
    let space = |c: char| c.is_whitespace() || c == '\u{feff}';
    !name.is_empty()
        && !name.starts_with(space)
        && !name.ends_with(space)
        && name.chars().count() <= MAX_PLAYLIST_NAME
        && !name.chars().any(char::is_control)
}

/// A description the helper takes. Line breaks and tabs are part of the listener's text.
fn is_playlist_description(text: &str) -> bool {
    text.chars().count() <= MAX_PLAYLIST_DESCRIPTION
        && !text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
}

/// Host to helper commands, with the exact names of `PROTOCOL.md`.
#[derive(Clone, Debug)]
pub enum Command {
    /// Once per helper run. The developer token is a secret: redacted in `Debug`, and the encoded line is zeroised on drop. It
    /// is the fallback for the web player's token, which the helper finds itself, so it may be missing.
    Configure {
        developer_token: Option<Secret>,
        app_name: String,
        app_build: String,
    },
    Authorize,
    SignOut,
    /// Does not start playback.
    SetQueue {
        ids: Vec<String>,
        start_index: Option<u32>,
    },
    /// The song that follows the playing one by itself, for MusicKit to load early, or `None` to take it back.
    PrepareNext {
        id: Option<String>,
    },
    Play,
    Pause,
    Next,
    Previous,
    Seek {
        seconds: f64,
    },
    Volume {
        level: f64,
    },
    /// The output device to play on. Answered with `outputStatus` once the page knows, and again when it changes.
    Output(banana_playback::WebOutput),
    /// Gains in dB for the ten bands of the player page's equalizer. All zero is flat.
    Equalizer {
        bands: [f64; 10],
    },
    /// Ask Apple for its highest quality, or give the choice back to MusicKit. Counts from the next song it loads.
    Quality {
        highest: bool,
    },
    GetState,
    /// A read through MusicKit's own API client: `/v1/catalog/<cc>/...` or `/v1/me/...`.
    ApiRequest {
        path: String,
        params: BTreeMap<String, ParamValue>,
    },
    /// A typed Home or Library read; the helper constructs the only path and query it can have.
    BrowseRequest {
        request: BrowseRequest,
    },
    /// The lyrics of one catalog song. The helper builds the request and passes on only the lyrics text.
    SongLyrics {
        storefront: String,
        id: String,
    },
    /// The next songs of one station. Apple counts them as handed out, so this is sent once for each need and never repeated.
    StationTracks {
        id: String,
    },
    /// Add one item to the listener's Apple Music favorites. The helper builds the request; nothing here names one.
    FavoriteAdd {
        kind: FavoriteKind,
        id: String,
    },
    /// Take one item out of those favorites again. A command of its own, so adding can never turn into removing.
    FavoriteRemove {
        kind: FavoriteKind,
        id: String,
    },
    /// Add catalog songs to the end of one library playlist, in order.
    PlaylistAdd {
        id: String,
        songs: Vec<String>,
    },
    /// Make a library playlist, with catalog songs in it or empty.
    PlaylistCreate {
        name: String,
        songs: Vec<String>,
    },
    /// Take every copy of one library song out of a library playlist.
    PlaylistRemoveSong {
        id: String,
        song: String,
    },
    /// Give a library playlist a new name. The description and visibility it has go along, because Apple may drop what is
    /// left out; one that Apple did not name is `None`.
    PlaylistRename {
        id: String,
        name: String,
        description: Option<String>,
        is_public: Option<bool>,
    },
    /// Delete a library playlist for good.
    PlaylistDelete {
        id: String,
    },
    /// Replace what a library playlist holds with this whole list, which is the same entries in another order. `videos` are the
    /// places of the music videos in it, in rising order.
    PlaylistReorder {
        id: String,
        entries: Vec<String>,
        videos: Vec<usize>,
    },
    /// Save catalog songs or albums to the listener's library.
    LibraryAdd {
        kind: LibraryKind,
        ids: Vec<String>,
    },
    RetryCdm,
}

/// Where the queue owner says the music should be, so a restarted helper can restore it without relying on its own mirror of
/// the helper's events. One item: the track that was current.
#[derive(Clone, Debug, PartialEq)]
pub struct RestoreTarget {
    /// The song id, as for `setQueue`.
    pub id: String,
    /// The position in seconds, 0 to 86400.
    pub position_s: f64,
    /// Whether the user wants it playing, so a restart resumes it.
    pub playing: bool,
}

impl RestoreTarget {
    pub fn validate(&self) -> Result<(), ProtocolError> {
        if valid_id(&self.id)
            && self.position_s.is_finite()
            && (0.0..=MAX_SECONDS).contains(&self.position_s)
        {
            Ok(())
        } else {
            Err(ProtocolError::InvalidCommand)
        }
    }
}

impl Command {
    /// A transport command the user sends: it changes what is playing, so it overrides a restore that is still pending.
    pub fn is_user_transport(&self) -> bool {
        matches!(
            self,
            Self::SetQueue { .. }
                | Self::Play
                | Self::Pause
                | Self::Next
                | Self::Previous
                | Self::Seek { .. }
        )
    }

    /// A command the helper runs one at a time, in order (`PROTOCOL.md`, Ordering): the transport commands and `volume`.
    pub fn is_serial(&self) -> bool {
        self.is_user_transport() || matches!(self, Self::Volume { .. })
    }
}

/// One encoded command line, newline included. Zeroised on drop because `configure` carries the developer token.
pub struct EncodedCommand(Zeroizing<Vec<u8>>);

impl EncodedCommand {
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl std::fmt::Debug for EncodedCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EncodedCommand")
            .field("len", &self.0.len())
            .finish()
    }
}

fn all_chars(s: &str, min: usize, max: usize, ok: impl Fn(char) -> bool) -> bool {
    (min..=max).contains(&s.len()) && s.chars().all(ok)
}

fn valid_id(s: &str) -> bool {
    all_chars(s, 1, 64, |c| {
        c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')
    })
}

fn valid_token(s: &str) -> bool {
    if s.len() > MAX_TOKEN_BYTES {
        return false;
    }
    let parts: Vec<&str> = s.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|p| {
            p.len() >= 16
                && p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        })
}

fn valid_app_name(s: &str) -> bool {
    all_chars(s, 1, 64, |c| {
        c.is_ascii_alphanumeric() || matches!(c, ' ' | '.' | '_' | '-')
    })
}

fn valid_app_build(s: &str) -> bool {
    all_chars(s, 1, 32, |c| {
        c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-')
    })
}

/// `/v1/catalog/<two lowercase letters>/...` or `/v1/me/...`, plain segments only, at most 256 bytes. No query, no `..`.
fn valid_api_path(p: &str) -> bool {
    if p.len() > 256 || p.contains("..") {
        return false;
    }
    let Some(rest) = p.strip_prefix("/v1/") else {
        return false;
    };
    let tail = if let Some(r) = rest.strip_prefix("me") {
        r
    } else if let Some(r) = rest.strip_prefix("catalog/") {
        let mut chars = r.chars();
        let (a, b) = (chars.next(), chars.next());
        if !matches!((a, b), (Some('a'..='z'), Some('a'..='z'))) {
            return false;
        }
        &r[2..]
    } else {
        return false;
    };
    tail.split('/').skip(1).all(|seg| {
        !seg.is_empty()
            && seg
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
    }) && (tail.is_empty() || tail.starts_with('/'))
}

fn valid_param_key(k: &str) -> bool {
    all_chars(k, 1, 48, |c| {
        c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '[' | ']' | '-')
    })
}

fn valid_param_text(v: &str) -> bool {
    v.len() <= 256 && !v.chars().any(char::is_control)
}

impl Command {
    /// The wire name.
    pub fn op(&self) -> &'static str {
        match self {
            Self::Configure { .. } => "configure",
            Self::Authorize => "authorize",
            Self::SignOut => "signOut",
            Self::SetQueue { .. } => "setQueue",
            Self::PrepareNext { .. } => "prepareNext",
            Self::Play => "play",
            Self::Pause => "pause",
            Self::Next => "next",
            Self::Previous => "previous",
            Self::Seek { .. } => "seek",
            Self::Volume { .. } => "volume",
            Self::Output(_) => "output",
            Self::Equalizer { .. } => "equalizer",
            Self::Quality { .. } => "quality",
            Self::GetState => "getState",
            Self::ApiRequest { .. } => "apiRequest",
            Self::BrowseRequest { .. } => "browseRequest",
            Self::SongLyrics { .. } => "songLyrics",
            Self::StationTracks { .. } => "stationTracks",
            Self::FavoriteAdd { .. } => "favoriteAdd",
            Self::FavoriteRemove { .. } => "favoriteRemove",
            Self::PlaylistAdd { .. } => "playlistAdd",
            Self::PlaylistCreate { .. } => "playlistCreate",
            Self::PlaylistRemoveSong { .. } => "playlistRemoveSong",
            Self::PlaylistRename { .. } => "playlistRename",
            Self::PlaylistDelete { .. } => "playlistDelete",
            Self::PlaylistReorder { .. } => "playlistReorder",
            Self::LibraryAdd { .. } => "libraryAdd",
            Self::RetryCdm => "retryCdm",
        }
    }

    /// Commands the helper refuses with `cdm-unavailable` until Widevine is ready.
    pub fn needs_cdm(&self) -> bool {
        matches!(
            self,
            Self::Configure { .. } | Self::Authorize | Self::SetQueue { .. } | Self::Play
        )
    }

    fn validate(&self) -> Result<(), ProtocolError> {
        let ok = match self {
            Self::Configure {
                developer_token,
                app_name,
                app_build,
            } => {
                developer_token
                    .as_ref()
                    .is_none_or(|token| valid_token(token.expose_secret()))
                    && valid_app_name(app_name)
                    && valid_app_build(app_build)
            }
            Self::SetQueue { ids, start_index } => {
                (1..=MAX_IDS).contains(&ids.len())
                    && ids.iter().all(|id| valid_id(id))
                    && start_index.is_none_or(|i| usize::try_from(i).is_ok_and(|i| i < ids.len()))
            }
            Self::PrepareNext { id } => id.as_deref().is_none_or(valid_id),
            Self::Seek { seconds } => seconds.is_finite() && (0.0..=MAX_SECONDS).contains(seconds),
            Self::Volume { level } => level.is_finite() && (0.0..=1.0).contains(level),
            Self::Output(output) => output.device.as_ref().is_none_or(|device| {
                (1..=MAX_DEVICE_NAME_BYTES).contains(&device.name.len())
                    && !device.name.chars().any(char::is_control)
                    && device.nth < device.of
                    && device.of <= MAX_DEVICES
            }),
            Self::Equalizer { bands } => bands.iter().all(|db| (-12.0..=12.0).contains(db)),
            Self::ApiRequest { path, params } => {
                valid_api_path(path)
                    && params.len() <= 16
                    && params.iter().all(|(k, v)| {
                        valid_param_key(k)
                            && match v {
                                ParamValue::Text(t) => valid_param_text(t),
                                ParamValue::Number(n) => n.is_finite() && n.abs() <= 1e9,
                                ParamValue::Flag(_) => true,
                            }
                    })
            }
            Self::BrowseRequest { request } => request.validate(),
            Self::SongLyrics { storefront, id } => {
                is_storefront_code(storefront) && is_catalog_song_id(id)
            }
            Self::StationTracks { id } => is_station_id(id),
            Self::FavoriteAdd { id, .. } | Self::FavoriteRemove { id, .. } => {
                is_catalog_song_id(id)
            }
            Self::PlaylistAdd { id, songs } => is_apple_resource_id(id) && write_ids(songs, 1),
            Self::PlaylistCreate { name, songs } => is_playlist_name(name) && write_ids(songs, 0),
            Self::PlaylistRemoveSong { id, song } => {
                is_apple_resource_id(id) && is_apple_resource_id(song)
            }
            Self::PlaylistRename {
                id,
                name,
                description,
                ..
            } => {
                is_apple_resource_id(id)
                    && is_playlist_name(name)
                    && description.as_deref().is_none_or(is_playlist_description)
            }
            Self::PlaylistDelete { id } => is_apple_resource_id(id),
            Self::PlaylistReorder {
                id,
                entries,
                videos,
            } => {
                is_apple_resource_id(id)
                    && (2..=MAX_PLAYLIST_ORDER).contains(&entries.len())
                    && entries.iter().all(|entry| is_apple_resource_id(entry))
                    && videos.iter().all(|at| *at < entries.len())
                    && videos.is_sorted_by(|a, b| a < b)
            }
            Self::LibraryAdd { ids, .. } => write_ids(ids, 1),
            Self::Authorize
            | Self::Quality { .. }
            | Self::SignOut
            | Self::Play
            | Self::Pause
            | Self::Next
            | Self::Previous
            | Self::GetState
            | Self::RetryCdm => true,
        };
        if ok {
            Ok(())
        } else {
            Err(ProtocolError::InvalidCommand)
        }
    }

    /// Validates and encodes one line with the given id. The helper is stricter than this, so a command that passes here is
    /// accepted by it; a command that fails here is never sent.
    pub fn encode(&self, id: u32) -> Result<EncodedCommand, ProtocolError> {
        self.validate()?;
        // The buffer is sized for the largest legal line up front, so growing it never leaves a copy of the token in freed memory.
        let mut out = Zeroizing::new(Vec::with_capacity(MAX_COMMAND_BYTES + 1));
        out.extend_from_slice(
            format!(
                "{{\"v\":{WIRE_VERSION},\"id\":{id},\"op\":\"{}\",\"payload\":",
                self.op()
            )
            .as_bytes(),
        );
        match self {
            Self::Configure {
                developer_token,
                app_name,
                app_build,
            } => {
                out.push(b'{');
                if let Some(token) = developer_token {
                    out.extend_from_slice(b"\"developerToken\":");
                    serde_json::to_writer(&mut *out, token.expose_secret())
                        .map_err(|_| ProtocolError::Json)?;
                    out.push(b',');
                }
                out.extend_from_slice(b"\"appName\":");
                serde_json::to_writer(&mut *out, app_name).map_err(|_| ProtocolError::Json)?;
                out.extend_from_slice(b",\"appBuild\":");
                serde_json::to_writer(&mut *out, app_build).map_err(|_| ProtocolError::Json)?;
                out.push(b'}');
            }
            Self::SetQueue { ids, start_index } => {
                out.extend_from_slice(b"{\"ids\":");
                serde_json::to_writer(&mut *out, ids).map_err(|_| ProtocolError::Json)?;
                if let Some(i) = start_index {
                    out.extend_from_slice(format!(",\"startIndex\":{i}").as_bytes());
                }
                out.push(b'}');
            }
            Self::PrepareNext { id } => {
                out.extend_from_slice(b"{\"id\":");
                serde_json::to_writer(&mut *out, id).map_err(|_| ProtocolError::Json)?;
                out.push(b'}');
            }
            Self::Seek { seconds } => {
                out.extend_from_slice(b"{\"s\":");
                serde_json::to_writer(&mut *out, seconds).map_err(|_| ProtocolError::Json)?;
                out.push(b'}');
            }
            Self::Output(output) => {
                out.extend_from_slice(format!("{{\"seq\":{},\"device\":", output.seq).as_bytes());
                match &output.device {
                    Some(device) => {
                        out.extend_from_slice(b"{\"name\":");
                        serde_json::to_writer(&mut *out, &device.name)
                            .map_err(|_| ProtocolError::Json)?;
                        out.extend_from_slice(
                            format!(",\"nth\":{},\"of\":{}}}", device.nth, device.of).as_bytes(),
                        );
                    }
                    None => out.extend_from_slice(b"null"),
                }
                out.push(b'}');
            }
            Self::Volume { level } => {
                out.extend_from_slice(b"{\"level\":");
                serde_json::to_writer(&mut *out, level).map_err(|_| ProtocolError::Json)?;
                out.push(b'}');
            }
            Self::Equalizer { bands } => {
                out.extend_from_slice(b"{\"bands\":");
                serde_json::to_writer(&mut *out, bands).map_err(|_| ProtocolError::Json)?;
                out.push(b'}');
            }
            Self::Quality { highest } => {
                out.extend_from_slice(format!("{{\"highest\":{highest}}}").as_bytes());
            }
            Self::ApiRequest { path, params } => {
                out.extend_from_slice(b"{\"path\":");
                serde_json::to_writer(&mut *out, path).map_err(|_| ProtocolError::Json)?;
                if !params.is_empty() {
                    out.extend_from_slice(b",\"params\":{");
                    for (n, (k, v)) in params.iter().enumerate() {
                        if n > 0 {
                            out.push(b',');
                        }
                        serde_json::to_writer(&mut *out, k).map_err(|_| ProtocolError::Json)?;
                        out.push(b':');
                        match v {
                            ParamValue::Text(t) => serde_json::to_writer(&mut *out, t),
                            ParamValue::Number(x) => serde_json::to_writer(&mut *out, x),
                            ParamValue::Flag(b) => serde_json::to_writer(&mut *out, b),
                        }
                        .map_err(|_| ProtocolError::Json)?;
                    }
                    out.push(b'}');
                }
                out.push(b'}');
            }
            Self::BrowseRequest { request } => {
                out.push(b'{');
                request.encode_fields(&mut out)?;
                out.push(b'}');
            }
            Self::SongLyrics { storefront, id } => {
                out.extend_from_slice(b"{\"storefront\":");
                serde_json::to_writer(&mut *out, storefront).map_err(|_| ProtocolError::Json)?;
                out.extend_from_slice(b",\"id\":");
                serde_json::to_writer(&mut *out, id).map_err(|_| ProtocolError::Json)?;
                out.push(b'}');
            }
            Self::StationTracks { id } => {
                out.extend_from_slice(b"{\"id\":");
                serde_json::to_writer(&mut *out, id).map_err(|_| ProtocolError::Json)?;
                out.push(b'}');
            }
            Self::FavoriteAdd { kind, id } | Self::FavoriteRemove { kind, id } => {
                out.extend_from_slice(format!("{{\"type\":\"{}\",\"id\":", kind.wire()).as_bytes());
                serde_json::to_writer(&mut *out, id).map_err(|_| ProtocolError::Json)?;
                out.push(b'}');
            }
            Self::PlaylistAdd { id, songs } => {
                out.extend_from_slice(b"{\"id\":");
                serde_json::to_writer(&mut *out, id).map_err(|_| ProtocolError::Json)?;
                out.extend_from_slice(b",\"songs\":");
                serde_json::to_writer(&mut *out, songs).map_err(|_| ProtocolError::Json)?;
                out.push(b'}');
            }
            Self::PlaylistCreate { name, songs } => {
                out.extend_from_slice(b"{\"name\":");
                serde_json::to_writer(&mut *out, name).map_err(|_| ProtocolError::Json)?;
                out.extend_from_slice(b",\"songs\":");
                serde_json::to_writer(&mut *out, songs).map_err(|_| ProtocolError::Json)?;
                out.push(b'}');
            }
            Self::PlaylistRemoveSong { id, song } => {
                out.extend_from_slice(b"{\"id\":");
                serde_json::to_writer(&mut *out, id).map_err(|_| ProtocolError::Json)?;
                out.extend_from_slice(b",\"song\":");
                serde_json::to_writer(&mut *out, song).map_err(|_| ProtocolError::Json)?;
                out.push(b'}');
            }
            Self::PlaylistRename {
                id,
                name,
                description,
                is_public,
            } => {
                out.extend_from_slice(b"{\"id\":");
                serde_json::to_writer(&mut *out, id).map_err(|_| ProtocolError::Json)?;
                out.extend_from_slice(b",\"name\":");
                serde_json::to_writer(&mut *out, name).map_err(|_| ProtocolError::Json)?;
                if let Some(description) = description {
                    out.extend_from_slice(b",\"description\":");
                    serde_json::to_writer(&mut *out, description)
                        .map_err(|_| ProtocolError::Json)?;
                }
                if let Some(is_public) = is_public {
                    out.extend_from_slice(format!(",\"isPublic\":{is_public}").as_bytes());
                }
                out.push(b'}');
            }
            Self::PlaylistDelete { id } => {
                out.extend_from_slice(b"{\"id\":");
                serde_json::to_writer(&mut *out, id).map_err(|_| ProtocolError::Json)?;
                out.push(b'}');
            }
            Self::PlaylistReorder {
                id,
                entries,
                videos,
            } => {
                out.extend_from_slice(b"{\"id\":");
                serde_json::to_writer(&mut *out, id).map_err(|_| ProtocolError::Json)?;
                out.extend_from_slice(b",\"entries\":");
                serde_json::to_writer(&mut *out, entries).map_err(|_| ProtocolError::Json)?;
                out.extend_from_slice(b",\"videos\":");
                serde_json::to_writer(&mut *out, videos).map_err(|_| ProtocolError::Json)?;
                out.push(b'}');
            }
            Self::LibraryAdd { kind, ids } => {
                out.extend_from_slice(
                    format!("{{\"type\":\"{}\",\"ids\":", kind.wire()).as_bytes(),
                );
                serde_json::to_writer(&mut *out, ids).map_err(|_| ProtocolError::Json)?;
                out.push(b'}');
            }
            Self::Authorize
            | Self::SignOut
            | Self::Play
            | Self::Pause
            | Self::Next
            | Self::Previous
            | Self::GetState
            | Self::RetryCdm => {
                out.extend_from_slice(b"{}");
            }
        }
        out.push(b'}');
        out.push(b'\n');
        if out.len() > MAX_COMMAND_BYTES {
            return Err(ProtocolError::CommandTooLarge);
        }
        Ok(EncodedCommand(out))
    }
}

// ---------- events ----------

macro_rules! wire_enum {
    ($(#[$meta:meta])* $name:ident { $($variant:ident = $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
        pub enum $name {
            $(#[serde(rename = $text)] $variant),+
        }
    };
}

wire_enum!(Cdm { Ready = "ready", Unavailable = "unavailable" });
wire_enum!(CdmReason { NoComponentsApi = "no-components-api", Timeout = "timeout", Rejected = "rejected" });
wire_enum!(MusicKitState { Loading = "loading", Loaded = "loaded", Unavailable = "unavailable" });
wire_enum!(AuthState { SignedOut = "signedOut", Authorizing = "authorizing", SignedIn = "signedIn", Failed = "failed" });
wire_enum!(AuthReason {
    Cancelled = "cancelled", Denied = "denied", Unsupported = "unsupported", NotConfigured = "not-configured", Unknown = "unknown",
});
wire_enum!(Playback {
    Idle = "idle", Loading = "loading", Playing = "playing", Paused = "paused", Stopped = "stopped", Ended = "ended",
    Seeking = "seeking", Waiting = "waiting", Stalled = "stalled", Completed = "completed",
});
wire_enum!(
    /// Error codes the helper can report. A code the host does not know is a protocol violation, not an error to guess at.
    ErrorCode {
        BadJson = "bad-json", BadEnvelope = "bad-envelope", BadVersion = "bad-version", UnknownOp = "unknown-op",
        BadPayload = "bad-payload", TooLarge = "too-large", RateLimited = "rate-limited", CdmUnavailable = "cdm-unavailable",
        PlayerNotReady = "player-not-ready", MusickitUnavailable = "musickit-unavailable", NotConfigured = "not-configured",
        AlreadyConfigured = "already-configured", ConfigureFailed = "configure-failed", AuthFailed = "auth-failed",
        PlaybackFailed = "playback-failed", ApiFailed = "api-failed", ResponseTooLarge = "response-too-large",
        ResponseFiltered = "response-filtered", RequestBlocked = "request-blocked", CspViolation = "csp-violation",
        PlayerLoadFailed = "player-load-failed", PlayerCrashed = "player-crashed", BadEvent = "bad-event", Busy = "busy",
        Internal = "internal", QueueNotLoaded = "queue-not-loaded", NoToken = "no-token", TokenRejected = "token-rejected",
        EqualizerFailed = "equalizer-failed",
    }
);
wire_enum!(
    /// Whose developer token the helper uses: the one of Apple's web player, the backup token server's, or the one Banana
    /// stored.
    TokenOrigin { Web = "web", Server = "server", Stored = "stored" }
);

wire_enum!(
    /// Whether an Apple sign-in window is open in the helper, whoever asked for it.
    SignInWindow { Open = "open", Closed = "closed" }
);

impl Playback {
    /// Nothing is being played or prepared: safe moment to restart the helper.
    pub fn is_idle(self) -> bool {
        matches!(
            self,
            Self::Idle | Self::Paused | Self::Stopped | Self::Ended | Self::Completed
        )
    }
}

/// An artwork URL that passed the host check: `https`, no user info, no port, host under `mzstatic.com`, at most 512 bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtworkUrl(String);

impl ArtworkUrl {
    pub fn parse(text: &str) -> Option<Self> {
        if text.len() > 512 || text.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return None;
        }
        let rest = text.strip_prefix("https://")?;
        let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let host = &rest[..authority_end];
        let label_ok = |l: &str| {
            !l.is_empty()
                && l.len() <= 63
                && l.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        };
        let ok = host
            .strip_suffix(".mzstatic.com")
            .is_some_and(|prefix| prefix.split('.').all(label_ok));
        ok.then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ready {
    pub cdm: Cdm,
    pub reason: Option<CdmReason>,
    pub cdm_version: Option<String>,
    pub helper_version: String,
    pub electron: String,
    pub musickit: MusicKitState,
    pub musickit_version: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuthStatus {
    pub configured: bool,
    pub state: AuthState,
    pub reason: Option<AuthReason>,
}

/// The developer token the helper configures its player with. Never the token itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TokenInUse {
    pub origin: TokenOrigin,
    /// How long the web player's or the server's token stays valid. The host knows the lifetime of its own.
    pub expires_in: Option<Duration>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerState {
    pub playback: Playback,
    pub volume: f64,
    /// Index of the playing item in the queue, or -1.
    pub index: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TrackInfo {
    pub id: String,
    pub title: PlainText,
    pub artist: PlainText,
    pub album: PlainText,
    pub duration_ms: u32,
    pub artwork: Option<ArtworkUrl>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum NowPlaying {
    Cleared,
    Item(TrackInfo),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Time {
    pub seconds: f64,
    pub duration_seconds: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct QueueItem {
    pub id: String,
    pub title: PlainText,
    pub artist: PlainText,
    pub duration_ms: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Queue {
    pub index: i32,
    pub items: Vec<QueueItem>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HelperError {
    pub code: ErrorCode,
    /// Sanitised, at most 200 characters.
    pub message: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ApiResult {
    pub ok: bool,
    pub status: Option<u16>,
    pub data: Option<Value>,
    pub code: Option<ErrorCode>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Ready(Ready),
    AuthStatus(AuthStatus),
    Token(TokenInUse),
    SignInWindow(SignInWindow),
    State(PlayerState),
    NowPlaying(NowPlaying),
    Time(Time),
    Queue(Queue),
    Error(HelperError),
    ApiResult(ApiResult),
    OutputStatus(OutputStatus),
}

/// Whether the page plays on the output of command number `seq`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputStatus {
    pub seq: u32,
    pub ok: bool,
}

/// An event with the id of the command it answers, when it answers one.
#[derive(Clone, Debug, PartialEq)]
pub struct Received {
    pub event: Event,
    pub reply_to: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Envelope {
    v: u8,
    op: String,
    payload: Value,
    #[serde(default)]
    reply_to: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ReadyWire {
    cdm: Cdm,
    reason: Option<CdmReason>,
    cdm_version: Option<String>,
    helper_version: String,
    electron: String,
    musickit: MusicKitState,
    musickit_version: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct AuthWire {
    configured: bool,
    state: AuthState,
    reason: Option<AuthReason>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct TokenWire {
    source: TokenOrigin,
    expires_in_s: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WindowWire {
    state: SignInWindow,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StateWire {
    playback: Playback,
    volume: f64,
    index: i32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ItemWire {
    id: String,
    title: String,
    artist: String,
    album: String,
    duration_ms: u32,
    artwork_url: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClearedWire {
    #[allow(dead_code)]
    id: (),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct TimeWire {
    s: f64,
    duration_s: Option<f64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct QueueItemWire {
    id: String,
    title: String,
    artist: String,
    duration_ms: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QueueWire {
    index: i32,
    items: Vec<QueueItemWire>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ErrorWire {
    code: ErrorCode,
    message: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApiWire {
    ok: bool,
    status: Option<u16>,
    data: Option<Value>,
    code: Option<ErrorCode>,
}

fn version_ok(s: &str) -> bool {
    let mut chars = s.chars();
    s.len() <= 32
        && chars.next().is_some_and(|c| c.is_ascii_digit())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '-'))
}

fn schema<T>(ok: bool, value: T) -> Result<T, ProtocolError> {
    if ok {
        Ok(value)
    } else {
        Err(ProtocolError::Schema)
    }
}

fn parse<T: for<'de> Deserialize<'de>>(payload: Value) -> Result<T, ProtocolError> {
    serde_json::from_value(payload).map_err(|_| ProtocolError::Schema)
}

/// Helper text for display: the same cleaning as catalog text (control characters, and the bidirectional marks, overrides
/// and isolates that `PlainText::sanitize` keeps), then at most `max_chars` characters.
fn text_of(s: &str, max_chars: usize) -> PlainText {
    let clean = clean_text(s);
    if clean.as_str().chars().count() <= max_chars {
        clean
    } else {
        clean_text(&clean.as_str().chars().take(max_chars).collect::<String>())
    }
}

fn index_ok(i: i32) -> bool {
    (-1..=MAX_QUEUE_ITEMS as i32).contains(&i)
}

fn seconds_ok(s: f64) -> bool {
    s.is_finite() && (0.0..=MAX_SECONDS).contains(&s)
}

/// Parse one NDJSON line from the helper. Anything outside the contract is an error, never a guess.
pub fn parse_event(line: &str) -> Result<Received, ProtocolError> {
    if line.len() > MAX_EVENT_BYTES {
        return Err(ProtocolError::EventTooLarge);
    }
    let env: Envelope = serde_json::from_str(line).map_err(|_| ProtocolError::Json)?;
    if env.v != WIRE_VERSION {
        return Err(ProtocolError::Version);
    }
    let event = match env.op.as_str() {
        "ready" => {
            let w: ReadyWire = parse(env.payload)?;
            let versions = version_ok(&w.helper_version)
                && version_ok(&w.electron)
                && w.cdm_version.as_deref().is_none_or(version_ok)
                && w.musickit_version.as_deref().is_none_or(version_ok);
            schema(
                versions,
                Event::Ready(Ready {
                    cdm: w.cdm,
                    reason: w.reason,
                    cdm_version: w.cdm_version,
                    helper_version: w.helper_version,
                    electron: w.electron,
                    musickit: w.musickit,
                    musickit_version: w.musickit_version,
                }),
            )?
        }
        "authStatus" => {
            let w: AuthWire = parse(env.payload)?;
            Event::AuthStatus(AuthStatus {
                configured: w.configured,
                state: w.state,
                reason: w.reason,
            })
        }
        "token" => {
            let w: TokenWire = parse(env.payload)?;
            schema(
                w.expires_in_s.is_none_or(|s| s <= MAX_TOKEN_LIFETIME_S)
                    && (w.source == TokenOrigin::Stored || w.expires_in_s.is_some()),
                Event::Token(TokenInUse {
                    origin: w.source,
                    expires_in: w.expires_in_s.map(|s| Duration::from_secs(u64::from(s))),
                }),
            )?
        }
        "signInWindow" => {
            let w: WindowWire = parse(env.payload)?;
            Event::SignInWindow(w.state)
        }
        "state" => {
            let w: StateWire = parse(env.payload)?;
            schema(
                w.volume.is_finite() && (0.0..=1.0).contains(&w.volume) && index_ok(w.index),
                Event::State(PlayerState {
                    playback: w.playback,
                    volume: w.volume,
                    index: w.index,
                }),
            )?
        }
        "nowPlaying" => {
            if env.payload.get("id").is_some_and(Value::is_null) {
                let _: ClearedWire = parse(env.payload)?;
                Event::NowPlaying(NowPlaying::Cleared)
            } else {
                let w: ItemWire = parse(env.payload)?;
                // A refused address costs the picture, never the song: without the event it counts as never started.
                let artwork = w.artwork_url.as_deref().and_then(ArtworkUrl::parse);
                schema(
                    valid_id(&w.id) && w.duration_ms <= 86_400_000,
                    Event::NowPlaying(NowPlaying::Item(TrackInfo {
                        id: w.id,
                        title: text_of(&w.title, 300),
                        artist: text_of(&w.artist, 200),
                        album: text_of(&w.album, 300),
                        duration_ms: w.duration_ms,
                        artwork,
                    })),
                )?
            }
        }
        "time" => {
            let w: TimeWire = parse(env.payload)?;
            schema(
                seconds_ok(w.s) && w.duration_s.is_none_or(seconds_ok),
                Event::Time(Time {
                    seconds: w.s,
                    duration_seconds: w.duration_s,
                }),
            )?
        }
        "outputStatus" => Event::OutputStatus(parse(env.payload)?),
        "queue" => {
            let w: QueueWire = parse(env.payload)?;
            let items_ok = w.items.len() <= MAX_QUEUE_ITEMS
                && w.items
                    .iter()
                    .all(|i| valid_id(&i.id) && i.duration_ms <= 86_400_000);
            schema(
                items_ok && index_ok(w.index),
                Event::Queue(Queue {
                    index: w.index,
                    items: w
                        .items
                        .into_iter()
                        .map(|i| QueueItem {
                            id: i.id,
                            title: text_of(&i.title, 300),
                            artist: text_of(&i.artist, 200),
                            duration_ms: i.duration_ms,
                        })
                        .collect(),
                }),
            )?
        }
        "error" => {
            let w: ErrorWire = parse(env.payload)?;
            Event::Error(HelperError {
                code: w.code,
                message: text_of(&w.message, 200).to_string(),
            })
        }
        "apiResult" => {
            let w: ApiWire = parse(env.payload)?;
            schema(
                w.status.is_none_or(|s| s <= 999),
                Event::ApiResult(ApiResult {
                    ok: w.ok,
                    status: w.status,
                    data: w.data,
                    code: w.code,
                }),
            )?
        }
        _ => return Err(ProtocolError::UnknownOp),
    };
    Ok(Received {
        event,
        reply_to: env.reply_to,
    })
}

#[cfg(test)]
mod browse_protocol_tests {
    use super::*;

    fn page(limit: u8, offset: u32, language: Option<&str>) -> PageRequest {
        PageRequest {
            limit,
            offset,
            language: language.map(str::to_owned),
        }
    }

    #[test]
    fn browse_requests_encode_the_exact_closed_wire_shapes() {
        let cases: Vec<(BrowseRequest, &str)> = vec![
            (
                BrowseRequest::Recommendations(page(2, 0, None)),
                r#"{"v":1,"id":7,"op":"browseRequest","payload":{"shape":"recommendations","limit":2,"offset":0}}"#,
            ),
            (
                BrowseRequest::RecommendationContents {
                    id: "rec.group1".into(),
                    page: page(10, 25, Some("pt-BR")),
                },
                r#"{"v":1,"id":7,"op":"browseRequest","payload":{"shape":"recommendationContents","id":"rec.group1","limit":10,"offset":25,"language":"pt-BR"}}"#,
            ),
            (
                BrowseRequest::RecentPlayed(page(10, 0, None)),
                r#"{"v":1,"id":7,"op":"browseRequest","payload":{"shape":"recentPlayed","limit":10,"offset":0}}"#,
            ),
            (
                BrowseRequest::RecentTracks(page(30, 25, None)),
                r#"{"v":1,"id":7,"op":"browseRequest","payload":{"shape":"recentTracks","limit":30,"offset":25}}"#,
            ),
            (
                BrowseRequest::HeavyRotation(page(8, 0, None)),
                r#"{"v":1,"id":7,"op":"browseRequest","payload":{"shape":"heavyRotation","limit":8,"offset":0}}"#,
            ),
            (
                BrowseRequest::RecentlyAdded(page(25, 0, None)),
                r#"{"v":1,"id":7,"op":"browseRequest","payload":{"shape":"recentlyAdded","limit":25,"offset":0}}"#,
            ),
            (
                BrowseRequest::LibrarySongs(page(25, 0, Some("en-US"))),
                r#"{"v":1,"id":7,"op":"browseRequest","payload":{"shape":"librarySongs","limit":25,"offset":0,"language":"en-US"}}"#,
            ),
            (
                BrowseRequest::LibraryAlbums(page(25, 0, None)),
                r#"{"v":1,"id":7,"op":"browseRequest","payload":{"shape":"libraryAlbums","limit":25,"offset":0}}"#,
            ),
            (
                BrowseRequest::LibraryArtists(page(25, 0, Some("pt-BR"))),
                r#"{"v":1,"id":7,"op":"browseRequest","payload":{"shape":"libraryArtists","limit":25,"offset":0,"language":"pt-BR"}}"#,
            ),
            (
                BrowseRequest::LibraryPlaylists(page(25, 0, None)),
                r#"{"v":1,"id":7,"op":"browseRequest","payload":{"shape":"libraryPlaylists","limit":25,"offset":0}}"#,
            ),
            (
                BrowseRequest::FavoriteTracks(page(100, 25, None)),
                r#"{"v":1,"id":7,"op":"browseRequest","payload":{"shape":"favoriteTracks","limit":100,"offset":25}}"#,
            ),
            (
                BrowseRequest::LibraryPlaylistTracks {
                    id: "p.123".into(),
                    page: page(100, 25, None),
                },
                r#"{"v":1,"id":7,"op":"browseRequest","payload":{"shape":"libraryPlaylistTracks","id":"p.123","limit":100,"offset":25}}"#,
            ),
            (
                BrowseRequest::LibraryAlbumTracks {
                    id: "l.abc".into(),
                    page: page(25, 0, None),
                },
                r#"{"v":1,"id":7,"op":"browseRequest","payload":{"shape":"libraryAlbumTracks","id":"l.abc","limit":25,"offset":0}}"#,
            ),
            (
                BrowseRequest::LibraryArtistAlbums {
                    id: "r.xyz".into(),
                    page: page(100, 25, None),
                },
                r#"{"v":1,"id":7,"op":"browseRequest","payload":{"shape":"libraryArtistAlbums","id":"r.xyz","limit":100,"offset":25}}"#,
            ),
            (
                BrowseRequest::CatalogAlbumTracks {
                    storefront: "us".into(),
                    id: "1440857781".into(),
                    page: page(25, 0, None),
                },
                r#"{"v":1,"id":7,"op":"browseRequest","payload":{"shape":"catalogAlbumTracks","id":"1440857781","storefront":"us","limit":25,"offset":0}}"#,
            ),
            (
                BrowseRequest::CatalogPlaylistTracks {
                    storefront: "gb".into(),
                    id: "pl.u-123".into(),
                    page: page(25, 0, None),
                },
                r#"{"v":1,"id":7,"op":"browseRequest","payload":{"shape":"catalogPlaylistTracks","id":"pl.u-123","storefront":"gb","limit":25,"offset":0}}"#,
            ),
            (
                BrowseRequest::Genres {
                    storefront: "us".into(),
                    page: page(20, 0, None),
                },
                r#"{"v":1,"id":7,"op":"browseRequest","payload":{"shape":"genres","storefront":"us","limit":20,"offset":0}}"#,
            ),
            (
                BrowseRequest::Charts {
                    storefront: "us".into(),
                    genre: Some("14".into()),
                    page: page(200, 50, Some("en-US")),
                },
                r#"{"v":1,"id":7,"op":"browseRequest","payload":{"shape":"charts","storefront":"us","genre":"14","limit":200,"offset":50,"language":"en-US"}}"#,
            ),
        ];
        for (request, expected) in cases {
            let command = Command::BrowseRequest { request };
            assert_eq!(command.op(), "browseRequest");
            assert!(!command.needs_cdm());
            assert!(!command.is_serial());
            assert!(!command.is_user_transport());
            let encoded = command.encode(7).expect("valid");
            assert_eq!(
                std::str::from_utf8(encoded.as_bytes()).expect("utf8"),
                format!("{expected}\n")
            );
        }
    }

    #[test]
    fn library_writes_encode_exactly_and_refuse_anything_out_of_bounds() {
        let text = |command: &Command| {
            String::from_utf8(command.encode(7).expect("valid").as_bytes().to_vec()).expect("utf8")
        };
        let ids = |list: &[&str]| list.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>();
        let add = |id: &str, songs: Vec<String>| Command::PlaylistAdd {
            id: id.into(),
            songs,
        };
        let create = |name: &str, songs: Vec<String>| Command::PlaylistCreate {
            name: name.into(),
            songs,
        };
        let save = |kind, ids| Command::LibraryAdd { kind, ids };
        for (command, op, payload) in [
            (
                add("p.abc", ids(&["2", "1"])),
                "playlistAdd",
                r#"{"id":"p.abc","songs":["2","1"]}"#,
            ),
            (
                create("Früh \"wach\"", Vec::new()),
                "playlistCreate",
                r#"{"name":"Früh \"wach\"","songs":[]}"#,
            ),
            (
                save(LibraryKind::Songs, ids(&["1", "2"])),
                "libraryAdd",
                r#"{"type":"songs","ids":["1","2"]}"#,
            ),
            (
                save(LibraryKind::Albums, ids(&["9"])),
                "libraryAdd",
                r#"{"type":"albums","ids":["9"]}"#,
            ),
        ] {
            assert_eq!(command.op(), op);
            assert!(!command.needs_cdm() && !command.is_serial() && !command.is_user_transport());
            assert_eq!(
                text(&command),
                format!("{{\"v\":1,\"id\":7,\"op\":\"{op}\",\"payload\":{payload}}}\n")
            );
        }
        // The longest list still fits one line.
        let full = vec!["1".repeat(64); MAX_WRITE_ITEMS];
        assert!(add("p.a", full.clone()).encode(u32::MAX).is_ok());
        assert!(
            create(&"é".repeat(MAX_PLAYLIST_NAME), full.clone())
                .encode(1)
                .is_ok()
        );
        let mut over = full;
        over.push("1".into());
        for bad in [
            add("p.a", Vec::new()),
            add("p.a", over.clone()),
            add("p.a", ids(&["1,2"])),
            add("", ids(&["1"])),
            add("p.a/tracks", ids(&["1"])),
            add("..", ids(&["1"])),
            create("", Vec::new()),
            create(" a", Vec::new()),
            create("a\u{feff}", Vec::new()),
            create("a\nb", Vec::new()),
            create(&"a".repeat(MAX_PLAYLIST_NAME + 1), Vec::new()),
            create("a", over.clone()),
            save(LibraryKind::Songs, Vec::new()),
            save(LibraryKind::Songs, over),
            save(LibraryKind::Albums, ids(&["../1"])),
        ] {
            assert!(
                matches!(bad.encode(1), Err(ProtocolError::InvalidCommand)),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn song_lyrics_names_one_song_in_one_country() {
        let lyrics = |storefront: &str, id: &str| Command::SongLyrics {
            storefront: storefront.into(),
            id: id.into(),
        };
        let line = lyrics("br", "1440857781").encode(7).expect("valid");
        assert_eq!(
            std::str::from_utf8(line.as_bytes()).expect("utf8"),
            "{\"v\":1,\"id\":7,\"op\":\"songLyrics\",\"payload\":{\"storefront\":\"br\",\"id\":\"1440857781\"}}\n"
        );
        assert!(!lyrics("br", "1").needs_cdm() && !lyrics("br", "1").is_serial());
        for (storefront, id) in [
            ("BR", "1"),
            ("bra", "1"),
            ("", "1"),
            ("br", ""),
            ("br", "../me"),
            ("br", "1/x"),
            ("br", "1?l=x"),
        ] {
            assert!(
                matches!(
                    lyrics(storefront, id).encode(1),
                    Err(ProtocolError::InvalidCommand)
                ),
                "{storefront:?} {id:?}"
            );
        }
    }

    #[test]
    fn station_tracks_names_one_station() {
        let station = |id: &str| Command::StationTracks { id: id.into() };
        let line = station("ra.q-MD4-a_1").encode(7).expect("valid");
        assert_eq!(
            std::str::from_utf8(line.as_bytes()).expect("utf8"),
            "{\"v\":1,\"id\":7,\"op\":\"stationTracks\",\"payload\":{\"id\":\"ra.q-MD4-a_1\"}}\n"
        );
        assert!(!station("ra.1").needs_cdm() && !station("ra.1").is_serial());
        for id in [
            "",
            "pl.1",
            "1440857781",
            "ra.../me",
            "ra.1/x",
            "ra.1?limit=9",
        ] {
            assert!(
                matches!(station(id).encode(1), Err(ProtocolError::InvalidCommand)),
                "{id:?}"
            );
        }
    }

    /// One song, and no way to name a method, a path or a body.
    #[test]
    fn favorite_add_names_one_catalog_song_and_refuses_anything_else() {
        let favorite = |id: &str| Command::FavoriteAdd {
            kind: FavoriteKind::Song,
            id: id.into(),
        };
        let command = favorite("1440857781");
        assert_eq!(command.op(), "favoriteAdd");
        assert!(!command.needs_cdm());
        assert!(!command.is_serial());
        assert!(!command.is_user_transport());
        assert_eq!(
            std::str::from_utf8(command.encode(7).expect("valid").as_bytes()).expect("utf8"),
            "{\"v\":1,\"id\":7,\"op\":\"favoriteAdd\",\"payload\":{\"type\":\"songs\",\"id\":\"1440857781\"}}\n"
        );
        for (kind, wire) in [
            (FavoriteKind::Album, "albums"),
            (FavoriteKind::Playlist, "playlists"),
            (FavoriteKind::Artist, "artists"),
        ] {
            let command = Command::FavoriteAdd {
                kind,
                id: "pl.u-1".into(),
            };
            let line = command.encode(7).expect("valid");
            let line = std::str::from_utf8(line.as_bytes()).expect("utf8");
            assert!(line.contains(&format!("{{\"type\":\"{wire}\",\"id\":\"pl.u-1\"}}")));
        }
        for bad in [
            "",
            "..",
            "../1",
            "1,2",
            "1&x=2",
            "a b",
            "1\n",
            &"1".repeat(65),
        ] {
            assert!(
                matches!(favorite(bad).encode(1), Err(ProtocolError::InvalidCommand)),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn playlist_edits_carry_only_their_own_checked_fields() {
        let line = |command: Command| {
            let line = command.encode(7).expect("valid");
            std::str::from_utf8(line.as_bytes())
                .expect("utf8")
                .to_owned()
        };
        let rename =
            |id: &str, name: &str, description: Option<&str>, is_public| Command::PlaylistRename {
                id: id.into(),
                name: name.into(),
                description: description.map(str::to_owned),
                is_public,
            };
        let remove = |id: &str, song: &str| Command::PlaylistRemoveSong {
            id: id.into(),
            song: song.into(),
        };
        let delete = |id: &str| Command::PlaylistDelete { id: id.into() };
        assert!(line(remove("p.a", "i.1")).ends_with(
            "\"op\":\"playlistRemoveSong\",\"payload\":{\"id\":\"p.a\",\"song\":\"i.1\"}}\n"
        ));
        assert!(
            line(delete("p.a"))
                .ends_with("\"op\":\"playlistDelete\",\"payload\":{\"id\":\"p.a\"}}\n")
        );
        assert!(line(rename("p.a", "New", Some("a\n\"b"), Some(true))).ends_with(
            "\"payload\":{\"id\":\"p.a\",\"name\":\"New\",\"description\":\"a\\n\\\"b\",\"isPublic\":true}}\n"
        ));
        assert!(
            line(rename("p.a", "New", None, None))
                .ends_with("\"payload\":{\"id\":\"p.a\",\"name\":\"New\"}}\n")
        );
        let long = "a".repeat(MAX_PLAYLIST_DESCRIPTION + 1);
        for bad in [
            remove("..", "i.1"),
            remove("p.a", ""),
            remove("p.a", "i.1,i.2"),
            delete(""),
            delete("p.a/tracks"),
            rename("p.a", " New", None, None),
            rename("p.a", "New", Some("a\u{0}"), None),
            rename("p.a", "New", Some(&long), None),
        ] {
            assert!(
                matches!(bad.encode(1), Err(ProtocolError::InvalidCommand)),
                "{}",
                bad.op()
            );
        }
    }

    #[test]
    fn a_new_order_is_a_bounded_list_that_says_which_entries_are_videos() {
        let order = |id: &str, entries: &[&str], videos: &[usize]| Command::PlaylistReorder {
            id: id.into(),
            entries: entries.iter().map(|id| (*id).to_owned()).collect(),
            videos: videos.to_vec(),
        };
        let good = order("p.a", &["i.2", "i.v", "i.1"], &[1]);
        assert!(!good.needs_cdm() && !good.is_serial());
        let line = good.encode(7).expect("valid");
        assert!(std::str::from_utf8(line.as_bytes()).expect("utf8").ends_with(
            "\"op\":\"playlistReorder\",\"payload\":{\"id\":\"p.a\",\"entries\":[\"i.2\",\"i.v\",\"i.1\"],\"videos\":[1]}}\n"
        ));
        let id = "i.123456789012345678";
        assert!(
            order("p.a", &[id; MAX_PLAYLIST_ORDER], &[])
                .encode(1)
                .is_ok()
        );
        for bad in [
            order("..", &["i.1", "i.2"], &[]),
            order("p.a", &[], &[]),
            order("p.a", &["i.1"], &[]),
            order("p.a", &["i.1", "i.2,i.3"], &[]),
            order("p.a", &["i.1", "i.2"], &[2]),
            order("p.a", &["i.1", "i.2"], &[1, 0]),
            order("p.a", &["i.1", "i.2"], &[1, 1]),
            order("p.a", &[id; MAX_PLAYLIST_ORDER + 1], &[]),
        ] {
            assert!(matches!(bad.encode(1), Err(ProtocolError::InvalidCommand)));
        }
        let long = "i".repeat(100);
        assert!(matches!(
            order("p.a", &[long.as_str(); MAX_PLAYLIST_ORDER], &[]).encode(1),
            Err(ProtocolError::CommandTooLarge)
        ));
    }

    #[test]
    fn favorite_remove_is_a_command_of_its_own_with_the_same_checks() {
        let remove = |kind: FavoriteKind, id: &str| Command::FavoriteRemove {
            kind,
            id: id.into(),
        };
        for (kind, wire) in [
            (FavoriteKind::Song, "songs"),
            (FavoriteKind::Album, "albums"),
            (FavoriteKind::Playlist, "playlists"),
            (FavoriteKind::Artist, "artists"),
        ] {
            let command = remove(kind, "1440857781");
            assert!(!command.needs_cdm() && !command.is_serial());
            let line = command.encode(7).expect("valid");
            assert_eq!(
                std::str::from_utf8(line.as_bytes()).expect("utf8"),
                format!(
                    "{{\"v\":1,\"id\":7,\"op\":\"favoriteRemove\",\"payload\":{{\"type\":\"{wire}\",\"id\":\"1440857781\"}}}}\n"
                )
            );
        }
        for bad in ["", "..", "../1", "1,2", "1&x=2", &"1".repeat(65)] {
            assert!(
                matches!(
                    remove(FavoriteKind::Song, bad).encode(1),
                    Err(ProtocolError::InvalidCommand)
                ),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn browse_requests_refuse_out_of_range_or_path_like_fields() {
        let invalid = |request: BrowseRequest| {
            assert!(
                matches!(
                    Command::BrowseRequest { request }.encode(1),
                    Err(ProtocolError::InvalidCommand)
                ),
                "accepted an invalid browse request"
            );
        };
        // Per-shape limits.
        invalid(BrowseRequest::Recommendations(page(0, 0, None)));
        invalid(BrowseRequest::Recommendations(page(3, 0, None)));
        invalid(BrowseRequest::RecommendationContents {
            id: "rec.1".into(),
            page: page(11, 0, None),
        });
        invalid(BrowseRequest::RecentPlayed(page(11, 0, None)));
        invalid(BrowseRequest::RecentTracks(page(31, 0, None)));
        invalid(BrowseRequest::HeavyRotation(page(9, 0, None)));
        invalid(BrowseRequest::RecentlyAdded(page(26, 0, None)));
        invalid(BrowseRequest::LibrarySongs(page(26, 0, None)));
        invalid(BrowseRequest::LibraryAlbums(page(26, 0, None)));
        invalid(BrowseRequest::LibraryArtists(page(26, 0, None)));
        invalid(BrowseRequest::LibraryPlaylists(page(26, 0, None)));
        invalid(BrowseRequest::LibraryPlaylistTracks {
            id: "p.1".into(),
            page: page(101, 0, None),
        });
        invalid(BrowseRequest::LibraryAlbumTracks {
            id: "l.1".into(),
            page: page(101, 0, None),
        });
        invalid(BrowseRequest::LibraryArtistAlbums {
            id: "r.1".into(),
            page: page(101, 0, None),
        });
        invalid(BrowseRequest::CatalogAlbumTracks {
            storefront: "us".into(),
            id: "a1".into(),
            page: page(101, 0, None),
        });
        invalid(BrowseRequest::CatalogPlaylistTracks {
            storefront: "us".into(),
            id: "pl.1".into(),
            page: page(101, 0, None),
        });
        invalid(BrowseRequest::Genres {
            storefront: "us".into(),
            page: page(21, 0, None),
        });
        invalid(BrowseRequest::Charts {
            storefront: "us".into(),
            genre: None,
            page: page(201, 0, None),
        });
        // Offset and language.
        invalid(BrowseRequest::LibrarySongs(page(25, 1_000_000_001, None)));
        for bad in [
            "EN",
            "e",
            "en_US",
            "en-",
            "pt-BR-",
            "en-US!",
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        ] {
            invalid(BrowseRequest::LibrarySongs(page(25, 0, Some(bad))));
        }
        // Path-like or oversized ids, storefronts and genre.
        for bad in ["", "..", "a..b", "a/b", "a?b", ".", "---"] {
            invalid(BrowseRequest::RecommendationContents {
                id: bad.into(),
                page: page(10, 0, None),
            });
            invalid(BrowseRequest::LibraryPlaylistTracks {
                id: bad.into(),
                page: page(25, 0, None),
            });
            invalid(BrowseRequest::LibraryArtistAlbums {
                id: bad.into(),
                page: page(25, 0, None),
            });
            invalid(BrowseRequest::CatalogAlbumTracks {
                storefront: "us".into(),
                id: bad.into(),
                page: page(25, 0, None),
            });
            invalid(BrowseRequest::Charts {
                storefront: "us".into(),
                genre: Some(bad.into()),
                page: page(10, 0, None),
            });
        }
        invalid(BrowseRequest::RecommendationContents {
            id: "a".repeat(129),
            page: page(10, 0, None),
        });
        for bad in ["US", "usa", "u", "u1", "us/.."] {
            invalid(BrowseRequest::Genres {
                storefront: bad.into(),
                page: page(20, 0, None),
            });
            invalid(BrowseRequest::Charts {
                storefront: bad.into(),
                genre: None,
                page: page(10, 0, None),
            });
        }
    }
}
