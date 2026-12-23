//! Home recommendations, recently played, heavy rotation and recently added.

use super::*;

/// One recommendation group with its nested contents parsed as mixed items.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecommendationGroup {
    pub id: SourceId,
    pub title: PlainText,
    /// What the title names, when Apple gives exactly one catalog id for it: the artist of a "More from" group, for one.
    /// Apple does not say what kind of thing it is.
    pub title_content: Option<CatalogId>,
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

pub(super) fn recommendation_group(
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
    let title_content = match title_obj.get("contentIds").and_then(Value::as_array) {
        Some(ids) if ids.len() == 1 => ids[0]
            .as_str()
            .filter(|id| is_catalog_song_id(id))
            .and_then(|id| CatalogId::new(id).ok()),
        _ => None,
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
        title_content,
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
