//! Strict, bounded parser for the Apple Music API responses Banana reads through the helper: song search, songs by id, the
//! account storefront and the typed Home/Library browse pages.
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

use banana_core::ids::{CatalogId, LibraryId, SourceId, StorefrontId, TrackIdentity};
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

/// Largest mixed page the charts parser accepts: a chart page can carry up to 200 songs.
pub const MAX_CHART_ITEMS: usize = 200;
/// Longest language tag sent as Apple's `l` parameter (for example `pt-BR`).
pub const MAX_LANGUAGE_TAG_BYTES: usize = 35;
/// Largest offset a browse read may ask Apple for, or follow from a `next` link.
pub const MAX_BROWSE_OFFSET: u32 = 1_000_000_000;

/// Page sizes for the typed Home and Library reads. Defaults are the research report's starting sizes; where the report
/// marks a maximum (track relationships and charts) that is the cap, elsewhere the published starting size is the cap.
pub const RECOMMENDATIONS_LIMIT: u8 = 2;
pub const RECOMMENDATION_CONTENTS_LIMIT: u8 = 10;
pub const RECENT_PLAYED_LIMIT: u8 = 10;
pub const RECENT_TRACKS_DEFAULT_LIMIT: u8 = 10;
pub const RECENT_TRACKS_MAX_LIMIT: u8 = 30;
pub const HEAVY_ROTATION_LIMIT: u8 = 8;
pub const RECENTLY_ADDED_LIMIT: u8 = 25;
pub const LIBRARY_SONGS_LIMIT: u8 = 25;
pub const LIBRARY_ALBUMS_LIMIT: u8 = 25;
pub const LIBRARY_ARTISTS_LIMIT: u8 = 25;
pub const LIBRARY_PLAYLISTS_LIMIT: u8 = 25;
pub const TRACKS_DEFAULT_LIMIT: u8 = 25;
pub const TRACKS_MAX_LIMIT: u8 = 100;
pub const GENRES_LIMIT: u8 = 20;
pub const CHARTS_DEFAULT_LIMIT: u8 = 10;
pub const CHARTS_MAX_LIMIT: u8 = 200;

/// Fixed query filters the typed reads send; echoed values in a `next` link must agree with them.
pub const RECENT_PLAYED_TYPES: &str = "albums,library-albums,playlists,library-playlists";
pub const RECENT_TRACKS_TYPES: &str = "songs,library-songs";
pub const CHART_TYPES: &str = "songs";
pub const CHART_NAME: &str = "most-played";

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

    /// A concrete URL for editorial artwork at an explicit box and format (`png` for transparent wordmarks, otherwise
    /// jpg). Only templates carrying both `{w}` and `{h}` can be resized safely; a fixed thumbnail is refused instead
    /// of being stretched. A PNG request also needs `{f}` or a literal `.png` target.
    pub fn resolve_editorial(&self, width: u16, height: u16, png: bool) -> Option<String> {
        if width == 0 || height == 0 || width > MAX_ARTWORK_EDGE || height > MAX_ARTWORK_EDGE {
            return None;
        }
        if !self.0.contains("{w}") || !self.0.contains("{h}") {
            return None;
        }
        if png && !self.0.contains("{f}") && !self.0.ends_with(".png") {
            return None;
        }
        let width = width.to_string();
        let height = height.to_string();
        let url = self
            .0
            .replace("{w}", &width)
            .replace("{h}", &height)
            .replace("{c}", "bb")
            .replace("{f}", if png { "png" } else { "jpg" });
        (url.len() <= MAX_ARTWORK_URL_BYTES).then_some(url)
    }
}

/// One playable catalog song.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppleSong {
    pub isrc: Option<String>,
    /// Always `TrackIdentity::Catalog`, with the same id the helper accepts in `setQueue`.
    pub track: TrackMeta,
    pub artwork: Option<ArtworkTemplate>,
    /// The catalog id of the song's first artist, when the response named one (`relationships.artists`). Search results
    /// do not; a songs lookup does. Always the id of the first of `artists`.
    pub artist: Option<CatalogId>,
    /// Every credited artist in Apple's order (`relationships.artists`), at most [`MAX_SONG_ARTISTS`], each id once, with
    /// its name when the response included the artist (`include=artists`).
    pub artists: Vec<SongArtist>,
    /// The release year, from the song's `releaseDate`, when Apple sent a usable one.
    pub year: Option<u16>,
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
}

/// Most songs an artist page keeps from the artist's top songs.
pub const MAX_ARTIST_SONGS: usize = 20;
/// Most albums an artist page keeps.
pub const MAX_ARTIST_ALBUMS: usize = 24;
/// Most similar artists an artist page keeps.
pub const MAX_ARTIST_SIMILAR: usize = 10;

/// A full release date, `YYYY-MM-DD`, as Apple sends it. A record with only a year has no `ReleaseDate`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ReleaseDate {
    pub year: u16,
    pub month: u8,
    pub day: u8,
}

impl ReleaseDate {
    /// The date as `YYYY-MM-DD`.
    pub fn iso(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

/// One album of an artist, as the artist page lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppleAlbum {
    pub id: CatalogId,
    pub name: PlainText,
    /// The release year, from `releaseDate`.
    pub year: Option<u16>,
    /// The whole release date, when `releaseDate` has all three parts.
    pub released: Option<ReleaseDate>,
    pub track_count: Option<u16>,
    pub artwork: Option<ArtworkTemplate>,
}

/// One artist of the `similar-artists` view: only what a circle on the page needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppleSimilarArtist {
    pub id: CatalogId,
    pub name: PlainText,
    pub artwork: Option<ArtworkTemplate>,
}

/// An artist with the content of the artist page: top songs, full albums, the latest release and similar artists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppleArtist {
    pub id: CatalogId,
    pub name: PlainText,
    pub artwork: Option<ArtworkTemplate>,
    /// An optional editorial banner from `editorialArtwork` (Apple may withhold the extension).
    pub banner: Option<ArtworkTemplate>,
    /// An optional artist wordmark/logo from `editorialArtwork` (Apple may withhold the extension).
    pub logo: Option<ArtworkTemplate>,
    /// At most [`MAX_ARTIST_SONGS`], in Apple's order. Their `artist` is this artist when the response named none.
    pub songs: Vec<AppleSong>,
    /// At most [`MAX_ARTIST_ALBUMS`], in Apple's order.
    pub albums: Vec<AppleAlbum>,
    /// The `latest-release` view's album. When Apple has none (it only lists a release it still counts as recent), the
    /// newest of `albums` by release date, and `None` when none of them has a full date.
    pub latest: Option<AppleAlbum>,
    /// At most [`MAX_ARTIST_SIMILAR`] artists of the `similar-artists` view, never the artist itself.
    pub similar: Vec<AppleSimilarArtist>,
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

/// `GET /v1/catalog/{storefront}/songs/{id}` and `GET /v1/catalog/{storefront}/songs?ids=...`.
pub fn parse_songs(value: &Value) -> Result<SongList, AppleJsonError> {
    let root = value.as_object().ok_or(AppleJsonError::NotAnObject)?;
    song_list(root)
}

/// `GET /v1/catalog/{storefront}/artists/{id}?views=top-songs,full-albums`: the artist and the two views. A view that is
/// missing or has an unusable shape gives an empty list, never an error: the page then says the artist has nothing to show
/// there. The artist itself must be an `artists` resource with a plain id and a name.
pub fn parse_artist_page(value: &Value) -> Result<AppleArtist, AppleJsonError> {
    let root = value.as_object().ok_or(AppleJsonError::NotAnObject)?;
    let first = root
        .get("data")
        .and_then(Value::as_array)
        .and_then(|data| data.first())
        .and_then(Value::as_object)
        .ok_or(AppleJsonError::WrongShape)?;
    if first.get("type").and_then(Value::as_str) != Some("artists") {
        return Err(AppleJsonError::WrongShape);
    }
    let id = first
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| is_catalog_song_id(s))
        .and_then(|s| CatalogId::new(s).ok())
        .ok_or(AppleJsonError::WrongShape)?;
    let attrs = first
        .get("attributes")
        .and_then(Value::as_object)
        .ok_or(AppleJsonError::WrongShape)?;
    let name = match text_field(attrs, "name") {
        Field::Value(s) => clean_text(s),
        _ => return Err(AppleJsonError::WrongShape),
    };
    if name.as_str().is_empty() {
        return Err(AppleJsonError::WrongShape);
    }
    let views = first.get("views").and_then(Value::as_object);
    let view = |key: &str| views.and_then(|v| v.get(key)).and_then(Value::as_object);
    let mut songs = view("top-songs")
        .and_then(|v| song_list(v).ok())
        .map(|list| list.songs)
        .unwrap_or_default();
    songs.truncate(MAX_ARTIST_SONGS);
    for song in &mut songs {
        // A top song that came without its artists is credited to this artist; one that names this artist without its
        // name gets the page's name, so the page can link it.
        if song.artists.is_empty() {
            song.artists.push(SongArtist {
                id: id.clone(),
                name: None,
            });
        }
        for credit in &mut song.artists {
            if credit.id == id
                && credit.name.is_none()
                && name.as_str().len() <= MAX_SONG_ARTIST_NAME_BYTES
            {
                credit.name = Some(name.clone());
            }
        }
        song.artist = song.artists.first().map(|a| a.id.clone());
    }
    let albums: Vec<AppleAlbum> = view_data(view("full-albums"))
        .map(|data| {
            data.iter()
                .filter_map(album)
                .take(MAX_ARTIST_ALBUMS)
                .collect()
        })
        .unwrap_or_default();
    // Apple lists a latest release only while it counts as recent; without one, the newest dated album stands in.
    let latest = view_data(view("latest-release"))
        .and_then(|data| data.iter().find_map(album))
        .or_else(|| {
            // On a tie the first stands: Apple lists the newest first, and `max_by_key` keeps the last of equals.
            albums
                .iter()
                .rev()
                .filter(|a| a.released.is_some())
                .max_by_key(|a| a.released)
                .cloned()
        });
    let mut similar: Vec<AppleSimilarArtist> = Vec::new();
    for item in view_data(view("similar-artists")).into_iter().flatten() {
        if similar.len() == MAX_ARTIST_SIMILAR {
            break;
        }
        if let Some(other) = similar_artist(item)
            && other.id != id
            && !similar.iter().any(|known| known.id == other.id)
        {
            similar.push(other);
        }
    }
    let editorial = editorial_artwork_of(attrs);
    let mut artist = AppleArtist {
        id,
        name,
        artwork: artwork_of(attrs),
        banner: editorial.banner,
        logo: editorial.logo,
        songs,
        albums,
        latest,
        similar,
    };
    artist.settle_latest_art();
    Ok(artist)
}

impl AppleArtist {
    /// A latest release that has no artwork takes the artwork of the album with the same id, so a cover Apple did send is
    /// never lost to a bare entry of the other view.
    pub fn settle_latest_art(&mut self) {
        if let Some(latest) = self.latest.as_mut()
            && latest.artwork.is_none()
        {
            latest.artwork = self
                .albums
                .iter()
                .find(|album| album.id == latest.id)
                .and_then(|album| album.artwork.clone());
        }
    }
}

/// The `data` list of one view, when the view and the list have the right shape.
fn view_data(view: Option<&Map<String, Value>>) -> Option<&Vec<Value>> {
    view.and_then(|v| v.get("data")).and_then(Value::as_array)
}

/// One item of the `similar-artists` view. A wrong type, a bad id or a missing name drops the item.
fn similar_artist(item: &Value) -> Option<AppleSimilarArtist> {
    let obj = item.as_object()?;
    if obj.get("type").and_then(Value::as_str) != Some("artists") {
        return None;
    }
    let id = obj
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| is_catalog_song_id(s))
        .and_then(|s| CatalogId::new(s).ok())?;
    let attrs = obj.get("attributes").and_then(Value::as_object)?;
    let name = match text_field(attrs, "name") {
        Field::Value(s) => clean_text(s),
        _ => return None,
    };
    if name.as_str().is_empty() {
        return None;
    }
    Some(AppleSimilarArtist {
        id,
        name,
        artwork: artwork_of(attrs),
    })
}

/// The year, and the whole date when all three parts are there, of a `releaseDate` (`YYYY-MM-DD`, or only `YYYY` for some old
/// records).
fn release_of(attrs: &Map<String, Value>) -> (Option<u16>, Option<ReleaseDate>) {
    let Field::Value(text) = text_field(attrs, "releaseDate") else {
        return (None, None);
    };
    let digits = |part: Option<&str>, len: usize| {
        part.filter(|p| p.len() == len && p.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|p| p.parse::<u16>().ok())
    };
    let mut parts = text.splitn(3, '-');
    let Some(year) = digits(parts.next(), 4).filter(|y| (1000..=2999).contains(y)) else {
        return (None, None);
    };
    // Only a day that is on the calendar counts: 31 February is no date, so it can never win a comparison either.
    let date = digits(parts.next(), 2)
        .filter(|m| (1..=12).contains(m))
        .and_then(|month| {
            digits(parts.next(), 2)
                .filter(|day| (1..=days_in_month(year, month)).contains(day))
                .map(|day| (month, day))
        })
        .map(|(month, day)| ReleaseDate {
            year,
            month: month as u8,
            day: day as u8,
        });
    (Some(year), date)
}

/// How many days a month of a year has, February by the Gregorian leap rule.
fn days_in_month(year: u16, month: u16) -> u16 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// [`parse_artist_page`] for raw text, with the size limit applied first.
pub fn parse_artist_page_str(text: &str) -> Result<AppleArtist, AppleJsonError> {
    parse_artist_page(&decode(text)?)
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

#[expect(
    clippy::large_enum_variant,
    reason = "a parse result lives only until its song is pushed to the bounded list; boxing every song buys nothing"
)]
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
    let artwork = artwork_of(attrs);
    let artists = song_artists(obj);
    let artist_id = artists.first().map(|a| a.id.clone());
    Item::Playable(AppleSong {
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
        year: release_of(attrs).0,
    })
}

/// The credited artists of a song resource (`relationships.artists.data`), in Apple's order. An entry of another type or
/// with a bad id is skipped, a repeated id counts once, and at most [`MAX_SONG_ARTISTS`] are kept. A name is kept only when
/// the entry carries its attributes (the request included the artists), is a plain string, and is not empty or too long.
fn song_artists(obj: &serde_json::Map<String, Value>) -> Vec<SongArtist> {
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
        let name = a
            .get("attributes")
            .and_then(Value::as_object)
            .and_then(|attrs| match text_field(attrs, "name") {
                Field::Value(s) => Some(clean_text(s)),
                _ => None,
            })
            .filter(|n| !n.as_str().is_empty() && n.as_str().len() <= MAX_SONG_ARTIST_NAME_BYTES);
        out.push(SongArtist { id, name });
    }
    out
}

/// One album of an artist's `full-albums` view. A wrong type, a bad id or a missing name drops the item.
fn album(item: &Value) -> Option<AppleAlbum> {
    let obj = item.as_object()?;
    if obj.get("type").and_then(Value::as_str) != Some("albums") {
        return None;
    }
    let id = obj
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| is_catalog_song_id(s))
        .and_then(|s| CatalogId::new(s).ok())?;
    let attrs = obj.get("attributes").and_then(Value::as_object)?;
    let name = match text_field(attrs, "name") {
        Field::Value(s) => clean_text(s),
        _ => return None,
    };
    if name.as_str().is_empty() {
        return None;
    }
    let (year, released) = release_of(attrs);
    let track_count = attrs
        .get("trackCount")
        .and_then(Value::as_u64)
        .and_then(|n| u16::try_from(n).ok());
    Some(AppleAlbum {
        id,
        name,
        year,
        released,
        track_count,
        artwork: artwork_of(attrs),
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

// ========== Home and Library browse reads ==========

/// A language tag for Apple's `l` parameter: two or three lowercase letters followed by up to a few 1 to 8 character
/// subtags, at most [`MAX_LANGUAGE_TAG_BYTES`]. Never a locale with an underscore or punctuation beyond `-`.
pub fn is_language_tag(s: &str) -> bool {
    if s.len() > MAX_LANGUAGE_TAG_BYTES {
        return false;
    }
    let mut parts = s.split('-');
    let Some(first) = parts.next() else {
        return false;
    };
    (2..=3).contains(&first.len())
        && first.bytes().all(|b| b.is_ascii_lowercase())
        && parts.all(|p| (1..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// An id safe in a request path segment or as a typed identity: 1 to 128 ASCII letters, digits, `.`, `_` or `-`, no `..`,
/// and at least one letter or digit. Library playlist, album, recommendation and genre ids use this; catalog song ids use the
/// stricter [`is_catalog_song_id`].
pub fn is_apple_resource_id(s: &str) -> bool {
    (1..=128).contains(&s.len())
        && !s.contains("..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        && s.bytes().any(|b| b.is_ascii_alphanumeric())
}

/// A song in the listener's library. A catalog-mapped row has a `Catalog` identity plus its library id; an upload-only row
/// has a `LibraryUpload` identity and stays visible with [`LibrarySong::is_playable`] false. Only `playParams.catalogId`
/// confirms a mapping; a title, artist or duration never does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibrarySong {
    pub track: TrackMeta,
    /// Apple's `inFavorites` flag: `Some(true)` or `Some(false)` only when Apple sent a boolean; missing or null is `None`.
    pub in_favorites: Option<bool>,
    pub artwork: Option<ArtworkTemplate>,
}

impl LibrarySong {
    /// Only a row Apple mapped to a catalog song can be played through the catalog engine; uploads stay visible.
    pub fn is_playable(&self) -> bool {
        matches!(self.track.identity, TrackIdentity::Catalog(_))
    }
}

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

/// One library album card. Its id is the library id, never mixed up with a catalog id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryAlbum {
    pub library_id: LibraryId,
    pub title: PlainText,
    pub artist: Option<PlainText>,
    pub artwork: Option<ArtworkTemplate>,
    pub track_count: Option<u32>,
}

/// One catalog playlist card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Playlist {
    pub id: SourceId,
    pub title: PlainText,
    pub curator: Option<PlainText>,
    pub artwork: Option<ArtworkTemplate>,
    pub track_count: Option<u32>,
}

/// One library artist card. The documented library artist attributes name the artist and may flag a favorite; no
/// artwork is promised by the API contract, so a missing image is normal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryArtist {
    pub library_id: LibraryId,
    pub name: PlainText,
    /// Apple's `inFavorites` flag: `Some(true)` or `Some(false)` only when Apple sent a boolean; missing or null is `None`.
    pub in_favorites: Option<bool>,
    /// Artwork Apple supplied directly or on the included catalog artist, when present.
    pub artwork: Option<ArtworkTemplate>,
}

/// One library playlist card. Optional flags stay `None` when Apple omits them; a missing `canEdit` is never treated as false.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryPlaylist {
    pub library_id: LibraryId,
    pub title: PlainText,
    pub curator: Option<PlainText>,
    pub can_edit: Option<bool>,
    pub has_catalog: Option<bool>,
    pub is_public: Option<bool>,
    pub date_added: Option<PlainText>,
    pub artwork: Option<ArtworkTemplate>,
    pub track_count: Option<u32>,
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
    /// Well-formed resources of a type these views do not render (stations, music videos, artists, curators, ...).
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
}

/// One recommendation group with its nested contents parsed as mixed items.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecommendationGroup {
    pub id: SourceId,
    pub title: PlainText,
    pub resource_types: Vec<String>,
    pub is_group_recommendation: Option<bool>,
    pub items: Vec<BrowseItem>,
    /// A validated same-route `offset` from the nested `contents` relationship, when Apple supplied one.
    pub contents_next_offset: Option<u32>,
}

/// One page of recommendation groups.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecommendationsPage {
    pub groups: Vec<RecommendationGroup>,
    pub unplayable: usize,
    pub unsupported: usize,
    pub malformed: usize,
    pub next_offset: Option<u32>,
}

/// One page of the listener's library songs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibrarySongsPage {
    pub songs: Vec<LibrarySong>,
    pub unsupported: usize,
    pub malformed: usize,
    pub next_offset: Option<u32>,
    pub total: Option<u32>,
}

/// One page of the listener's library albums.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryAlbumsPage {
    pub albums: Vec<LibraryAlbum>,
    pub unsupported: usize,
    pub malformed: usize,
    pub next_offset: Option<u32>,
    pub total: Option<u32>,
}

/// One page of the listener's library artists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryArtistsPage {
    pub artists: Vec<LibraryArtist>,
    pub unsupported: usize,
    pub malformed: usize,
    pub next_offset: Option<u32>,
    pub total: Option<u32>,
}

/// One page of the listener's library playlists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryPlaylistsPage {
    pub playlists: Vec<LibraryPlaylist>,
    pub unsupported: usize,
    pub malformed: usize,
    pub next_offset: Option<u32>,
    pub total: Option<u32>,
}

/// One Apple catalog genre.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Genre {
    pub id: SourceId,
    pub name: PlainText,
}

/// One page of catalog genres.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GenresPage {
    pub genres: Vec<Genre>,
    pub unsupported: usize,
    pub malformed: usize,
    pub next_offset: Option<u32>,
}

#[expect(
    clippy::large_enum_variant,
    reason = "a parse result lives only until its item is pushed to the bounded page; boxing every item buys nothing"
)]
enum ParsedItem {
    Item(BrowseItem),
    Unplayable,
    Unsupported,
    Malformed,
}

fn clean_required(attrs: &Map<String, Value>, key: &str) -> Option<PlainText> {
    match text_field(attrs, key) {
        Field::Value(s) => {
            let text = clean_text(s);
            (!text.as_str().is_empty()).then_some(text)
        }
        _ => None,
    }
}

fn clean_optional(attrs: &Map<String, Value>, key: &str) -> Result<Option<PlainText>, ()> {
    match text_field(attrs, key) {
        Field::Absent => Ok(None),
        Field::Value(s) => {
            let text = clean_text(s);
            Ok((!text.as_str().is_empty()).then_some(text))
        }
        Field::Bad => Err(()),
    }
}

fn optional_bool_field(attrs: &Map<String, Value>, key: &str) -> Result<Option<bool>, ()> {
    match attrs.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(()),
    }
}

fn optional_count(attrs: &Map<String, Value>, key: &str) -> Result<Option<u32>, ()> {
    match attrs.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n
            .as_u64()
            .filter(|v| *v <= 1_000_000)
            .and_then(|v| u32::try_from(v).ok())
            .map(Some)
            .ok_or(()),
        Some(_) => Err(()),
    }
}

/// A count for an optional library card field: a missing, null, non-integral or out-of-range value becomes `None` rather
/// than discarding the card. An integer or decimal integer string is kept.
fn optional_count_lenient(attrs: &Map<String, Value>, key: &str) -> Option<u32> {
    match attrs.get(key)? {
        Value::Number(n) => n
            .as_u64()
            .or_else(|| {
                n.as_f64()
                    .filter(|v| v.fract() == 0.0 && *v >= 0.0)
                    .map(|v| v as u64)
            })
            .filter(|v| *v <= 1_000_000)
            .and_then(|v| u32::try_from(v).ok()),
        Value::String(s) => s.trim().parse::<u32>().ok().filter(|v| *v <= 1_000_000),
        _ => None,
    }
}

fn optional_duration(attrs: &Map<String, Value>) -> Result<Option<u32>, ()> {
    match attrs.get("durationInMillis") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n
            .as_u64()
            .filter(|ms| *ms <= MAX_DURATION_MS)
            .and_then(|ms| u32::try_from(ms).ok())
            .map(Some)
            .ok_or(()),
        Some(_) => Err(()),
    }
}

/// Art is cosmetic: a missing or unusable one never costs the item.
fn artwork_of(attrs: &Map<String, Value>) -> Option<ArtworkTemplate> {
    attrs
        .get("artwork")
        .and_then(Value::as_object)
        .and_then(|a| a.get("url"))
        .and_then(Value::as_str)
        .and_then(ArtworkTemplate::parse)
}

/// Optional editorial banner and wordmark artwork. Cider's public renderer tries the banner keys in this order.
/// An unrecognised or malformed entry is ignored, never made into a URL.
#[derive(Default)]
struct EditorialArtwork {
    banner: Option<ArtworkTemplate>,
    logo: Option<ArtworkTemplate>,
}

fn editorial_url(value: &Value) -> Option<ArtworkTemplate> {
    let obj = value.as_object()?;
    obj.get("url")
        .or_else(|| {
            obj.get("dictionary")
                .and_then(Value::as_object)
                .and_then(|d| d.get("url"))
        })
        .and_then(Value::as_str)
        .and_then(ArtworkTemplate::parse)
}

fn editorial_artwork_of(attrs: &Map<String, Value>) -> EditorialArtwork {
    let Some(editorial) = attrs.get("editorialArtwork").and_then(Value::as_object) else {
        return EditorialArtwork::default();
    };
    let banner = [
        "centeredFullscreenBackground",
        "bannerUber",
        "subscriptionHero",
    ]
    .iter()
    .find_map(|key| editorial.get(*key).and_then(editorial_url));
    let logo = editorial
        .get("musicContentColorLogoTrimmed")
        .and_then(editorial_url);
    EditorialArtwork { banner, logo }
}

/// The optional `meta.total` count several library responses carry. Missing or malformed stays `None`.
fn meta_total(root: &Map<String, Value>) -> Option<u32> {
    root.get("meta")
        .and_then(Value::as_object)
        .and_then(|meta| meta.get("total"))
        .and_then(Value::as_u64)
        .filter(|n| *n <= 1_000_000)
        .and_then(|n| u32::try_from(n).ok())
}

fn resource_types(attrs: &Map<String, Value>) -> Result<Vec<String>, ()> {
    match attrs.get("resourceTypes") {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) if items.len() <= 16 => items
            .iter()
            .map(|v| match v {
                Value::String(s)
                    if (1..=32).contains(&s.len())
                        && s.bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') =>
                {
                    Ok(s.clone())
                }
                _ => Err(()),
            })
            .collect(),
        _ => Err(()),
    }
}

fn library_song_from(obj: &Map<String, Value>) -> Option<LibrarySong> {
    let id = obj
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| is_apple_resource_id(s))?;
    let library_id = LibraryId::new(id).ok()?;
    let attrs = obj.get("attributes").and_then(Value::as_object)?;
    let title = clean_required(attrs, "name")?;
    let artist = clean_required(attrs, "artistName")?;
    let album = clean_optional(attrs, "albumName").ok()?;
    let duration_ms = optional_duration(attrs).ok()?;
    let in_favorites = optional_bool_field(attrs, "inFavorites").ok()?;
    let mut catalog_id: Option<CatalogId> = None;
    match attrs.get("playParams") {
        None | Some(Value::Null) => {}
        Some(Value::Object(params)) => {
            if let Some(kind) = params.get("kind") {
                if kind.as_str() != Some("song") {
                    return None;
                }
            }
            if let Some(play_id) = params.get("id") {
                if play_id.as_str() != Some(library_id.as_str()) {
                    return None;
                }
            }
            if let Some(is_library) = params.get("isLibrary") {
                if is_library.as_bool() != Some(true) {
                    return None;
                }
            }
            match params.get("catalogId") {
                None | Some(Value::Null) => {}
                Some(Value::String(mapped)) if is_catalog_song_id(mapped) => {
                    catalog_id = Some(CatalogId::new(mapped).ok()?);
                }
                // A mapping Apple supplies that is not a usable catalog song id is broken, not guessed away.
                Some(_) => return None,
            }
        }
        Some(_) => return None,
    }
    let identity = TrackIdentity::from_apple(catalog_id, Some(library_id.clone()))?;
    Some(LibrarySong {
        track: TrackMeta {
            identity,
            library_id: Some(library_id),
            title,
            artist,
            album,
            duration_ms,
        },
        in_favorites,
        artwork: artwork_of(attrs),
    })
}

fn album_from(obj: &Map<String, Value>) -> Option<Album> {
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

fn library_album_from(obj: &Map<String, Value>) -> Option<LibraryAlbum> {
    let id = obj
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| is_apple_resource_id(s))?;
    let library_id = LibraryId::new(id).ok()?;
    let attrs = obj.get("attributes").and_then(Value::as_object)?;
    let title = clean_required(attrs, "name")?;
    // Optional fields Apple omits or varies between responses never discard a named album; only its id and name are
    // required. `releaseDate`, `genreNames`, `playParams` and other present fields are not needed for its card.
    let artist = clean_optional(attrs, "artistName").ok().flatten();
    let track_count = optional_count_lenient(attrs, "trackCount");
    Some(LibraryAlbum {
        library_id,
        title,
        artist,
        artwork: artwork_of(attrs),
        track_count,
    })
}

fn playlist_from(obj: &Map<String, Value>) -> Option<Playlist> {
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
    })
}

fn library_artist_from(obj: &Map<String, Value>) -> Option<LibraryArtist> {
    let id = obj
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| is_apple_resource_id(s))?;
    let library_id = LibraryId::new(id).ok()?;
    let attrs = obj.get("attributes").and_then(Value::as_object)?;
    let name = clean_required(attrs, "name")?;
    let in_favorites = optional_bool_field(attrs, "inFavorites").ok().flatten();
    // Library artists usually carry no artwork. Some responses include a catalog artist relationship; take its artwork
    // when present, or an ordinary artwork field if Apple sends one.
    let artwork = artwork_of(attrs).or_else(|| {
        obj.get("relationships")
            .and_then(Value::as_object)
            .and_then(|r| r.get("catalog"))
            .and_then(Value::as_object)
            .and_then(|c| c.get("data"))
            .and_then(Value::as_array)
            .and_then(|data| {
                data.iter().find_map(|item| {
                    item.get("attributes")
                        .and_then(Value::as_object)
                        .and_then(artwork_of)
                })
            })
    });
    Some(LibraryArtist {
        library_id,
        name,
        in_favorites,
        artwork,
    })
}

fn library_playlist_from(obj: &Map<String, Value>) -> Option<LibraryPlaylist> {
    let id = obj
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| is_apple_resource_id(s))?;
    let library_id = LibraryId::new(id).ok()?;
    let attrs = obj.get("attributes").and_then(Value::as_object)?;
    let title = clean_required(attrs, "name")?;
    let curator = clean_optional(attrs, "curatorName").ok()?;
    let can_edit = optional_bool_field(attrs, "canEdit").ok()?;
    let has_catalog = optional_bool_field(attrs, "hasCatalog").ok()?;
    let is_public = optional_bool_field(attrs, "isPublic").ok()?;
    let date_added = clean_optional(attrs, "dateAdded").ok()?;
    let track_count = optional_count(attrs, "trackCount").ok()?;
    Some(LibraryPlaylist {
        library_id,
        title,
        curator,
        can_edit,
        has_catalog,
        is_public,
        date_added,
        artwork: artwork_of(attrs),
        track_count,
    })
}

fn browse_item(item: &Value) -> ParsedItem {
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
        _ => ParsedItem::Unsupported,
    }
}

fn track_item(item: &Value) -> ParsedItem {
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

fn typed_other(item: &Value) -> Option<&str> {
    item.as_object()?.get("type")?.as_str()
}

/// What the originating browse request asked for, so echoed filters in Apple's `next` link can be checked before the
/// offset is reused. A filter the link omits is accepted; the host rebuilds the request with its own filters.
#[derive(Clone, Copy, Debug, Default)]
struct NextFilters<'a> {
    /// The requested page size, or `None` for a nested recommendation contents relationship with no host request.
    limit: Option<u8>,
    language: Option<&'a str>,
    /// Fixed `types` value for this shape, if it sends one.
    types: Option<&'a str>,
    /// Fixed `chart` value for charts.
    chart: Option<&'a str>,
    /// Requested chart genre, when this shape has an optional genre filter (`genre_filter` true for charts).
    genre: Option<&'a str>,
    genre_filter: bool,
    /// Library artists are read with `include=catalog`; an echoed `include` is accepted only then and must be catalog.
    include_catalog: bool,
}

fn hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Percent-decodes one menu query value. Invalid escape sequences or invalid UTF-8 reject the cursor.
fn decode_query_value(raw: &str) -> Option<String> {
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
fn same_comma_set(actual: &str, expected: &str) -> bool {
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
fn next_filter_matches(key: &str, raw_value: &str, filters: &NextFilters<'_>) -> bool {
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
fn browse_next_offset(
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

fn page_next(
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

fn parse_browse_page(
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

fn parse_track_page(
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

/// `GET /v1/me/recommendations`: personal recommendation groups with their nested contents.
pub fn parse_recommendations(
    value: &Value,
    limit: u8,
    offset: u32,
    language: Option<&str>,
) -> Result<RecommendationsPage, AppleJsonError> {
    let root = value.as_object().ok_or(AppleJsonError::NotAnObject)?;
    let data = root
        .get("data")
        .and_then(Value::as_array)
        .ok_or(AppleJsonError::WrongShape)?;
    if data.len() > MAX_ITEMS {
        return Err(AppleJsonError::TooManyItems);
    }
    let mut page = RecommendationsPage {
        groups: Vec::new(),
        unplayable: 0,
        unsupported: 0,
        malformed: 0,
        next_offset: None,
    };
    let filters = NextFilters {
        limit: Some(limit),
        language,
        ..NextFilters::default()
    };
    for item in data {
        let Some(obj) = item.as_object() else {
            page.malformed += 1;
            continue;
        };
        let Some(kind) = obj.get("type").and_then(Value::as_str) else {
            page.malformed += 1;
            continue;
        };
        if kind != "personal-recommendation" {
            page.unsupported += 1;
            continue;
        }
        if let Some(group) = recommendation_group(obj, &mut page, &filters)? {
            page.groups.push(group);
        } else {
            page.malformed += 1;
        }
    }
    page.next_offset = page_next(
        root,
        "/v1/me/recommendations",
        &["limit", "l"],
        offset,
        &filters,
    );
    Ok(page)
}

fn recommendation_group(
    obj: &Map<String, Value>,
    page: &mut RecommendationsPage,
    filters: &NextFilters<'_>,
) -> Result<Option<RecommendationGroup>, AppleJsonError> {
    let Some(id) = obj
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| is_apple_resource_id(s))
    else {
        return Ok(None);
    };
    let Some(group_id) = SourceId::new(id).ok() else {
        return Ok(None);
    };
    let Some(attrs) = obj.get("attributes").and_then(Value::as_object) else {
        return Ok(None);
    };
    let Some(title_obj) = attrs.get("title").and_then(Value::as_object) else {
        return Ok(None);
    };
    let Some(title) = clean_required(title_obj, "stringForDisplay") else {
        return Ok(None);
    };
    let Ok(types) = resource_types(attrs) else {
        return Ok(None);
    };
    let Ok(is_group) = optional_bool_field(attrs, "isGroupRecommendation") else {
        return Ok(None);
    };
    let mut contents = Vec::new();
    let mut unplayable = 0;
    let mut unsupported = 0;
    let mut malformed = 0;
    let mut contents_next_offset = None;
    match obj.get("relationships") {
        None | Some(Value::Null) => {}
        Some(Value::Object(relationships)) => match relationships.get("contents") {
            None | Some(Value::Null) => {}
            Some(Value::Object(relationship)) => {
                match relationship.get("data") {
                    None | Some(Value::Null) => {}
                    Some(Value::Array(data)) => {
                        if data.len() > MAX_ITEMS {
                            return Err(AppleJsonError::TooManyItems);
                        }
                        for item in data {
                            match browse_item(item) {
                                ParsedItem::Item(parsed) => contents.push(parsed),
                                ParsedItem::Unplayable => unplayable += 1,
                                ParsedItem::Unsupported => unsupported += 1,
                                ParsedItem::Malformed => malformed += 1,
                            }
                        }
                    }
                    Some(_) => return Ok(None),
                }
                let path = format!("/v1/me/recommendations/{id}/contents");
                let nested = NextFilters {
                    limit: None,
                    language: filters.language,
                    ..NextFilters::default()
                };
                contents_next_offset = relationship
                    .get("next")
                    .and_then(Value::as_str)
                    .and_then(|next| browse_next_offset(next, &path, &["limit", "l"], 0, &nested));
            }
            Some(_) => return Ok(None),
        },
        Some(_) => return Ok(None),
    }
    page.unplayable += unplayable;
    page.unsupported += unsupported;
    page.malformed += malformed;
    Ok(Some(RecommendationGroup {
        id: group_id,
        title,
        resource_types: types,
        is_group_recommendation: is_group,
        items: contents,
        contents_next_offset,
    }))
}

/// `GET /v1/me/recommendations/{id}/contents`.
pub fn parse_recommendation_contents(
    value: &Value,
    id: &str,
    limit: u8,
    offset: u32,
    language: Option<&str>,
) -> Result<BrowsePage, AppleJsonError> {
    let path = format!("/v1/me/recommendations/{id}/contents");
    let filters = NextFilters {
        limit: Some(limit),
        language,
        ..NextFilters::default()
    };
    parse_browse_page(value, &path, &["limit", "l"], offset, &filters)
}

/// `GET /v1/me/recent/played`: mixed album and playlist containers.
pub fn parse_recent_played(
    value: &Value,
    limit: u8,
    offset: u32,
    language: Option<&str>,
) -> Result<BrowsePage, AppleJsonError> {
    let filters = NextFilters {
        limit: Some(limit),
        language,
        types: Some(RECENT_PLAYED_TYPES),
        ..NextFilters::default()
    };
    parse_browse_page(
        value,
        "/v1/me/recent/played",
        &["limit", "l", "types"],
        offset,
        &filters,
    )
}

/// `GET /v1/me/recent/played/tracks`: catalog songs and library songs.
pub fn parse_recent_tracks(
    value: &Value,
    limit: u8,
    offset: u32,
    language: Option<&str>,
) -> Result<TrackPage, AppleJsonError> {
    let filters = NextFilters {
        limit: Some(limit),
        language,
        types: Some(RECENT_TRACKS_TYPES),
        ..NextFilters::default()
    };
    parse_track_page(
        value,
        "/v1/me/recent/played/tracks",
        &["limit", "l", "types"],
        offset,
        &filters,
    )
}

/// `GET /v1/me/history/heavy-rotation`.
pub fn parse_heavy_rotation(
    value: &Value,
    limit: u8,
    offset: u32,
    language: Option<&str>,
) -> Result<BrowsePage, AppleJsonError> {
    let filters = NextFilters {
        limit: Some(limit),
        language,
        ..NextFilters::default()
    };
    parse_browse_page(
        value,
        "/v1/me/history/heavy-rotation",
        &["limit", "l"],
        offset,
        &filters,
    )
}

/// `GET /v1/me/library/recently-added`.
pub fn parse_recently_added(
    value: &Value,
    limit: u8,
    offset: u32,
    language: Option<&str>,
) -> Result<BrowsePage, AppleJsonError> {
    let filters = NextFilters {
        limit: Some(limit),
        language,
        ..NextFilters::default()
    };
    parse_browse_page(
        value,
        "/v1/me/library/recently-added",
        &["limit", "l"],
        offset,
        &filters,
    )
}

/// `GET /v1/me/library/songs`: every row is a library song, including upload-only rows.
pub fn parse_library_songs(
    value: &Value,
    limit: u8,
    offset: u32,
    language: Option<&str>,
) -> Result<LibrarySongsPage, AppleJsonError> {
    let filters = NextFilters {
        limit: Some(limit),
        language,
        ..NextFilters::default()
    };
    let root = value.as_object().ok_or(AppleJsonError::NotAnObject)?;
    let data = root
        .get("data")
        .and_then(Value::as_array)
        .ok_or(AppleJsonError::WrongShape)?;
    if data.len() > MAX_ITEMS {
        return Err(AppleJsonError::TooManyItems);
    }
    let mut page = LibrarySongsPage {
        songs: Vec::new(),
        unsupported: 0,
        malformed: 0,
        next_offset: None,
        total: meta_total(root),
    };
    for item in data {
        match typed_other(item) {
            Some("library-songs") => match item.as_object().and_then(library_song_from) {
                Some(song) => page.songs.push(song),
                None => page.malformed += 1,
            },
            Some(_) => page.unsupported += 1,
            None => page.malformed += 1,
        }
    }
    page.next_offset = page_next(
        root,
        "/v1/me/library/songs",
        &["limit", "l"],
        offset,
        &filters,
    );
    Ok(page)
}

/// `GET /v1/me/library/albums`.
pub fn parse_library_albums(
    value: &Value,
    limit: u8,
    offset: u32,
    language: Option<&str>,
) -> Result<LibraryAlbumsPage, AppleJsonError> {
    parse_library_albums_at(value, "/v1/me/library/albums", limit, offset, language)
}

fn parse_library_albums_at(
    value: &Value,
    expected_path: &str,
    limit: u8,
    offset: u32,
    language: Option<&str>,
) -> Result<LibraryAlbumsPage, AppleJsonError> {
    let filters = NextFilters {
        limit: Some(limit),
        language,
        ..NextFilters::default()
    };
    let root = value.as_object().ok_or(AppleJsonError::NotAnObject)?;
    let data = root
        .get("data")
        .and_then(Value::as_array)
        .ok_or(AppleJsonError::WrongShape)?;
    if data.len() > MAX_ITEMS {
        return Err(AppleJsonError::TooManyItems);
    }
    let mut page = LibraryAlbumsPage {
        albums: Vec::new(),
        unsupported: 0,
        malformed: 0,
        next_offset: None,
        total: meta_total(root),
    };
    for item in data {
        match typed_other(item) {
            Some("library-albums") => match item.as_object().and_then(library_album_from) {
                Some(album) => page.albums.push(album),
                None => page.malformed += 1,
            },
            Some(_) => page.unsupported += 1,
            None => page.malformed += 1,
        }
    }
    page.next_offset = page_next(root, expected_path, &["limit", "l"], offset, &filters);
    Ok(page)
}

/// `GET /v1/me/library/artists`.
pub fn parse_library_artists(
    value: &Value,
    limit: u8,
    offset: u32,
    language: Option<&str>,
) -> Result<LibraryArtistsPage, AppleJsonError> {
    let filters = NextFilters {
        limit: Some(limit),
        language,
        include_catalog: true,
        ..NextFilters::default()
    };
    let root = value.as_object().ok_or(AppleJsonError::NotAnObject)?;
    let data = root
        .get("data")
        .and_then(Value::as_array)
        .ok_or(AppleJsonError::WrongShape)?;
    if data.len() > MAX_ITEMS {
        return Err(AppleJsonError::TooManyItems);
    }
    let mut page = LibraryArtistsPage {
        artists: Vec::new(),
        unsupported: 0,
        malformed: 0,
        next_offset: None,
        total: meta_total(root),
    };
    for item in data {
        match typed_other(item) {
            Some("library-artists") => match item.as_object().and_then(library_artist_from) {
                Some(artist) => page.artists.push(artist),
                None => page.malformed += 1,
            },
            Some(_) => page.unsupported += 1,
            None => page.malformed += 1,
        }
    }
    page.next_offset = page_next(
        root,
        "/v1/me/library/artists",
        &["limit", "l", "include"],
        offset,
        &filters,
    );
    Ok(page)
}

/// `GET /v1/me/library/artists/{id}/albums`: the documented library-artist `albums` relationship. Apple documents no
/// songs relationship on a library artist, so this view returns album cards only.
pub fn parse_library_artist_albums(
    value: &Value,
    artist_id: &str,
    limit: u8,
    offset: u32,
    language: Option<&str>,
) -> Result<LibraryAlbumsPage, AppleJsonError> {
    let path = format!("/v1/me/library/artists/{artist_id}/albums");
    parse_library_albums_at(value, &path, limit, offset, language)
}

/// `GET /v1/me/library/playlists`.
pub fn parse_library_playlists(
    value: &Value,
    limit: u8,
    offset: u32,
    language: Option<&str>,
) -> Result<LibraryPlaylistsPage, AppleJsonError> {
    let filters = NextFilters {
        limit: Some(limit),
        language,
        ..NextFilters::default()
    };
    let root = value.as_object().ok_or(AppleJsonError::NotAnObject)?;
    let data = root
        .get("data")
        .and_then(Value::as_array)
        .ok_or(AppleJsonError::WrongShape)?;
    if data.len() > MAX_ITEMS {
        return Err(AppleJsonError::TooManyItems);
    }
    let mut page = LibraryPlaylistsPage {
        playlists: Vec::new(),
        unsupported: 0,
        malformed: 0,
        next_offset: None,
        total: meta_total(root),
    };
    for item in data {
        match typed_other(item) {
            Some("library-playlists") => match item.as_object().and_then(library_playlist_from) {
                Some(playlist) => page.playlists.push(playlist),
                None => page.malformed += 1,
            },
            Some(_) => page.unsupported += 1,
            None => page.malformed += 1,
        }
    }
    page.next_offset = page_next(
        root,
        "/v1/me/library/playlists",
        &["limit", "l"],
        offset,
        &filters,
    );
    Ok(page)
}

/// `GET /v1/me/library/playlists/{id}/tracks`.
pub fn parse_library_playlist_tracks(
    value: &Value,
    playlist_id: &str,
    limit: u8,
    offset: u32,
    language: Option<&str>,
) -> Result<TrackPage, AppleJsonError> {
    let path = format!("/v1/me/library/playlists/{playlist_id}/tracks");
    let filters = NextFilters {
        limit: Some(limit),
        language,
        ..NextFilters::default()
    };
    parse_track_page(value, &path, &["limit", "l"], offset, &filters)
}

/// `GET /v1/me/library/albums/{id}/tracks`.
pub fn parse_library_album_tracks(
    value: &Value,
    album_id: &str,
    limit: u8,
    offset: u32,
    language: Option<&str>,
) -> Result<TrackPage, AppleJsonError> {
    let path = format!("/v1/me/library/albums/{album_id}/tracks");
    let filters = NextFilters {
        limit: Some(limit),
        language,
        ..NextFilters::default()
    };
    parse_track_page(value, &path, &["limit", "l"], offset, &filters)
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

/// One page of an artist's releases, excluding compilations.
#[derive(Debug)]
pub struct ArtistAlbumsPage {
    pub albums: Vec<ArtistRelease>,
    pub next_offset: Option<u32>,
}

#[derive(Debug)]
pub struct ArtistRelease {
    pub id: SourceId,
    pub released: Option<ReleaseDate>,
    pub single: bool,
}

pub fn parse_artist_albums(
    value: &Value,
    storefront: &str,
    artist: &str,
    limit: u8,
    offset: u32,
    language: Option<&str>,
) -> Result<ArtistAlbumsPage, AppleJsonError> {
    let path = format!("/v1/catalog/{storefront}/artists/{artist}/albums");
    let filters = NextFilters {
        limit: Some(limit),
        language,
        ..NextFilters::default()
    };
    let root = value.as_object().ok_or(AppleJsonError::NotAnObject)?;
    let data = root
        .get("data")
        .and_then(Value::as_array)
        .ok_or(AppleJsonError::WrongShape)?;
    if data.len() > MAX_ITEMS {
        return Err(AppleJsonError::TooManyItems);
    }
    let albums = data
        .iter()
        .filter_map(|item| {
            let obj = item.as_object()?;
            if typed_other(item) != Some("albums") {
                return None;
            }
            let attrs = obj.get("attributes")?.as_object()?;
            match attrs.get("isCompilation") {
                None | Some(Value::Null | Value::Bool(false)) => (),
                _ => return None,
            }
            let single = attrs
                .get("isSingle")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let album = album_from(obj)?;
            Some(ArtistRelease {
                id: album.id,
                released: release_of(attrs).1,
                single,
            })
        })
        .collect();
    let next_offset = page_next(root, &path, &["limit", "l"], offset, &filters);
    Ok(ArtistAlbumsPage {
        albums,
        next_offset,
    })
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

/// `GET /v1/catalog/{storefront}/genres`.
pub fn parse_genres(
    value: &Value,
    storefront: &str,
    limit: u8,
    offset: u32,
    language: Option<&str>,
) -> Result<GenresPage, AppleJsonError> {
    let filters = NextFilters {
        limit: Some(limit),
        language,
        ..NextFilters::default()
    };
    let root = value.as_object().ok_or(AppleJsonError::NotAnObject)?;
    let data = root
        .get("data")
        .and_then(Value::as_array)
        .ok_or(AppleJsonError::WrongShape)?;
    if data.len() > MAX_ITEMS {
        return Err(AppleJsonError::TooManyItems);
    }
    let mut page = GenresPage {
        genres: Vec::new(),
        unsupported: 0,
        malformed: 0,
        next_offset: None,
    };
    for item in data {
        let Some(kind) = typed_other(item) else {
            page.malformed += 1;
            continue;
        };
        if kind != "genres" {
            page.unsupported += 1;
            continue;
        }
        let Some(obj) = item.as_object() else {
            page.malformed += 1;
            continue;
        };
        let id = obj
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| is_apple_resource_id(s))
            .and_then(|s| SourceId::new(s).ok());
        let name = obj
            .get("attributes")
            .and_then(Value::as_object)
            .and_then(|attrs| clean_required(attrs, "name"));
        match (id, name) {
            (Some(id), Some(name)) => page.genres.push(Genre { id, name }),
            _ => page.malformed += 1,
        }
    }
    let path = format!("/v1/catalog/{storefront}/genres");
    page.next_offset = page_next(root, &path, &["limit", "l"], offset, &filters);
    Ok(page)
}

/// `GET /v1/catalog/{storefront}/charts?types=songs&chart=most-played`: songs from the most-played chart.
pub fn parse_charts(
    value: &Value,
    storefront: &str,
    genre: Option<&str>,
    limit: u8,
    offset: u32,
    language: Option<&str>,
) -> Result<TrackPage, AppleJsonError> {
    let filters = NextFilters {
        limit: Some(limit),
        language,
        types: Some(CHART_TYPES),
        chart: Some(CHART_NAME),
        genre,
        genre_filter: true,
        ..NextFilters::default()
    };
    let root = value.as_object().ok_or(AppleJsonError::NotAnObject)?;
    let results = root
        .get("results")
        .and_then(Value::as_object)
        .ok_or(AppleJsonError::WrongShape)?;
    let charts = results
        .get("songs")
        .and_then(Value::as_array)
        .ok_or(AppleJsonError::WrongShape)?;
    if charts.len() > MAX_ITEMS {
        return Err(AppleJsonError::TooManyItems);
    }
    let path = format!("/v1/catalog/{storefront}/charts");
    let extra = ["limit", "l", "types", "chart", "genre"];
    let mut page = TrackPage {
        tracks: Vec::new(),
        unplayable: 0,
        unsupported: 0,
        malformed: 0,
        next_offset: None,
    };
    let mut next: Option<u32> = None;
    let mut ambiguous_next = false;
    let mut total = 0usize;
    for chart in charts {
        let Some(obj) = chart.as_object() else {
            return Err(AppleJsonError::WrongShape);
        };
        match obj.get("chart") {
            None | Some(Value::Null) => {}
            Some(Value::String(label)) if label == "most-played" => {}
            Some(Value::String(_)) => continue,
            Some(_) => return Err(AppleJsonError::WrongShape),
        }
        let data = obj
            .get("data")
            .and_then(Value::as_array)
            .ok_or(AppleJsonError::WrongShape)?;
        total += data.len();
        if total > MAX_CHART_ITEMS {
            return Err(AppleJsonError::TooManyItems);
        }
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
        if let Some(found) = obj
            .get("next")
            .and_then(Value::as_str)
            .and_then(|next| browse_next_offset(next, &path, &extra, offset, &filters))
        {
            if next.is_some() {
                ambiguous_next = true;
            } else {
                next = Some(found);
            }
        }
    }
    page.next_offset = if ambiguous_next { None } else { next };
    Ok(page)
}
