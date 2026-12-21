//! Add-on artist and album/playlist (collection) browse types and validation.
//!
//! Nothing an add-on sends reaches the page until checked and cleaned here: text is sanitized with [`PlainText`],
//! SoundCloud user and set permalinks are canonicalized, and raw remote artwork URLs are not passed to the page: the
//! host downloads those pictures and names them by its own local paths (`providerBrowseArt`).

use banana_core::track::PlainText;
use serde::{Deserialize, Serialize};

const MAX_ID_BYTES: usize = 200;
const MAX_TEXT_BYTES: usize = 512;
const MAX_DESCRIPTION_BYTES: usize = 1000;
const MAX_PERMALINK_BYTES: usize = 512;
pub const MAX_REF_BYTES: usize = 500;
/// The longest cursor for the next page of an artist's tracks, in bytes.
pub const MAX_CURSOR_BYTES: usize = 400;
pub const MAX_COLLECTIONS: usize = 50;

const RESERVED_OWNERS: [&str; 9] = [
    "discover", "search", "you", "pages", "settings", "upload", "stream", "charts", "stations",
];

/// What kind of collection a provider set represents.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CollectionKind {
    Album,
    Ep,
    Single,
    Playlist,
}

/// Public profile metadata for an artist as an add-on sends it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddonArtist {
    pub id: String,
    pub name: String,
    pub permalink: String,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub location: Option<String>,
    #[serde(default)]
    pub followers_count: Option<u64>,
    #[serde(default)]
    pub track_count: Option<u64>,
    #[serde(default)]
    pub playlist_count: Option<u64>,
    #[serde(default)]
    pub verified: Option<bool>,
}

/// Summary of an album or playlist on an artist page as an add-on sends it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddonCollectionSummary {
    pub id: String,
    pub title: String,
    pub kind: CollectionKind,
    pub artist: String,
    pub permalink: String,
    #[serde(default)]
    pub artwork_url: Option<String>,
    #[serde(default)]
    pub release_year: Option<String>,
    #[serde(default)]
    pub track_count: Option<u32>,
}

/// Full album or playlist metadata as an add-on sends it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddonCollection {
    pub id: String,
    pub title: String,
    pub kind: CollectionKind,
    pub artist: String,
    #[serde(default)]
    pub artist_permalink: Option<String>,
    pub permalink: String,
    #[serde(default)]
    pub artwork_url: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub release_year: Option<String>,
    #[serde(default)]
    pub track_count: Option<u32>,
}

/// Sanitized artist view sent to the page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderArtistView {
    pub id: String,
    pub name: PlainText,
    pub permalink: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<PlainText>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<PlainText>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub followers_count: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track_count: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playlist_count: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verified: Option<bool>,
}

/// Sanitized collection summary sent to the page inside an artist answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderCollectionSummaryView {
    pub id: String,
    pub title: PlainText,
    pub kind: CollectionKind,
    pub artist: PlainText,
    pub permalink: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_year: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track_count: Option<u32>,
}

/// Sanitized collection metadata sent to the page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderCollectionView {
    pub id: String,
    pub title: PlainText,
    pub kind: CollectionKind,
    pub artist: PlainText,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artist_permalink: Option<String>,
    pub permalink: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<PlainText>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_year: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track_count: Option<u32>,
}

/// Whether `value` may stand for where the next page of an artist's tracks starts: a word of the add-on's own that the page
/// hands back unchanged (`artistTracks`). Printable ASCII without quotes or angle brackets, so it can travel in any
/// message.
pub fn is_cursor(value: &str) -> bool {
    (1..=MAX_CURSOR_BYTES).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_graphic() && !matches!(b, b'<' | b'>' | b'"' | b'\''))
}

/// Whether `value` is a syntactically valid browse reference (permalink or provider id) from the page.
pub fn is_browse_ref(value: &str) -> bool {
    let trimmed = value.trim();
    (1..=MAX_REF_BYTES).contains(&trimmed.len())
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_graphic() && !matches!(b, b'<' | b'>' | b'"' | b'\''))
}

fn item_id(value: &str) -> bool {
    (1..=MAX_ID_BYTES).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'.' | b'_' | b'/' | b'-'))
}

fn clean_text(value: &str, max_bytes: usize) -> Option<PlainText> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > max_bytes {
        return None;
    }
    let clean = PlainText::sanitize(trimmed);
    (!clean.as_str().is_empty()).then_some(clean)
}

fn clean_year(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.len() == 4
        && trimmed.bytes().all(|b| b.is_ascii_digit())
        && let Ok(year) = trimmed.parse::<u32>()
        && (1900..=2100).contains(&year)
    {
        return Some(trimmed.to_owned());
    }
    None
}

fn is_slug(part: &str) -> bool {
    !part.is_empty()
        && part
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn parse_https_url(input: &str) -> Option<(&str, &str)> {
    let raw = input.trim();
    if raw.is_empty() || raw.len() > MAX_PERMALINK_BYTES {
        return None;
    }
    let rest = raw
        .strip_prefix("https://")
        .or_else(|| raw.strip_prefix("http://"))?;
    let (authority, path_and_more) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    if authority.is_empty() || authority.contains('@') || authority.contains(':') {
        return None;
    }
    let path = path_and_more.split(['?', '#']).next().unwrap_or("/");
    Some((authority, path))
}

/// Canonical SoundCloud user permalink: `https://soundcloud.com/<owner>`.
pub fn canonical_soundcloud_user(input: &str) -> Option<String> {
    let (host, path) = parse_https_url(input)?;
    let lower = host.to_ascii_lowercase();
    if !matches!(
        lower.as_str(),
        "soundcloud.com" | "www.soundcloud.com" | "m.soundcloud.com"
    ) {
        return None;
    }
    let owner = path.trim_end_matches('/').strip_prefix('/')?;
    if owner.contains('/') || !is_slug(owner) || RESERVED_OWNERS.contains(&owner) {
        return None;
    }
    Some(format!("https://soundcloud.com/{owner}"))
}

/// Canonical SoundCloud set (album/playlist) permalink: `https://soundcloud.com/<owner>/sets/<slug>`.
pub fn canonical_soundcloud_set(input: &str) -> Option<String> {
    let (host, path) = parse_https_url(input)?;
    let lower = host.to_ascii_lowercase();
    if !matches!(
        lower.as_str(),
        "soundcloud.com" | "www.soundcloud.com" | "m.soundcloud.com"
    ) {
        return None;
    }
    let rest = path.trim_end_matches('/').strip_prefix('/')?;
    let parts: Vec<&str> = rest.split('/').collect();
    if parts.len() != 3 || parts[1] != "sets" {
        return None;
    }
    let (owner, slug) = (parts[0], parts[2]);
    if !is_slug(owner) || !is_slug(slug) || RESERVED_OWNERS.contains(&owner) {
        return None;
    }
    Some(format!("https://soundcloud.com/{owner}/sets/{slug}"))
}

fn generic_https_permalink(input: &str) -> Option<String> {
    let raw = input.trim();
    if !raw.starts_with("https://") || raw.len() > MAX_PERMALINK_BYTES {
        return None;
    }
    if raw
        .bytes()
        .all(|b| b.is_ascii_graphic() && !matches!(b, b'<' | b'>' | b'"' | b'\''))
    {
        Some(raw.to_owned())
    } else {
        None
    }
}

/// Checks and cleans an add-on's artist metadata for the page.
pub fn to_artist_view(source: &str, artist: &AddonArtist) -> Option<ProviderArtistView> {
    if !item_id(&artist.id) {
        return None;
    }
    let name = clean_text(&artist.name, MAX_TEXT_BYTES)?;
    let permalink = match source {
        "soundcloud" => canonical_soundcloud_user(&artist.permalink)?,
        _ => generic_https_permalink(&artist.permalink)?,
    };
    Some(ProviderArtistView {
        id: artist.id.clone(),
        name,
        permalink,
        description: artist
            .description
            .as_deref()
            .and_then(|s| clean_text(s, MAX_DESCRIPTION_BYTES)),
        location: artist
            .location
            .as_deref()
            .and_then(|s| clean_text(s, MAX_TEXT_BYTES)),
        followers_count: artist.followers_count,
        track_count: artist.track_count,
        playlist_count: artist.playlist_count,
        verified: artist.verified,
    })
}

/// Checks and cleans a collection summary for an artist page.
pub fn to_collection_summary_view(
    source: &str,
    summary: &AddonCollectionSummary,
) -> Option<ProviderCollectionSummaryView> {
    if !item_id(&summary.id) {
        return None;
    }
    let title = clean_text(&summary.title, MAX_TEXT_BYTES)?;
    let artist = clean_text(&summary.artist, MAX_TEXT_BYTES)?;
    let permalink = match source {
        "soundcloud" => canonical_soundcloud_set(&summary.permalink)?,
        _ => generic_https_permalink(&summary.permalink)?,
    };
    Some(ProviderCollectionSummaryView {
        id: summary.id.clone(),
        title,
        kind: summary.kind,
        artist,
        permalink,
        release_year: summary.release_year.as_deref().and_then(clean_year),
        track_count: summary.track_count,
    })
}

/// Checks and cleans full collection metadata for a collection page.
pub fn to_collection_view(
    source: &str,
    collection: &AddonCollection,
) -> Option<ProviderCollectionView> {
    if !item_id(&collection.id) {
        return None;
    }
    let title = clean_text(&collection.title, MAX_TEXT_BYTES)?;
    let artist = clean_text(&collection.artist, MAX_TEXT_BYTES)?;
    let permalink = match source {
        "soundcloud" => canonical_soundcloud_set(&collection.permalink)?,
        _ => generic_https_permalink(&collection.permalink)?,
    };
    let artist_permalink = collection
        .artist_permalink
        .as_deref()
        .and_then(|raw| match source {
            "soundcloud" => canonical_soundcloud_user(raw),
            _ => generic_https_permalink(raw),
        });
    Some(ProviderCollectionView {
        id: collection.id.clone(),
        title,
        kind: collection.kind,
        artist,
        artist_permalink,
        permalink,
        description: collection
            .description
            .as_deref()
            .and_then(|s| clean_text(s, MAX_DESCRIPTION_BYTES)),
        release_year: collection.release_year.as_deref().and_then(clean_year),
        track_count: collection.track_count,
    })
}
