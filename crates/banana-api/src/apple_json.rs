//! Strict, bounded parser for the Apple Music API responses Banana reads through the helper: song search, songs by id and
//! the account storefront.
//!
//! The input is JSON an outside service produced, so nothing in it is trusted:
//!
//! * the shape is checked field by field; a wrong type is an error or a rejected item, never a guess, and unknown fields are
//!   ignored (Apple adds fields without notice);
//! * the number of items, the length of every text field and the size of a raw response are capped;
//! * every text goes through [`PlainText::sanitize`] after bidirectional and line separator characters are removed, which
//!   `sanitize` alone keeps;
//! * every identity is built with [`TrackIdentity::from_apple`] from an id that is safe to put in a request path and in a
//!   `setQueue` command;
//! * an item without `playParams` is counted as unplayable and is never turned into a track;
//! * artwork is only ever a validated `https` template on `*.mzstatic.com`; anything else is dropped and the item keeps no art.
//!
//! Only synthetic fixtures exist so far.

use banana_core::ids::{CatalogId, StorefrontId, TrackIdentity};
use banana_core::track::{PlainText, TrackMeta};
use serde_json::{Map, Value};

/// Most song resources one response may carry. Apple pages search at 25 and `ids` lookups at 300; the helper's request limit
/// keeps the real number below this.
pub const MAX_ITEMS: usize = 100;
/// Longest text field (title, artist, album) accepted, in bytes, before sanitising. A longer one is hostile or broken: the
/// item is rejected, not trimmed.
pub const MAX_TEXT_INPUT_BYTES: usize = 2048;
/// Longest catalog id accepted, in bytes. The helper's own limit for a song id.
pub const MAX_CATALOG_ID_BYTES: usize = 64;
/// Longest song accepted, in milliseconds (24 hours).
pub const MAX_DURATION_MS: u64 = 86_400_000;
/// Largest raw response the `*_str` entry points read. The helper never sends an event line above this size.
pub const MAX_RESPONSE_BYTES: usize = 256 * 1024;
/// Longest artwork URL or template accepted, in bytes.
pub const MAX_ARTWORK_URL_BYTES: usize = 512;
/// Longest `next` link read, in bytes, to find its offset. Apple echoes the request's query in it with every byte of the search
/// term percent-encoded, so a 256 byte term makes a link of about 820 bytes. The link itself is never kept, only its offset.
pub const MAX_NEXT_LINK_BYTES: usize = 1024;
/// Largest edge, in pixels, [`ArtworkTemplate::resolve`] fills in.
pub const MAX_ARTWORK_EDGE: u16 = 4096;

/// Why a response was refused as a whole. The text carries no payload value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AppleJsonError {
    #[error("response is not valid JSON")]
    Json,
    #[error("response is larger than allowed")]
    TooLarge,
    #[error("response is not a JSON object")]
    NotAnObject,
    #[error("response does not have the expected shape")]
    WrongShape,
    #[error("response has more items than allowed")]
    TooManyItems,
    #[error("storefront is missing or not a two letter code")]
    BadStorefront,
}

impl From<AppleJsonError> for crate::ApiError {
    fn from(_: AppleJsonError) -> Self {
        Self::Decode
    }
}

/// A validated artwork URL template, for example `https://is1-ssl.mzstatic.com/image/thumb/x/{w}x{h}bb.jpg`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtworkTemplate(String);

impl ArtworkTemplate {
    /// `https`, no user info and no port, a host under `mzstatic.com`, no control or white space characters, at most
    /// [`MAX_ARTWORK_URL_BYTES`], and only the placeholders `{w}`, `{h}`, `{c}` and `{f}`.
    pub fn parse(text: &str) -> Option<Self> {
        if text.len() > MAX_ARTWORK_URL_BYTES
            || text.chars().any(|c| c.is_control() || c.is_whitespace())
        {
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
        let host_ok = host
            .strip_suffix(".mzstatic.com")
            .is_some_and(|prefix| prefix.split('.').all(label_ok));
        if !host_ok {
            return None;
        }
        let mut tail = &rest[authority_end..];
        while let Some(open) = tail.find(['{', '}']) {
            let token = tail[open..].get(..3)?;
            if !matches!(token, "{w}" | "{h}" | "{c}" | "{f}") {
                return None;
            }
            tail = &tail[open + 3..];
        }
        Some(Self(text.to_owned()))
    }

    /// The template as Apple sent it.
    pub fn as_template(&self) -> &str {
        &self.0
    }

    /// A concrete URL for a square image of `edge` pixels (1 to [`MAX_ARTWORK_EDGE`]): `{w}` and `{h}` become the edge, `{c}`
    /// becomes `bb` and `{f}` becomes `jpg`. `None` for an edge out of range or a result over the length limit.
    pub fn resolve(&self, edge: u16) -> Option<String> {
        if edge == 0 || edge > MAX_ARTWORK_EDGE {
            return None;
        }
        let edge = edge.to_string();
        let url = self
            .0
            .replace("{w}", &edge)
            .replace("{h}", &edge)
            .replace("{c}", "bb")
            .replace("{f}", "jpg");
        (url.len() <= MAX_ARTWORK_URL_BYTES).then_some(url)
    }
}

/// One playable catalog song.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppleSong {
    /// Always `TrackIdentity::Catalog`, with the same id the helper accepts in `setQueue`.
    pub track: TrackMeta,
    pub artwork: Option<ArtworkTemplate>,
}

/// The songs of one response, in Apple's order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SongList {
    pub songs: Vec<AppleSong>,
    /// Items without `playParams`: Apple lists them but cannot play them. They are never turned into tracks.
    pub unplayable: usize,
    /// Items that were not usable songs (wrong type, missing or oversized fields). Kept out of `songs`.
    pub malformed: usize,
    /// The offset of the next page, when Apple sent a `next` link that is a read path the helper accepts (plain segments, no
    /// `..`, a storefront or `me` root) with exactly one numeric `offset`, in a link of at most [`MAX_NEXT_LINK_BYTES`]. Any
    /// other link is dropped, not an error. The link itself is not kept: it could name a path the helper must never be asked
    /// for, and the helper takes no query string. The next request is the caller's own (same endpoint, same term, this offset).
    pub next_offset: Option<u32>,
}

/// `GET /v1/catalog/{storefront}/search?types=songs`.
pub fn parse_search_songs(value: &Value) -> Result<SongList, AppleJsonError> {
    let root = value.as_object().ok_or(AppleJsonError::NotAnObject)?;
    let results = root
        .get("results")
        .and_then(Value::as_object)
        .ok_or(AppleJsonError::WrongShape)?;
    match results.get("songs") {
        // Apple leaves the bucket out when nothing matched.
        None => Ok(SongList {
            songs: Vec::new(),
            unplayable: 0,
            malformed: 0,
            next_offset: None,
        }),
        Some(Value::Object(bucket)) => song_list(bucket),
        Some(_) => Err(AppleJsonError::WrongShape),
    }
}

/// `GET /v1/catalog/{storefront}/songs/{id}` and `GET /v1/catalog/{storefront}/songs?ids=...`.
pub fn parse_songs(value: &Value) -> Result<SongList, AppleJsonError> {
    let root = value.as_object().ok_or(AppleJsonError::NotAnObject)?;
    song_list(root)
}

/// `GET /v1/me/storefront`: the account's storefront, a two letter lowercase code.
pub fn parse_storefront(value: &Value) -> Result<StorefrontId, AppleJsonError> {
    let root = value.as_object().ok_or(AppleJsonError::NotAnObject)?;
    let data = root
        .get("data")
        .and_then(Value::as_array)
        .ok_or(AppleJsonError::WrongShape)?;
    let first = data
        .first()
        .and_then(Value::as_object)
        .ok_or(AppleJsonError::BadStorefront)?;
    if first.get("type").and_then(Value::as_str) != Some("storefronts") {
        return Err(AppleJsonError::BadStorefront);
    }
    let code = first
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| is_storefront_code(s))
        .ok_or(AppleJsonError::BadStorefront)?;
    StorefrontId::new(code).map_err(|_| AppleJsonError::BadStorefront)
}

/// `GET /v1/me/library/songs`: the account fingerprint of the listener's library, from the library ids of its first songs
/// in API order (see [`crate::library_fingerprint_of`]). `None` for an empty library. An item that is not a library song
/// with a plain id refuses the whole answer: a fingerprint over part of the list could match another account.
pub fn parse_library_fingerprint(value: &Value) -> Result<Option<String>, AppleJsonError> {
    let root = value.as_object().ok_or(AppleJsonError::NotAnObject)?;
    let data = root
        .get("data")
        .and_then(Value::as_array)
        .ok_or(AppleJsonError::WrongShape)?;
    if data.len() > MAX_ITEMS {
        return Err(AppleJsonError::TooLarge);
    }
    let mut ids = Vec::with_capacity(data.len());
    for item in data.iter().take(crate::FINGERPRINT_SONGS) {
        let item = item.as_object().ok_or(AppleJsonError::WrongShape)?;
        let id = item
            .get("id")
            .and_then(Value::as_str)
            .filter(|_| item.get("type").and_then(Value::as_str) == Some("library-songs"))
            .filter(|id| banana_core::ids::LibraryId::new(*id).is_ok() && is_path_segment(id))
            .ok_or(AppleJsonError::WrongShape)?;
        ids.push(id);
    }
    Ok(crate::library_fingerprint_of(ids))
}

/// [`parse_search_songs`] for raw text, with the size limit applied first.
pub fn parse_search_songs_str(text: &str) -> Result<SongList, AppleJsonError> {
    parse_search_songs(&decode(text)?)
}

/// [`parse_songs`] for raw text, with the size limit applied first.
pub fn parse_songs_str(text: &str) -> Result<SongList, AppleJsonError> {
    parse_songs(&decode(text)?)
}

/// [`parse_storefront`] for raw text, with the size limit applied first.
pub fn parse_storefront_str(text: &str) -> Result<StorefrontId, AppleJsonError> {
    parse_storefront(&decode(text)?)
}

/// Two lowercase ASCII letters, the only storefront form a helper request path accepts.
pub fn is_storefront_code(s: &str) -> bool {
    s.len() == 2 && s.bytes().all(|b| b.is_ascii_lowercase())
}

/// A song id that is safe in a request path and in `setQueue`: 1 to [`MAX_CATALOG_ID_BYTES`] of letters, digits, `.`, `_`
/// and `-`, no `..`, and at least one letter or digit, so it can never be `.` or `-` (a `.` segment folds a path into its
/// parent).
pub fn is_catalog_song_id(s: &str) -> bool {
    (1..=MAX_CATALOG_ID_BYTES).contains(&s.len()) && !s.contains("..") && is_path_segment(s)
}

/// One plain path segment: letters, digits, `.`, `_` and `-`, with at least one letter or digit.
fn is_path_segment(seg: &str) -> bool {
    seg.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        && seg.bytes().any(|b| b.is_ascii_alphanumeric())
}

/// A read path the helper accepts, as `/v1/me...` or `/v1/catalog/<two lowercase letters>/...`: at most 256 bytes, plain
/// segments only, no `..`, no query. The same rules as the helper's own request check, plus a letter or digit in every segment.
fn is_read_path(p: &str) -> bool {
    if p.len() > 256 || p.contains("..") {
        return false;
    }
    let Some(rest) = p.strip_prefix("/v1/") else {
        return false;
    };
    let tail = if let Some(r) = rest.strip_prefix("me") {
        r
    } else if let Some(r) = rest.strip_prefix("catalog/") {
        match r.get(..2) {
            Some(code) if is_storefront_code(code) => &r[2..],
            _ => return false,
        }
    } else {
        return false;
    };
    (tail.is_empty() || tail.starts_with('/')) && tail.split('/').skip(1).all(is_path_segment)
}

/// The `offset` of an Apple `next` link, or `None` when the link is not a read path the helper accepts followed by a query with
/// exactly one `offset` that is 1 to 9 digits.
fn next_offset(next: &str) -> Option<u32> {
    if next.len() > MAX_NEXT_LINK_BYTES {
        return None;
    }
    let (path, query) = next.split_once('?')?;
    if !is_read_path(path) {
        return None;
    }
    let mut offsets = query
        .split('&')
        .filter_map(|pair| pair.strip_prefix("offset="));
    let value = offsets.next()?;
    if offsets.next().is_some()
        || !(1..=9).contains(&value.len())
        || !value.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    value.parse().ok()
}

fn decode(text: &str) -> Result<Value, AppleJsonError> {
    if text.len() > MAX_RESPONSE_BYTES {
        return Err(AppleJsonError::TooLarge);
    }
    serde_json::from_str(text).map_err(|_| AppleJsonError::Json)
}

fn song_list(container: &Map<String, Value>) -> Result<SongList, AppleJsonError> {
    let data = container
        .get("data")
        .and_then(Value::as_array)
        .ok_or(AppleJsonError::WrongShape)?;
    if data.len() > MAX_ITEMS {
        return Err(AppleJsonError::TooManyItems);
    }
    let mut list = SongList {
        songs: Vec::new(),
        unplayable: 0,
        malformed: 0,
        next_offset: None,
    };
    for item in data {
        match song(item) {
            Item::Playable(song) => list.songs.push(song),
            Item::Unplayable => list.unplayable += 1,
            Item::Malformed => list.malformed += 1,
        }
    }
    list.next_offset = container
        .get("next")
        .and_then(Value::as_str)
        .and_then(next_offset);
    Ok(list)
}

enum Item {
    Playable(AppleSong),
    Unplayable,
    Malformed,
}

/// A field that may be missing: absent or `null` is `Absent`, the wrong type or an oversized string is `Bad`.
enum Field<T> {
    Absent,
    Bad,
    Value(T),
}

fn text_field<'a>(obj: &'a Map<String, Value>, key: &str) -> Field<&'a str> {
    match obj.get(key) {
        None | Some(Value::Null) => Field::Absent,
        Some(Value::String(s)) if s.len() <= MAX_TEXT_INPUT_BYTES => Field::Value(s),
        Some(_) => Field::Bad,
    }
}

/// Removes what `PlainText::sanitize` leaves: bidirectional marks, embeds, overrides and isolates (a title that flips the text
/// after it), the line and paragraph separators, and the byte order mark.
fn is_spoofing(c: char) -> bool {
    matches!(
        c,
        '\u{061C}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{FEFF}'
    )
}

/// The display form of an untrusted text.
pub fn clean_text(s: &str) -> PlainText {
    let kept: String = s.chars().filter(|c| !is_spoofing(*c)).collect();
    PlainText::sanitize(&kept)
}

fn song(item: &Value) -> Item {
    let Some(obj) = item.as_object() else {
        return Item::Malformed;
    };
    if obj.get("type").and_then(Value::as_str) != Some("songs") {
        return Item::Malformed;
    }
    let Some(id) = obj
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| is_catalog_song_id(s))
    else {
        return Item::Malformed;
    };
    let Some(attrs) = obj.get("attributes").and_then(Value::as_object) else {
        return Item::Malformed;
    };
    match attrs.get("playParams") {
        None | Some(Value::Null) => return Item::Unplayable,
        Some(Value::Object(params)) => {
            if !play_params_match(params, id) {
                return Item::Malformed;
            }
        }
        Some(_) => return Item::Malformed,
    }
    let title = match text_field(attrs, "name") {
        Field::Value(s) => clean_text(s),
        _ => return Item::Malformed,
    };
    let artist = match text_field(attrs, "artistName") {
        Field::Value(s) => clean_text(s),
        _ => return Item::Malformed,
    };
    if title.as_str().is_empty() || artist.as_str().is_empty() {
        return Item::Malformed;
    }
    let album = match text_field(attrs, "albumName") {
        Field::Absent => None,
        Field::Value(s) => Some(clean_text(s)).filter(|t| !t.as_str().is_empty()),
        Field::Bad => return Item::Malformed,
    };
    let duration_ms = match attrs.get("durationInMillis") {
        None | Some(Value::Null) => None,
        Some(Value::Number(n)) => match n.as_u64().filter(|ms| *ms <= MAX_DURATION_MS) {
            Some(ms) => u32::try_from(ms).ok(),
            None => return Item::Malformed,
        },
        Some(_) => return Item::Malformed,
    };
    let Ok(catalog_id) = CatalogId::new(id) else {
        return Item::Malformed;
    };
    let Some(identity) = TrackIdentity::from_apple(Some(catalog_id), None) else {
        return Item::Malformed;
    };
    // Art is cosmetic: a missing or unusable one never costs the song.
    let artwork = attrs
        .get("artwork")
        .and_then(Value::as_object)
        .and_then(|a| a.get("url"))
        .and_then(Value::as_str)
        .and_then(ArtworkTemplate::parse);
    Item::Playable(AppleSong {
        track: TrackMeta {
            identity,
            library_id: None,
            title,
            artist,
            album,
            duration_ms,
        },
        artwork,
    })
}

/// A catalog song's `playParams` names the same id as the resource and is not a library item: the id that plays is the id that
/// was listed.
fn play_params_match(params: &Map<String, Value>, id: &str) -> bool {
    params.get("id").and_then(Value::as_str) == Some(id)
        && params
            .get("kind")
            .is_none_or(|k| k.as_str() == Some("song"))
        && params
            .get("isLibrary")
            .is_none_or(|l| l.as_bool() == Some(false))
}
