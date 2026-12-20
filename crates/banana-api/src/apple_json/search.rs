//! Search across songs, albums, artists and playlists.

use super::*;

/// The kinds one catalog search asks for, in the order the page shows them.
pub const SEARCH_TYPES: &str = "songs,artists,albums,playlists";
/// Results asked for per kind. Apple's own maximum per kind is 25; 15 keeps four kinds well inside the helper's answer
/// limit, and a smaller page is asked for when even that is too large.
pub const SEARCH_LIMIT: u8 = 15;

/// One catalog search across songs, artists, albums and playlists, each kind in Apple's relevance order. A kind Apple
/// found nothing for is empty. Items of a kind that do not parse are counted, never guessed.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct SearchPage {
    pub songs: Vec<AppleSong>,
    pub artists: Vec<AppleSimilarArtist>,
    pub albums: Vec<Album>,
    pub playlists: Vec<Playlist>,
    /// Catalog songs without usable play parameters. Never turned into tracks.
    pub unplayable: usize,
    /// Items with a wrong type, id, required field or oversized text.
    pub malformed: usize,
}

/// `GET /v1/catalog/{storefront}/search?types=songs,artists,albums,playlists`. Each bucket is optional (Apple leaves out
/// a kind with no results) and holds at most [`MAX_ITEMS`]; any other bucket is ignored. A bucket of the wrong shape, or
/// a missing `results`, is a wrong shape for the whole answer.
pub fn parse_search_all(value: &Value) -> Result<SearchPage, AppleJsonError> {
    let root = value.as_object().ok_or(AppleJsonError::NotAnObject)?;
    let results = root
        .get("results")
        .and_then(Value::as_object)
        .ok_or(AppleJsonError::WrongShape)?;
    let bucket = |name: &str| -> Result<&[Value], AppleJsonError> {
        match results.get(name) {
            None | Some(Value::Null) => Ok(&[]),
            Some(Value::Object(bucket)) => {
                let data = bucket
                    .get("data")
                    .and_then(Value::as_array)
                    .ok_or(AppleJsonError::WrongShape)?;
                if data.len() > MAX_ITEMS {
                    return Err(AppleJsonError::TooManyItems);
                }
                Ok(data.as_slice())
            }
            Some(_) => Err(AppleJsonError::WrongShape),
        }
    };
    fn typed<'a>(item: &'a Value, kind: &str) -> Option<&'a Map<String, Value>> {
        let obj = item.as_object()?;
        (obj.get("type").and_then(Value::as_str) == Some(kind)).then_some(obj)
    }
    let mut page = SearchPage::default();
    for item in bucket("songs")? {
        if item.get("type").and_then(Value::as_str) != Some("songs") {
            page.malformed += 1;
            continue;
        }
        match song(item) {
            Item::Playable(song) => page.songs.push(song),
            Item::Unplayable => page.unplayable += 1,
            Item::Malformed => page.malformed += 1,
        }
    }
    for item in bucket("artists")? {
        match similar_artist(item) {
            Some(artist) => page.artists.push(artist),
            None => page.malformed += 1,
        }
    }
    for item in bucket("albums")? {
        match typed(item, "albums").and_then(album_from) {
            Some(album) => page.albums.push(album),
            None => page.malformed += 1,
        }
    }
    for item in bucket("playlists")? {
        match typed(item, "playlists").and_then(playlist_from) {
            Some(playlist) => page.playlists.push(playlist),
            None => page.malformed += 1,
        }
    }
    Ok(page)
}

/// [`parse_search_all`] for raw text, with the size limit applied first.
pub fn parse_search_all_str(text: &str) -> Result<SearchPage, AppleJsonError> {
    parse_search_all(&decode(text)?)
}
