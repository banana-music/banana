//! Songs: songs by id, song search and the credited artists of a song.

use super::*;
use banana_core::lyrics::LyricSnippet;

/// One playable catalog song.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppleSong {
    pub isrc: Option<String>,
    pub genre_names: Vec<PlainText>,
    /// Apple marks this song as popular on its album.
    pub popular: bool,
    /// Always `TrackIdentity::Catalog`, with the same id the helper accepts in `setQueue`.
    pub track: TrackMeta,
    pub artwork: Option<ArtworkTemplate>,
    /// The catalog id of the song's first artist, when the response named one (`relationships.artists`). Search results
    /// do not; a songs lookup does. Always the id of the first of `artists`.
    pub artist: Option<CatalogId>,
    /// Every credited artist in Apple's order (`relationships.artists`), at most [`MAX_SONG_ARTISTS`], each id once, with
    /// its name when the response included the artist (`include=artists`).
    pub artists: Vec<SongArtist>,
    /// The catalog id of the song's album (`relationships.albums`, which Apple sends with a song by default).
    pub album_id: Option<CatalogId>,
    /// The release year, from the song's `releaseDate`, when Apple sent a usable one.
    pub year: Option<u16>,
    /// The line of the lyrics a search matched. Only a search that asks for `lyricHighlights` gets one.
    pub lyric: Option<LyricSnippet>,
}

/// Most credited artists kept for one song.
pub const MAX_SONG_ARTISTS: usize = 6;
/// Longest credited artist name kept, in bytes; a longer one is kept without its name.
pub const MAX_SONG_ARTIST_NAME_BYTES: usize = 128;

/// One credited artist of a song.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SongArtist {
    pub id: CatalogId,
    /// The artist's name, when the response included the artist resource with a usable one.
    pub name: Option<PlainText>,
    /// The artist's picture, when the response included the artist resource with a usable one.
    pub artwork: Option<ArtworkTemplate>,
}

/// The songs of one response, in Apple's order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SongList {
    pub songs: Vec<AppleSong>,
    /// Items without `playParams`: Apple lists them but cannot play them. They are never turned into tracks.
    pub unplayable: usize,
    /// The catalog ids of those items, so a lookup can tell a song Apple lists from one it does not have.
    pub unplayable_ids: Vec<String>,
    /// Items that were not usable songs (wrong type, missing or oversized fields). Kept out of `songs`.
    pub malformed: usize,
    /// The offset of the next page, when Apple sent a `next` link that is a read path the helper accepts (plain segments, no
    /// `..`, a storefront or `me` root) with exactly one numeric `offset`, in a link of at most [`MAX_NEXT_LINK_BYTES`]. Any
    /// other link is dropped, not an error. The link itself is not kept: it could name a path the helper must never be asked
    /// for, and the helper takes no query string. The next request is the caller's own (same endpoint, same term, this offset).
    pub next_offset: Option<u32>,
}

/// Whether the song with this id is one of the listener's favorites, from a songs lookup that asked for `inFavorites`.
/// `None` when the answer does not hold the song or does not say.
pub fn in_favorites(value: &Value, id: &str) -> Option<bool> {
    value
        .get("data")?
        .as_array()?
        .iter()
        .take(MAX_ITEMS)
        .find(|item| item.get("id").and_then(Value::as_str) == Some(id))?
        .get("attributes")?
        .get("inFavorites")?
        .as_bool()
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
            unplayable_ids: Vec::new(),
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

/// [`parse_search_songs`] for raw text, with the size limit applied first.
pub fn parse_search_songs_str(text: &str) -> Result<SongList, AppleJsonError> {
    parse_search_songs(&decode(text)?)
}

/// [`parse_songs`] for raw text, with the size limit applied first.
pub fn parse_songs_str(text: &str) -> Result<SongList, AppleJsonError> {
    parse_songs(&decode(text)?)
}

pub(super) fn song_list(container: &Map<String, Value>) -> Result<SongList, AppleJsonError> {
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
        unplayable_ids: Vec::new(),
        malformed: 0,
        next_offset: None,
    };
    for item in data {
        match song(item) {
            Item::Playable(song) => list.songs.push(song),
            Item::Unplayable => {
                list.unplayable += 1;
                // `song` has checked the id of an item it calls unplayable.
                list.unplayable_ids
                    .extend(item.get("id").and_then(Value::as_str).map(str::to_owned));
            }
            Item::Malformed => list.malformed += 1,
        }
    }
    list.next_offset = container
        .get("next")
        .and_then(Value::as_str)
        .and_then(next_offset);
    Ok(list)
}

pub(super) fn song(item: &Value) -> Item {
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
    let artwork = artwork_of(attrs);
    let artists = song_artists(obj);
    let artist_id = artists.first().map(|a| a.id.clone());
    Item::Playable(AppleSong {
        // Only an album read asks for this (apps/apple-player/PROTOCOL.md); Apple's web player marks songs above 0.7.
        popular: obj
            .get("meta")
            .and_then(|meta| meta.get("popularity"))
            .and_then(Value::as_f64)
            .is_some_and(|value| value > 0.7),
        genre_names: song_genres(attrs),
        isrc: attrs
            .get("isrc")
            .and_then(Value::as_str)
            .filter(|code| code.len() == 12 && code.bytes().all(|b| b.is_ascii_alphanumeric()))
            .map(str::to_ascii_uppercase),
        track: TrackMeta {
            identity,
            library_id: None,
            title,
            artist,
            album,
            duration_ms,
        },
        artwork,
        artist: artist_id,
        artists,
        album_id: song_album(obj),
        year: release_of(attrs).0,
        lyric: lyric_of(obj),
    })
}

/// The first `lyric` snippet of a search hit (`meta.snippets`).
fn lyric_of(obj: &Map<String, Value>) -> Option<LyricSnippet> {
    obj.get("meta")?
        .get("snippets")?
        .as_array()?
        .iter()
        .take(8)
        .filter(|snippet| snippet.get("kind").and_then(Value::as_str) == Some("lyric"))
        .find_map(|snippet| LyricSnippet::new(snippet.get("text")?.as_str()?))
}

pub(super) fn song_genres(attrs: &Map<String, Value>) -> Vec<PlainText> {
    let mut genres: Vec<PlainText> = Vec::new();
    for value in attrs
        .get("genreNames")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(32)
    {
        let Some(raw) = value.as_str().filter(|name| name.len() <= 96) else {
            continue;
        };
        let genre = clean_text(raw.trim());
        if genre.as_str().is_empty()
            || genre.as_str().eq_ignore_ascii_case("music")
            || genres
                .iter()
                .any(|existing| existing.as_str().eq_ignore_ascii_case(genre.as_str()))
        {
            continue;
        }
        genres.push(genre);
        if genres.len() == 8 {
            break;
        }
    }
    genres
}

/// The credited artists of a song resource (`relationships.artists.data`), in Apple's order. An entry of another type or
/// with a bad id is skipped, a repeated id counts once, and at most [`MAX_SONG_ARTISTS`] are kept. A name is kept only when
/// the entry carries its attributes (the request included the artists), is a plain string, and is not empty or too long.
pub(super) fn song_artists(obj: &serde_json::Map<String, Value>) -> Vec<SongArtist> {
    let data = obj
        .get("relationships")
        .and_then(Value::as_object)
        .and_then(|r| r.get("artists"))
        .and_then(Value::as_object)
        .and_then(|a| a.get("data"))
        .and_then(Value::as_array);
    let mut out: Vec<SongArtist> = Vec::new();
    for entry in data.into_iter().flatten() {
        if out.len() == MAX_SONG_ARTISTS {
            break;
        }
        let Some(a) = entry.as_object() else { continue };
        if a.get("type").and_then(Value::as_str) != Some("artists") {
            continue;
        }
        let Some(id) = a
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| is_catalog_song_id(s))
            .and_then(|s| CatalogId::new(s).ok())
        else {
            continue;
        };
        if out.iter().any(|known| known.id == id) {
            continue;
        }
        let attrs = a.get("attributes").and_then(Value::as_object);
        let name = attrs
            .and_then(|attrs| match text_field(attrs, "name") {
                Field::Value(s) => Some(clean_text(s)),
                _ => None,
            })
            .filter(|n| !n.as_str().is_empty() && n.as_str().len() <= MAX_SONG_ARTIST_NAME_BYTES);
        let artwork = attrs.and_then(artwork_of);
        out.push(SongArtist { id, name, artwork });
    }
    out
}

/// The first album of a song resource (`relationships.albums.data`), when it has a catalog id.
fn song_album(obj: &serde_json::Map<String, Value>) -> Option<CatalogId> {
    let first = obj
        .get("relationships")?
        .get("albums")?
        .get("data")?
        .get(0)?;
    if first.get("type")?.as_str()? != "albums" {
        return None;
    }
    let id = first
        .get("id")?
        .as_str()
        .filter(|s| is_catalog_song_id(s))?;
    CatalogId::new(id).ok()
}

/// A catalog song's `playParams` names the same id as the resource and is not a library item: the id that plays is the id that
/// was listed.
pub(super) fn play_params_match(params: &Map<String, Value>, id: &str) -> bool {
    params.get("id").and_then(Value::as_str) == Some(id)
        && params
            .get("kind")
            .is_none_or(|k| k.as_str() == Some("song"))
        && params
            .get("isLibrary")
            .is_none_or(|l| l.as_bool() == Some(false))
}
