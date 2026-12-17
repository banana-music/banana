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
        }
    }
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

fn parse_payload(op: OpName, payload: Value) -> Result<Inbound, IpcError> {
    use OpName::*;
    Ok(match op {
        AddSoundCloudLink => {
            let SoundCloudLinkPayload { permalink } = parse(payload)?;
            Inbound::AddSoundCloudLink(permalink)
        }
        Search => {
            let SearchPayload { query } = parse(payload)?;
            if query.len() > MAX_QUERY_BYTES {
                return Err(IpcError::Bounds);
            }
            Inbound::Search { query }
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
