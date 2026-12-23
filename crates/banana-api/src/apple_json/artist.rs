//! Artist pages and their albums, similar artists and latest release.

use super::*;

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
    /// An optional motion header from `editorialVideo`.
    pub motion: Option<AppleArtistMotion>,
    /// At most [`MAX_ARTIST_SONGS`], in Apple's order. A song that came without its artists has none here: it may
    /// have more than this artist.
    pub songs: Vec<AppleSong>,
    /// At most [`MAX_ARTIST_ALBUMS`], in Apple's order.
    pub albums: Vec<AppleAlbum>,
    /// The `latest-release` view's album. When Apple has none (it only lists a release it still counts as recent), the
    /// newest of `albums` by release date, and `None` when none of them has a full date.
    pub latest: Option<AppleAlbum>,
    /// At most [`MAX_ARTIST_SIMILAR`] artists of the `similar-artists` view, never the artist itself.
    pub similar: Vec<AppleSimilarArtist>,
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
        // A song that names this artist without its name gets the page's name. One that came without its artists gets
        // none: crediting this artist alone would leave a guest's name dead.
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
        motion: editorial_motion_of(attrs),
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
pub(super) fn view_data(view: Option<&Map<String, Value>>) -> Option<&Vec<Value>> {
    view.and_then(|v| v.get("data")).and_then(Value::as_array)
}

/// One item of the `similar-artists` view. A wrong type, a bad id or a missing name drops the item.
pub(super) fn similar_artist(item: &Value) -> Option<AppleSimilarArtist> {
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

/// `GET /v1/catalog/{storefront}/artists?ids=...`: the name and picture of several artists. An id that is no artist is
/// missing from Apple's answer, and an item that does not parse is left out.
pub fn parse_artists(value: &Value) -> Result<Vec<AppleSimilarArtist>, AppleJsonError> {
    let root = value.as_object().ok_or(AppleJsonError::NotAnObject)?;
    let data = root
        .get("data")
        .and_then(Value::as_array)
        .ok_or(AppleJsonError::WrongShape)?;
    if data.len() > MAX_ITEMS {
        return Err(AppleJsonError::TooManyItems);
    }
    Ok(data.iter().filter_map(similar_artist).collect())
}

/// The year, and the whole date when all three parts are there, of a `releaseDate` (`YYYY-MM-DD`, or only `YYYY` for some old
/// records).
pub(super) fn release_of(attrs: &Map<String, Value>) -> (Option<u16>, Option<ReleaseDate>) {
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
pub(super) fn days_in_month(year: u16, month: u16) -> u16 {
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

/// One album of an artist's `full-albums` view. A wrong type, a bad id or a missing name drops the item.
pub(super) fn album(item: &Value) -> Option<AppleAlbum> {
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

/// One page of an artist's singles and EPs, `GET /v1/catalog/{storefront}/artists/{id}/view/singles`. Anything that is not a
/// catalog album is left out.
pub fn parse_artist_singles(
    value: &Value,
    storefront: &str,
    artist: &str,
    limit: u8,
    offset: u32,
) -> Result<BrowsePage, AppleJsonError> {
    artist_view_albums(value, storefront, artist, "singles", limit, offset)
}

/// One page of the albums by other artists that this artist appears on,
/// `GET /v1/catalog/{storefront}/artists/{id}/view/appears-on-albums`. Anything that is not a catalog album is left out.
pub fn parse_artist_appears_on(
    value: &Value,
    storefront: &str,
    artist: &str,
    limit: u8,
    offset: u32,
) -> Result<BrowsePage, AppleJsonError> {
    artist_view_albums(
        value,
        storefront,
        artist,
        "appears-on-albums",
        limit,
        offset,
    )
}

fn artist_view_albums(
    value: &Value,
    storefront: &str,
    artist: &str,
    view: &str,
    limit: u8,
    offset: u32,
) -> Result<BrowsePage, AppleJsonError> {
    let filters = NextFilters {
        limit: Some(limit),
        ..NextFilters::default()
    };
    let mut page = parse_browse_page(
        value,
        &format!("/v1/catalog/{storefront}/artists/{artist}/view/{view}"),
        &["limit", "l"],
        offset,
        &filters,
    )?;
    let read = page.items.len();
    page.items
        .retain(|item| matches!(item, BrowseItem::Album(_)));
    page.unsupported += read - page.items.len();
    Ok(page)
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
