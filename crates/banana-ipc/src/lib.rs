//! Bounded v1 messages from the desktop relay.

use banana_core::{secret::Secret, session::Command};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::fmt;

pub mod bridge;
pub use bridge::*;

pub mod library;
pub use library::*;
pub mod local;
pub use local::LocalLibrary;

pub mod settings;
pub use settings::*;

pub const PROTOCOL_VERSION: u16 = 1;
pub const MAX_FRAME_BYTES: usize = 65_536;
pub const MAX_QUERY_BYTES: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Sender {
    Ui,
    Player,
    Shell,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OpName {
    // Ui
    Search,
    PlayNext,
    AddSoundCloudLink,
    PlayNow,
    StartCollection,
    ResolveKeepQueue,
    Move,
    Remove,
    Jump,
    Next,
    Previous,
    TogglePlay,
    SeekPreview,
    SeekCommit,
    SeekCancel,
    SetShuffle,
    SetRepeat,
    Undo,
    RetryEntry,
    SkipUnavailable,
    SetVolume,
    SignOut,
    RequestDiagnostics,
    RequestLibrary,
    RequestSettings,
    SetSetting,
    AddFolder,
    RemoveFolder,
    Rescan,
    ClearArtCache,
    AppleSignIn,
    AppleSignOut,
    AppleRetry,
    AppleSearch,
    AppleArtist,
    // Player
    PlayerReport,
    Authorized,
    AuthFailed,
    // Shell
    Activate,
    WindowClosed,
    Quit,
    TrayAction,
}

/// Stage 1: envelope only. Payload stays raw until the allowlist passes.
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RawEnvelope {
    pub v: u16,
    pub id: u32,
    pub sender: Sender,
    pub op: OpName,
    pub payload: serde_json::Value,
}

/// Stage 2: typed. Each payload struct uses deny_unknown_fields.
pub enum Inbound {
    Command(banana_core::session::Command),
    Search {
        query: String,
    },
    AddSoundCloudLink(banana_core::soundcloud::Permalink),
    PlayerReport(banana_core::player::PlayerReport),
    Authorized {
        music_user_token: banana_core::secret::Secret,
    },
    AuthFailed {
        reason: AuthFailure,
    },
    SignOut,
    RequestDiagnostics,
    RequestLibrary,
    RequestSettings,
    SetSetting {
        key: SettingKey,
        value: bool,
    },
    AddFolder,
    RemoveFolder {
        index: u8,
    },
    Rescan,
    ClearArtCache,
    Activate,
    WindowClosed,
    Quit,
    TrayAction(TrayActionWire),
    /// The Sign in button on the Apple Music card. `click` is the one-shot value from the `appleStatus` that rendered the
    /// button; the host sends `authorize` to the helper only when it matches. It is a render proof (the page was shown the
    /// button), not a proof that a person clicked it.
    AppleSignIn {
        click: u32,
    },
    AppleSignOut,
    AppleRetry,
    AppleSearch {
        query: String,
    },
    /// The page opens an Apple Music artist. `artist` is the catalog id of an artist the host told the page about (in an
    /// `appleTrackArtists` message or on an artist page); the host refuses any other.
    AppleArtist {
        artist: banana_core::ids::CatalogId,
    },
}

impl fmt::Debug for Inbound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Command(command) => f.debug_tuple("Command").field(command).finish(),
            Self::Search { query } => f
                .debug_struct("Search")
                .field("query_len", &query.len())
                .finish(),
            Self::AddSoundCloudLink(_) => f.write_str("AddSoundCloudLink"),
            Self::PlayerReport(report) => f.debug_tuple("PlayerReport").field(report).finish(),
            Self::Authorized { music_user_token } => f
                .debug_struct("Authorized")
                .field("music_user_token", music_user_token)
                .finish(),
            Self::AuthFailed { reason } => f
                .debug_struct("AuthFailed")
                .field("reason", reason)
                .finish(),
            Self::SignOut => f.write_str("SignOut"),
            Self::RequestLibrary => f.write_str("RequestLibrary"),
            Self::RequestSettings => f.write_str("RequestSettings"),
            Self::SetSetting { key, value } => f
                .debug_struct("SetSetting")
                .field("key", key)
                .field("value", value)
                .finish(),
            Self::AddFolder => f.write_str("AddFolder"),
            Self::RemoveFolder { index } => f
                .debug_struct("RemoveFolder")
                .field("index", index)
                .finish(),
            Self::Rescan => f.write_str("Rescan"),
            Self::ClearArtCache => f.write_str("ClearArtCache"),
            Self::RequestDiagnostics => f.write_str("RequestDiagnostics"),
            Self::Activate => f.write_str("Activate"),
            Self::WindowClosed => f.write_str("WindowClosed"),
            Self::Quit => f.write_str("Quit"),
            Self::TrayAction(action) => f.debug_tuple("TrayAction").field(action).finish(),
            Self::AppleSignIn { .. } => f.write_str("AppleSignIn"),
            Self::AppleSignOut => f.write_str("AppleSignOut"),
            Self::AppleRetry => f.write_str("AppleRetry"),
            Self::AppleSearch { query } => f
                .debug_struct("AppleSearch")
                .field("query_len", &query.len())
                .finish(),
            Self::AppleArtist { artist } => f
                .debug_struct("AppleArtist")
                .field("artist", artist)
                .finish(),
        }
    }
}

/// Where Apple Music stands, for the Settings card. A closed set: the page owns every word it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AppleState {
    /// No developer token is stored on this PC.
    NotSetUp,
    /// The helper is not installed next to Banana.
    NotInstalled,
    Starting,
    Recovering,
    /// Protected playback (Widevine) is not ready. Retry asks the helper to check again.
    CdmUnavailable,
    /// The helper failed and is not restarted until Retry.
    Unavailable,
    /// Ready, and nobody is signed in to Apple Music.
    SignedOut,
    /// Ready and signed in.
    Connected,
}

/// Why Apple Music is in its state, when the page can say more than the state. A closed set, never free text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AppleReason {
    // Unavailable
    DataDirUnusable,
    AnotherInstance,
    ConfigureFailed,
    TokenInvalid,
    TokenExpired,
    /// With `connected` or `signedOut`: the developer token runs out within days and needs replacing.
    TokenExpiring,
    HelperFailing,
    // Protected playback
    NoComponents,
    CdmTimeout,
    CdmRejected,
    // A sign-in that did not finish
    SignInCancelled,
    SignInDenied,
    SignInUnsupported,
    SignInFailed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AuthFailure {
    Cancelled,
    Denied,
    NetworkError,
    OriginMismatch,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrayActionWire {
    ShowWindow,
    PlayPause,
    Next,
    Previous,
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum IpcError {
    #[error("frame exceeds the size limit")]
    TooLarge,
    #[error("frame is not valid UTF-8 JSON")]
    Malformed,
    #[error("unsupported protocol version")]
    Version,
    #[error("sender does not match the channel")]
    SenderMismatch,
    #[error("operation not allowed for this sender")]
    NotAllowed,
    #[error("payload does not match the schema for this operation")]
    Schema,
    #[error("a field exceeds its bound")]
    Bounds,
    #[error("SoundCloud metadata is unavailable")]
    SoundCloudLookupFailed,
    #[error("a SoundCloud link is already being resolved")]
    SoundCloudLookupBusy,
    /// Apple Music is not connected, or the helper could not take the request now.
    #[error("Apple Music is unavailable")]
    AppleUnavailable,
    /// The Apple Music helper has too many requests waiting. Nothing is retried; the page may ask again.
    #[error("Apple Music is busy")]
    AppleBusy,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase", tag = "op", content = "payload")]
pub enum Outbound {
    Library(LibrarySnapshot),
    LibraryBegin {
        r#gen: u32,
        demo: bool,
        counts: LibCounts,
    },
    LibraryPage {
        r#gen: u32,
        seq: u32,
        last: bool,
        artists: Vec<LibArtist>,
        albums: Vec<LibAlbum>,
        songs: Vec<LibSong>,
        playlists: Vec<LibPlaylist>,
    },
    /// The authoritative settings. The reply to `requestSettings` and `setSetting`.
    Settings(SettingsSnapshot),
    /// A settings change could not be written to disk. It still applies for
    /// this run. The page owns the wording; there is no payload.
    SettingsSaveFailed,
    Snapshot(banana_core::session::QueueSnapshot),
    Notice(banana_core::notice::Notice),
    Prompt(banana_core::queue::KeepQueuePrompt),
    SearchResults {
        query_id: u32,
        tracks: Vec<banana_core::track::TrackMeta>,
    },
    Player(banana_core::player::PlayerCommand),
    Error {
        code: IpcError,
    }, // serialize the variant name only
    /// Apple Music's state for the Settings card. `click` is present only while a Sign in button may render: the page sends
    /// it back with `appleSignIn`, once, as a render proof.
    AppleStatus {
        state: AppleState,
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<AppleReason>,
        #[serde(skip_serializing_if = "Option::is_none")]
        click: Option<u32>,
    },
    /// Apple Music search results, at most [`MAX_APPLE_RESULTS`] tracks. `query_id` is the id of the `appleSearch` message.
    AppleSearchResults {
        query_id: u32,
        tracks: Vec<banana_core::track::TrackMeta>,
    },
    /// The cover of one result of an earlier `appleSearchResults`, sent after it, one message per cover. `query_id` is the
    /// id of the `appleSearch` message, `id` the catalog id of the track, and `art_url` its local art route path
    /// (`/art/<32 hex>.jpg|png`, never a remote URL). A result with no cover gets no message.
    AppleSearchArt {
        query_id: u32,
        id: String,
        art_url: String,
    },
    /// The page of one Apple Music artist, the answer to `appleArtist`. `request` is the id of the `appleArtist` message.
    /// At most [`MAX_APPLE_ARTIST_SONGS`] songs (top songs, each a catalog track the page may queue) and
    /// [`MAX_APPLE_ARTIST_ALBUMS`] albums. Pictures follow in `appleArtistArt` messages.
    AppleArtistPage {
        request: u32,
        artist: banana_core::ids::CatalogId,
        name: banana_core::track::PlainText,
        songs: Vec<banana_core::track::TrackMeta>,
        albums: Vec<AppleAlbum>,
    },
    /// A picture on an artist page, sent after it, one message each: the artist's, one album's or one song's. `id` is the
    /// catalog id of that artist, album or song; `art_url` is a local art route path, never a remote URL.
    AppleArtistArt {
        request: u32,
        kind: ArtistArtKind,
        id: banana_core::ids::CatalogId,
        art_url: String,
    },
    /// An `appleArtist` that gave no page: `request` is always the id of that message.
    AppleArtistFailed {
        request: u32,
        code: AppleArtistFailure,
    },
    /// The artist of some songs the page already has, so it can link their names: at most
    /// [`MAX_APPLE_RESULTS`] songs per message. Sent after search results.
    AppleTrackArtists {
        tracks: Vec<AppleTrackArtist>,
    },
    /// An `appleSearch` that got no results: `query_id` is always the id of the `appleSearch` message it answers. Bounds
    /// and permission refusals stay on the normal `error` path.
    AppleSearchFailed {
        query_id: u32,
        code: AppleSearchFailure,
    },
}

/// Why an Apple Music search failed. A closed subset of [`IpcError`], with the same wire names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AppleSearchFailure {
    /// Apple Music is not connected, or the helper could not take the search now.
    AppleUnavailable,
    /// The helper has too many requests waiting. The page may ask again.
    AppleBusy,
}

/// The most tracks one `appleSearchResults` message carries.
pub const MAX_APPLE_RESULTS: usize = 25;
/// The most songs and albums one `appleArtistPage` message carries.
pub const MAX_APPLE_ARTIST_SONGS: usize = 20;
pub const MAX_APPLE_ARTIST_ALBUMS: usize = 24;
/// The longest Apple catalog id the page may name, in bytes.
pub const MAX_APPLE_ID_BYTES: usize = 64;

/// Why an artist page could not be given. Wire names as in [`IpcError`], plus `notFound`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AppleArtistFailure {
    /// Apple Music is not connected, or the helper could not take the request now.
    AppleUnavailable,
    /// The helper has too many requests waiting. The page may ask again.
    AppleBusy,
    /// Apple has no such artist in this storefront.
    NotFound,
    /// The host no longer holds this artist: it was forgotten after the cap or with a sign out. Searching for a song of the
    /// artist names it again.
    NotListed,
}

/// What a picture on an artist page is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ArtistArtKind {
    Artist,
    Album,
    Song,
}

/// One album on an artist page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppleAlbum {
    pub id: banana_core::ids::CatalogId,
    pub name: banana_core::track::PlainText,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub year: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track_count: Option<u16>,
}

/// The artist of one song.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AppleTrackArtist {
    /// The catalog id of the song.
    pub id: banana_core::ids::CatalogId,
    /// The catalog id of its first artist.
    pub artist: banana_core::ids::CatalogId,
}

impl fmt::Debug for RawEnvelope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RawEnvelope")
            .field("v", &self.v)
            .field("id", &self.id)
            .field("sender", &self.sender)
            .field("op", &self.op)
            .finish_non_exhaustive()
    }
}

pub fn allowed(sender: Sender, op: OpName) -> bool {
    use OpName::*;
    match sender {
        Sender::Ui => matches!(
            op,
            Search
                | PlayNext
                | AddSoundCloudLink
                | PlayNow
                | StartCollection
                | ResolveKeepQueue
                | Move
                | Remove
                | Jump
                | Next
                | Previous
                | TogglePlay
                | SeekPreview
                | SeekCommit
                | SeekCancel
                | SetShuffle
                | SetRepeat
                | Undo
                | RetryEntry
                | SkipUnavailable
                | SetVolume
                | SignOut
                | RequestDiagnostics
                | RequestLibrary
                | RequestSettings
                | SetSetting
                | AddFolder
                | RemoveFolder
                | Rescan
                | ClearArtCache
                | AppleSignIn
                | AppleSignOut
                | AppleRetry
                | AppleSearch
                | AppleArtist
        ),
        Sender::Player => matches!(op, PlayerReport | Authorized | AuthFailed),
        Sender::Shell => matches!(op, Activate | WindowClosed | Quit | TrayAction),
    }
}

pub fn decode(frame: &[u8], channel: Sender) -> Result<(u32, Inbound), IpcError> {
    let (prefix, body) = frame.split_at_checked(4).ok_or(IpcError::Malformed)?;
    let length = u32::from_le_bytes(prefix.try_into().map_err(|_| IpcError::Malformed)?) as usize;
    if length > MAX_FRAME_BYTES {
        return Err(IpcError::TooLarge);
    }
    if length != body.len() {
        return Err(IpcError::Malformed);
    }
    let env: RawEnvelope = serde_json::from_slice(body).map_err(|error| {
        if error.is_data() && serde_json::from_slice::<serde::de::IgnoredAny>(body).is_ok() {
            IpcError::Schema
        } else {
            IpcError::Malformed
        }
    })?;
    if env.v != PROTOCOL_VERSION {
        return Err(IpcError::Version);
    }
    if env.sender != channel {
        return Err(IpcError::SenderMismatch);
    }
    if !allowed(channel, env.op) {
        return Err(IpcError::NotAllowed);
    }
    parse_payload(env.op, env.payload).map(|message| (env.id, message))
}

fn parse<T: DeserializeOwned>(value: Value) -> Result<T, IpcError> {
    serde_json::from_value(value).map_err(|_| IpcError::Schema)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SearchPayload {
    query: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SoundCloudLinkPayload {
    permalink: banana_core::soundcloud::Permalink,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AuthorizedPayload {
    music_user_token: Secret,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AuthFailedPayload {
    reason: AuthFailure,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TrayPayload {
    action: TrayActionWire,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct CollectionPayload {
    source: StrictSource,
    start_at: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct StrictSource {
    kind: banana_core::track::SourceKind,
    id: banana_core::ids::SourceId,
    title: banana_core::track::PlainText,
}

impl From<StrictSource> for banana_core::track::SourceRef {
    fn from(source: StrictSource) -> Self {
        Self {
            kind: source.kind,
            id: source.id,
            title: source.title,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SettingPayload {
    key: SettingKey,
    value: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EmptyPayload {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RemoveFolderPayload {
    index: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AppleSignInPayload {
    click: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AppleArtistPayload {
    artist: String,
}

/// An Apple catalog id that is safe in a request path: letters, digits, `.`, `_` and `-`, with at least one letter or digit,
/// no `..`, at most [`MAX_APPLE_ID_BYTES`].
fn is_apple_path_id(s: &str) -> bool {
    (1..=MAX_APPLE_ID_BYTES).contains(&s.len())
        && !s.contains("..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        && s.bytes().any(|b| b.is_ascii_alphanumeric())
}

fn parse_payload(op: OpName, payload: Value) -> Result<Inbound, IpcError> {
    use OpName::*;
    Ok(match op {
        AddSoundCloudLink => {
            let SoundCloudLinkPayload { permalink } = parse(payload)?;
            Inbound::AddSoundCloudLink(permalink)
        }
        Search | AppleSearch => {
            let SearchPayload { query } = parse(payload)?;
            if query.len() > MAX_QUERY_BYTES {
                return Err(IpcError::Bounds);
            }
            if op == AppleSearch {
                Inbound::AppleSearch { query }
            } else {
                Inbound::Search { query }
            }
        }
        AppleSignIn => {
            let AppleSignInPayload { click } = parse(payload)?;
            Inbound::AppleSignIn { click }
        }
        AppleArtist => {
            let AppleArtistPayload { artist } = parse(payload)?;
            if !is_apple_path_id(&artist) {
                return Err(IpcError::Bounds);
            }
            let artist = banana_core::ids::CatalogId::new(artist).map_err(|_| IpcError::Bounds)?;
            Inbound::AppleArtist { artist }
        }
        AppleSignOut | AppleRetry => {
            match payload {
                Value::Object(fields) if fields.is_empty() => {}
                _ => return Err(IpcError::Schema),
            }
            if op == AppleSignOut {
                Inbound::AppleSignOut
            } else {
                Inbound::AppleRetry
            }
        }
        Authorized => {
            let AuthorizedPayload { music_user_token } = parse(payload)?;
            let token = music_user_token.expose_secret();
            if token.is_empty() || token.len() > 4096 || token.chars().any(char::is_whitespace) {
                return Err(IpcError::Bounds);
            }
            Inbound::Authorized { music_user_token }
        }
        AuthFailed => {
            let AuthFailedPayload { reason } = parse(payload)?;
            Inbound::AuthFailed { reason }
        }
        PlayerReport => Inbound::PlayerReport(parse_report(payload)?),
        StartCollection => {
            let CollectionPayload { source, start_at } = parse(payload)?;
            // The relay hands this request to the catalog client to populate tracks.
            Inbound::Command(Command::StartCollection {
                source: source.into(),
                tracks: Vec::new(),
                start_at,
            })
        }
        TrayAction => {
            let TrayPayload { action } = parse(payload)?;
            Inbound::TrayAction(action)
        }
        RequestLibrary => {
            match payload {
                Value::Null => {}
                Value::Object(fields) if fields.is_empty() => {}
                _ => return Err(IpcError::Schema),
            }
            Inbound::RequestLibrary
        }
        RequestSettings => {
            match payload {
                Value::Null => {}
                Value::Object(fields) if fields.is_empty() => {}
                _ => return Err(IpcError::Schema),
            }
            Inbound::RequestSettings
        }
        SetSetting => {
            let SettingPayload { key, value } = parse(payload)?;
            Inbound::SetSetting { key, value }
        }
        AddFolder | Rescan | ClearArtCache => {
            match payload {
                Value::Object(fields) if fields.is_empty() => {}
                _ => return Err(IpcError::Schema),
            }
            match op {
                AddFolder => Inbound::AddFolder,
                Rescan => Inbound::Rescan,
                ClearArtCache => Inbound::ClearArtCache,
                _ => unreachable!(),
            }
        }
        RemoveFolder => {
            let RemoveFolderPayload { index } = parse(payload)?;
            if index >= 16 {
                return Err(IpcError::Bounds);
            }
            Inbound::RemoveFolder { index: index as u8 }
        }
        SignOut | RequestDiagnostics | Activate | WindowClosed | Quit => {
            if !payload.is_null() {
                parse::<EmptyPayload>(payload)?;
            }
            match op {
                SignOut => Inbound::SignOut,
                RequestDiagnostics => Inbound::RequestDiagnostics,
                Activate => Inbound::Activate,
                WindowClosed => Inbound::WindowClosed,
                Quit => Inbound::Quit,
                _ => unreachable!(),
            }
        }
        _ => Inbound::Command(parse_command(op, payload)?),
    })
}

fn parse_report(payload: Value) -> Result<banana_core::player::PlayerReport, IpcError> {
    if matches!(
        payload.get("type").and_then(Value::as_str),
        Some("ready" | "engineRestarted")
    ) && payload.as_object().is_some_and(|object| object.len() != 1)
    {
        return Err(IpcError::Schema);
    }
    let report = parse(payload)?;
    if matches!(
        report,
        banana_core::player::PlayerReport::Duration { .. }
            | banana_core::player::PlayerReport::Sound { .. }
    ) {
        return Err(IpcError::NotAllowed);
    }
    Ok(report)
}

fn parse_command(op: OpName, payload: Value) -> Result<Command, IpcError> {
    let mut payload = match payload {
        Value::Object(object) => object,
        Value::Null => serde_json::Map::new(),
        _ => return Err(IpcError::Schema),
    };
    // An internally tagged unit variant can ignore extra fields, so check its
    // empty payload separately before adding the trusted tag.
    if matches!(
        op,
        OpName::Next | OpName::Previous | OpName::TogglePlay | OpName::SeekCancel
    ) && !payload.is_empty()
    {
        return Err(IpcError::Schema);
    }
    if let Some(track) = payload.get("track").and_then(Value::as_object) {
        if track.keys().any(|key| {
            !matches!(
                key.as_str(),
                "identity" | "libraryId" | "title" | "artist" | "album" | "durationMs"
            )
        }) {
            return Err(IpcError::Schema);
        }
    }
    if let Some(source) = payload
        .get("origin")
        .and_then(|origin| origin.pointer("/source/source"))
    {
        parse::<StrictSource>(source.clone())?;
    }
    if payload
        .insert("type".to_owned(), Value::String(wire_name(&op)))
        .is_some()
    {
        return Err(IpcError::Schema);
    }
    if op == OpName::SetVolume
        && payload
            .get("percent")
            .and_then(Value::as_u64)
            .is_some_and(|percent| percent > 100)
    {
        return Err(IpcError::Bounds);
    }
    parse(Value::Object(payload))
}

fn wire_name(value: &impl Serialize) -> String {
    match serde_json::to_value(value).expect("protocol enum serializes") {
        Value::String(name) => name,
        _ => unreachable!("protocol enum is a string"),
    }
}

pub fn log_line(env: &RawEnvelope, bytes: usize) -> String {
    format!(
        "v{} id={} sender={} op={} bytes={}",
        env.v,
        env.id,
        wire_name(&env.sender),
        wire_name(&env.op),
        bytes
    )
}

fn frame(body: &[u8]) -> Result<Vec<u8>, IpcError> {
    if body.len() > MAX_FRAME_BYTES {
        return Err(IpcError::TooLarge);
    }
    let mut result = Vec::with_capacity(4 + body.len());
    result.extend_from_slice(&(body.len() as u32).to_le_bytes());
    result.extend_from_slice(body);
    Ok(result)
}

pub fn encode(msg: &Outbound) -> Result<Vec<u8>, IpcError> {
    let body = serde_json::to_vec(msg).map_err(|_| IpcError::Schema)?;
    frame(&body)
}

/// The returned frame contains a credential and belongs on the Player channel.
pub fn encode_player_configure(developer_token: &Secret) -> Result<Vec<u8>, IpcError> {
    use zeroize::Zeroize;

    const PREFIX: &[u8] = br#"{"op":"configure","payload":{"developerToken":"#;
    const SUFFIX: &[u8] = b"}}";

    let token = developer_token.expose_secret();
    // JSON string escaping expands each input byte to at most `\u00XX`
    // (6 bytes), so this capacity covers prefix, escaped token and suffix
    // without reallocating and leaving token fragments in a freed buffer.
    let capacity = PREFIX.len() + token.len().saturating_mul(6) + SUFFIX.len();
    let mut body = Vec::with_capacity(capacity);
    body.extend_from_slice(PREFIX);
    serde_json::to_writer(&mut body, token).expect("strings serialize to memory");
    body.extend_from_slice(SUFFIX);
    let result = frame(&body);
    body.zeroize();
    result
}

#[cfg(test)]
mod tests;
