//! Typed browse pages: catalog cards, mixed items, track pages and next-page offsets.

use super::*;

/// One catalog album card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Album {
    pub id: SourceId,
    pub title: PlainText,
    pub artist: Option<PlainText>,
    pub artwork: Option<ArtworkTemplate>,
    pub track_count: Option<u32>,
    /// The release year, from `releaseDate`, when Apple sent a usable one.
    pub year: Option<u16>,
}

/// One catalog playlist card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Playlist {
    pub id: SourceId,
    pub title: PlainText,
    pub curator: Option<PlainText>,
    pub artwork: Option<ArtworkTemplate>,
    pub track_count: Option<u32>,
    /// Apple's own description of a mix made for the listener (`playlistType` `personal-mix`), as plain text.
    pub mix_line: Option<PlainText>,
}

/// One station that hands out songs one after the other. A live station is a stream, not songs, and is never one of these.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Station {
    pub id: SourceId,
    pub title: PlainText,
    pub artwork: Option<ArtworkTemplate>,
}

/// One typed resource in a mixed Apple page, in Apple's order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BrowseItem {
    Song(AppleSong),
    LibrarySong(LibrarySong),
    Album(Album),
    LibraryAlbum(LibraryAlbum),
    Playlist(Playlist),
    LibraryPlaylist(LibraryPlaylist),
    Station(Station),
}

/// One typed track in a track page, in Apple's order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BrowseTrack {
    Catalog(AppleSong),
    Library(LibrarySong),
}

/// A mixed page: recommendation contents, recently played containers, heavy rotation or recently added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowsePage {
    pub items: Vec<BrowseItem>,
    /// Catalog songs without usable play parameters. They are never turned into tracks.
    pub unplayable: usize,
    /// Well-formed resources of a type these views do not render (live stations, music videos, artists, curators, ...).
    pub unsupported: usize,
    /// Items with a wrong shape, id, required field or oversized text.
    pub malformed: usize,
    /// A same-route Apple `next` offset greater than the requested offset, or `None`.
    pub next_offset: Option<u32>,
}

/// A page of tracks: recent tracks, library or catalog playlist/album tracks and charts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackPage {
    pub tracks: Vec<BrowseTrack>,
    pub unplayable: usize,
    pub unsupported: usize,
    pub malformed: usize,
    pub next_offset: Option<u32>,
    /// Apple's own count of the whole list. Read for the Favorite Songs only.
    pub total: Option<u32>,
}

#[expect(
    clippy::large_enum_variant,
    reason = "a parse result lives only until its item is pushed to the bounded page; boxing every item buys nothing"
)]
pub(super) enum ParsedItem {
    Item(BrowseItem),
    Unplayable,
    Unsupported,
    Malformed,
}

pub(super) fn album_from(obj: &Map<String, Value>) -> Option<Album> {
    let id = obj
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| is_apple_resource_id(s))?;
    let id = SourceId::new(id).ok()?;
    let attrs = obj.get("attributes").and_then(Value::as_object)?;
    let title = clean_required(attrs, "name")?;
    let artist = clean_optional(attrs, "artistName").ok()?;
    let track_count = optional_count(attrs, "trackCount").ok()?;
    Some(Album {
        id,
        title,
        artist,
        artwork: artwork_of(attrs),
        track_count,
        year: release_of(attrs).0,
    })
}

pub(super) fn playlist_from(obj: &Map<String, Value>) -> Option<Playlist> {
    let id = obj
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| is_apple_resource_id(s))?;
    let id = SourceId::new(id).ok()?;
    let attrs = obj.get("attributes").and_then(Value::as_object)?;
    let title = clean_required(attrs, "name")?;
    let curator = clean_optional(attrs, "curatorName").ok()?;
    let track_count = optional_count(attrs, "trackCount").ok()?;
    Some(Playlist {
        id,
        title,
        curator,
        artwork: artwork_of(attrs),
        track_count,
        mix_line: mix_line_of(attrs),
    })
}

/// A `stations` resource. One that plays a stream, or does not say how it plays, is a type these views do not render.
fn station_item(obj: &Map<String, Value>) -> ParsedItem {
    let Some(attrs) = obj.get("attributes").and_then(Value::as_object) else {
        return ParsedItem::Malformed;
    };
    let format = attrs
        .get("playParams")
        .and_then(|params| params.get("format"))
        .and_then(Value::as_str);
    let live = attrs.get("isLive").and_then(Value::as_bool) == Some(true);
    let video = attrs.get("mediaKind").and_then(Value::as_str) == Some("video");
    if format != Some("tracks") || live || video {
        return ParsedItem::Unsupported;
    }
    let id = obj
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| is_station_id(s))
        .and_then(|s| SourceId::new(s).ok());
    match (id, clean_required(attrs, "name")) {
        (Some(id), Some(title)) => ParsedItem::Item(BrowseItem::Station(Station {
            id,
            title,
            artwork: artwork_of(attrs),
        })),
        _ => ParsedItem::Malformed,
    }
}

/// The description of a personal mix: `short`, else `standard`, as plain text. Any other playlist type, or
/// a description in another shape, gives `None` and never drops the playlist.
fn mix_line_of(attrs: &Map<String, Value>) -> Option<PlainText> {
    if attrs.get("playlistType").and_then(Value::as_str) != Some("personal-mix") {
        return None;
    }
    let description = attrs.get("description").and_then(Value::as_object)?;
    ["short", "standard"].into_iter().find_map(|key| {
        let Field::Value(raw) = text_field(description, key) else {
            return None;
        };
        let text = clean_text(crate::editorial_to_plain(raw).as_str());
        (!text.as_str().is_empty()).then_some(text)
    })
}

pub(super) fn browse_item(item: &Value) -> ParsedItem {
    let Some(obj) = item.as_object() else {
        return ParsedItem::Malformed;
    };
    let Some(kind) = obj.get("type").and_then(Value::as_str) else {
        return ParsedItem::Malformed;
    };
    match kind {
        "songs" => match song(item) {
            Item::Playable(song) => ParsedItem::Item(BrowseItem::Song(song)),
            Item::Unplayable => ParsedItem::Unplayable,
            Item::Malformed => ParsedItem::Malformed,
        },
        "library-songs" => library_song_from(obj).map_or(ParsedItem::Malformed, |s| {
            ParsedItem::Item(BrowseItem::LibrarySong(s))
        }),
        "albums" => album_from(obj).map_or(ParsedItem::Malformed, |a| {
            ParsedItem::Item(BrowseItem::Album(a))
        }),
        "library-albums" => library_album_from(obj).map_or(ParsedItem::Malformed, |a| {
            ParsedItem::Item(BrowseItem::LibraryAlbum(a))
        }),
        "playlists" => playlist_from(obj).map_or(ParsedItem::Malformed, |p| {
            ParsedItem::Item(BrowseItem::Playlist(p))
        }),
        "library-playlists" => library_playlist_from(obj).map_or(ParsedItem::Malformed, |p| {
            ParsedItem::Item(BrowseItem::LibraryPlaylist(p))
        }),
        "stations" => station_item(obj),
        _ => ParsedItem::Unsupported,
    }
}

pub(super) fn track_item(item: &Value) -> ParsedItem {
    let Some(obj) = item.as_object() else {
        return ParsedItem::Malformed;
    };
    let Some(kind) = obj.get("type").and_then(Value::as_str) else {
        return ParsedItem::Malformed;
    };
    match kind {
        "songs" => match song(item) {
            Item::Playable(song) => ParsedItem::Item(BrowseItem::Song(song)),
            Item::Unplayable => ParsedItem::Unplayable,
            Item::Malformed => ParsedItem::Malformed,
        },
        "library-songs" => library_song_from(obj).map_or(ParsedItem::Malformed, |s| {
            ParsedItem::Item(BrowseItem::LibrarySong(s))
        }),
        _ => ParsedItem::Unsupported,
    }
}

pub(super) fn typed_other(item: &Value) -> Option<&str> {
    item.as_object()?.get("type")?.as_str()
}

/// What the originating browse request asked for, so echoed filters in Apple's `next` link can be checked before the
/// offset is reused. A filter the link omits is accepted; the host rebuilds the request with its own filters.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct NextFilters<'a> {
    /// The requested page size, or `None` for a nested recommendation contents relationship with no host request.
    pub(super) limit: Option<u8>,
    pub(super) language: Option<&'a str>,
    /// Fixed `types` value for this shape, if it sends one.
    pub(super) types: Option<&'a str>,
    /// Fixed `chart` value for charts.
    pub(super) chart: Option<&'a str>,
    /// Requested chart genre, when this shape has an optional genre filter (`genre_filter` true for charts).
    pub(super) genre: Option<&'a str>,
    pub(super) genre_filter: bool,
    /// Library artists are read with `include=catalog`; an echoed `include` is accepted only then and must be catalog.
    pub(super) include_catalog: bool,
}

pub(super) fn hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Percent-decodes one menu query value. Invalid escape sequences or invalid UTF-8 reject the cursor.
pub(super) fn decode_query_value(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                let hi = hex_digit(*bytes.get(i + 1)?)?;
                let lo = hex_digit(*bytes.get(i + 2)?)?;
                out.push((hi << 4) | lo);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// Compares comma-separated `types` values as an order-independent set; empty tokens, duplicates and different sets
/// are refused.
pub(super) fn same_comma_set(actual: &str, expected: &str) -> bool {
    let mut actual: Vec<&str> = actual.split(',').collect();
    let mut expected: Vec<&str> = expected.split(',').collect();
    if actual.is_empty()
        || actual.len() != expected.len()
        || actual.iter().any(|token| token.is_empty())
    {
        return false;
    }
    actual.sort_unstable();
    expected.sort_unstable();
    actual == expected
}

/// True when an echoed query pair is one the originating request would send too. The key has already been allowed for
/// this shape and the decoded value must match the request's fixed or optional filter, limit or language.
pub(super) fn next_filter_matches(key: &str, raw_value: &str, filters: &NextFilters<'_>) -> bool {
    let Some(decoded) = decode_query_value(raw_value) else {
        return false;
    };
    match key {
        "types" => filters
            .types
            .is_some_and(|expected| same_comma_set(&decoded, expected)),
        "chart" => filters.chart == Some(decoded.as_str()),
        "genre" => filters.genre_filter && filters.genre == Some(decoded.as_str()),
        "limit" => {
            if decoded.is_empty()
                || decoded.len() > 10
                || !decoded.bytes().all(|b| b.is_ascii_digit())
            {
                return false;
            }
            let Ok(value) = decoded.parse::<u32>() else {
                return false;
            };
            match filters.limit {
                Some(expected) => value == u32::from(expected),
                // A nested recommendation contents link has no host-requested limit; accept a sane page size.
                None => (1..=1000).contains(&value),
            }
        }
        "l" => match filters.language {
            Some(expected) => decoded.eq_ignore_ascii_case(expected),
            // Without a requested language Apple may echo its default tag; it still has to be a valid one.
            None => is_language_tag(&decoded),
        },
        "include" => filters.include_catalog && decoded == "catalog",
        _ => false,
    }
}

/// The `offset` of a same-route Apple `next` link. The path must be exactly `expected_path`, every query key must be
/// `offset` or one of `allowed_extra`, no key may repeat, echoed filter values must agree with the originating request
/// (when present), and the offset must be 1 to 10 digits, greater than `current_offset` and at most
/// [`MAX_BROWSE_OFFSET`]. Anything else drops the cursor, never the page.
pub(super) fn browse_next_offset(
    next: &str,
    expected_path: &str,
    allowed_extra: &[&str],
    current_offset: u32,
    filters: &NextFilters<'_>,
) -> Option<u32> {
    if next.len() > MAX_NEXT_LINK_BYTES || next.chars().any(|c| !c.is_ascii_graphic()) {
        return None;
    }
    let (path, query) = next.split_once('?')?;
    if path != expected_path {
        return None;
    }
    let mut offset: Option<u32> = None;
    let mut seen: Vec<&str> = Vec::new();
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=')?;
        if value.is_empty() || !(key == "offset" || allowed_extra.contains(&key)) {
            return None;
        }
        if seen.contains(&key) {
            return None;
        }
        seen.push(key);
        if key == "offset" {
            if !(1..=10).contains(&value.len()) || !value.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            offset = Some(value.parse().ok()?);
        } else if !next_filter_matches(key, value, filters) {
            return None;
        }
    }
    let offset = offset?;
    (offset > current_offset && offset <= MAX_BROWSE_OFFSET).then_some(offset)
}

pub(super) fn page_next(
    root: &Map<String, Value>,
    expected_path: &str,
    allowed_extra: &[&str],
    current_offset: u32,
    filters: &NextFilters<'_>,
) -> Option<u32> {
    root.get("next").and_then(Value::as_str).and_then(|next| {
        browse_next_offset(next, expected_path, allowed_extra, current_offset, filters)
    })
}

pub(super) fn parse_browse_page(
    value: &Value,
    expected_path: &str,
    allowed_extra: &[&str],
    current_offset: u32,
    filters: &NextFilters<'_>,
) -> Result<BrowsePage, AppleJsonError> {
    let root = value.as_object().ok_or(AppleJsonError::NotAnObject)?;
    let data = root
        .get("data")
        .and_then(Value::as_array)
        .ok_or(AppleJsonError::WrongShape)?;
    if data.len() > MAX_ITEMS {
        return Err(AppleJsonError::TooManyItems);
    }
    let mut page = BrowsePage {
        items: Vec::new(),
        unplayable: 0,
        unsupported: 0,
        malformed: 0,
        next_offset: None,
    };
    for item in data {
        match browse_item(item) {
            ParsedItem::Item(parsed) => page.items.push(parsed),
            ParsedItem::Unplayable => page.unplayable += 1,
            ParsedItem::Unsupported => page.unsupported += 1,
            ParsedItem::Malformed => page.malformed += 1,
        }
    }
    page.next_offset = page_next(root, expected_path, allowed_extra, current_offset, filters);
    Ok(page)
}

pub(super) fn parse_track_page(
    value: &Value,
    expected_path: &str,
    allowed_extra: &[&str],
    current_offset: u32,
    filters: &NextFilters<'_>,
) -> Result<TrackPage, AppleJsonError> {
    let root = value.as_object().ok_or(AppleJsonError::NotAnObject)?;
    let data = root
        .get("data")
        .and_then(Value::as_array)
        .ok_or(AppleJsonError::WrongShape)?;
    if data.len() > MAX_ITEMS {
        return Err(AppleJsonError::TooManyItems);
    }
    let mut page = TrackPage {
        tracks: Vec::new(),
        unplayable: 0,
        unsupported: 0,
        malformed: 0,
        next_offset: None,
        total: None,
    };
    for item in data {
        match track_item(item) {
            ParsedItem::Item(BrowseItem::Song(song)) => {
                page.tracks.push(BrowseTrack::Catalog(song))
            }
            ParsedItem::Item(BrowseItem::LibrarySong(song)) => {
                page.tracks.push(BrowseTrack::Library(song))
            }
            ParsedItem::Item(_) => page.unsupported += 1,
            ParsedItem::Unplayable => page.unplayable += 1,
            ParsedItem::Unsupported => page.unsupported += 1,
            ParsedItem::Malformed => page.malformed += 1,
        }
    }
    page.next_offset = page_next(root, expected_path, allowed_extra, current_offset, filters);
    Ok(page)
}

/// `GET /v1/catalog/{storefront}/playlists/{id}/tracks`.
pub fn parse_catalog_playlist_tracks(
    value: &Value,
    storefront: &str,
    playlist_id: &str,
    limit: u8,
    offset: u32,
    language: Option<&str>,
) -> Result<TrackPage, AppleJsonError> {
    let path = format!("/v1/catalog/{storefront}/playlists/{playlist_id}/tracks");
    let filters = NextFilters {
        limit: Some(limit),
        language,
        ..NextFilters::default()
    };
    parse_track_page(value, &path, &["limit", "l"], offset, &filters)
}

/// `GET /v1/catalog/{storefront}/albums/{id}/tracks`.
pub fn parse_catalog_album_tracks(
    value: &Value,
    storefront: &str,
    album_id: &str,
    limit: u8,
    offset: u32,
    language: Option<&str>,
) -> Result<TrackPage, AppleJsonError> {
    let path = format!("/v1/catalog/{storefront}/albums/{album_id}/tracks");
    let filters = NextFilters {
        limit: Some(limit),
        language,
        ..NextFilters::default()
    };
    parse_track_page(value, &path, &["limit", "l"], offset, &filters)
}
