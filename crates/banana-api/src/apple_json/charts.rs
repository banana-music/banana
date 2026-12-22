//! Genres and charts.

use super::*;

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
        total: None,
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
