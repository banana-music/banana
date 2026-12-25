//! Add-on artist and album/playlist (collection) browse types and validation.
//!
//! Nothing an add-on sends reaches the page until checked and cleaned here: text is sanitized with [`PlainText`],
//! every known source has its own rule for ids and permalinks (see [`browse_ref`]), and raw remote artwork URLs are not
//! passed to the page: the host downloads those pictures and names them by its own local paths (`providerBrowseArt`).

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
/// The most releases of others on an artist's page (`appearsOn`), beside [`MAX_COLLECTIONS`] of the artist's own.
pub const MAX_APPEARS_ON: usize = 20;
/// The most credited artists one track or collection may name.
pub const MAX_CREDITS: usize = 20;
/// A Spotify id is always this many letters and digits.
const SPOTIFY_ID_CHARS: usize = 22;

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

/// The two kinds of page an add-on with `browse` serves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowseKind {
    Artist,
    Collection,
}

/// One credited artist of a track or collection as an add-on sends it: the reference that opens the artist's page, and the
/// name as credited.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddonCredit {
    pub id: String,
    pub name: String,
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
    /// The wide picture of the artist's own page. Needs `artistBanner` in [`crate::FEATURES`]. Only an artist's page shows
    /// it, and any other answer may leave it in.
    #[serde(default)]
    pub banner_url: Option<String>,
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
    /// The day it came out: `YYYY-MM-DD`, or only the month or year. Needs `releaseDate` in [`crate::FEATURES`].
    #[serde(default)]
    pub release_date: Option<String>,
    #[serde(default)]
    pub track_count: Option<u32>,
    /// On an artist's page: a release of someone else that this artist is on. Needs `appearsOn` in [`crate::FEATURES`],
    /// and is refused in any other answer.
    #[serde(default)]
    pub appears_on: bool,
    /// The credited artists. Needs `artists` in [`crate::FEATURES`].
    #[serde(default)]
    pub artists: Vec<AddonCredit>,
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
    /// The day it came out: `YYYY-MM-DD`, or only the month or year. Needs `releaseDate` in [`crate::FEATURES`].
    #[serde(default)]
    pub release_date: Option<String>,
    #[serde(default)]
    pub track_count: Option<u32>,
    /// The credited artists. Needs `artists` in [`crate::FEATURES`].
    #[serde(default)]
    pub artists: Vec<AddonCredit>,
}

/// A credited artist sent to the page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProviderCredit {
    pub id: String,
    pub name: PlainText,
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
    /// The artist's page has a wide picture, which comes after its answer like the other pictures.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub banner: bool,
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
    pub release_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track_count: Option<u32>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub appears_on: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub artists: Vec<ProviderCredit>,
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
    pub release_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track_count: Option<u32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub artists: Vec<ProviderCredit>,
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

/// The 22 character id in `spotify:<kind>:<id>`, or `None` for anything else.
pub(crate) fn spotify_id<'a>(uri: &'a str, kind: &str) -> Option<&'a str> {
    let id = uri
        .strip_prefix("spotify:")?
        .strip_prefix(kind)?
        .strip_prefix(':')?;
    (id.len() == SPOTIFY_ID_CHARS && id.bytes().all(|b| b.is_ascii_alphanumeric())).then_some(id)
}

/// The page reference `value` in the form an add-on of `source` is asked with, or `None` when it cannot name a page of that
/// source. Spotify pages are named by `spotify:artist:<id>`, `spotify:album:<id>` and `spotify:playlist:<id>` only. The other sources keep the
/// check every reference has passed already ([`is_browse_ref`]).
pub fn browse_ref(source: &str, kind: BrowseKind, value: &str) -> Option<String> {
    let value = value.trim();
    let ok = match (source, kind) {
        ("spotify", BrowseKind::Artist) => spotify_id(value, "artist").is_some(),
        ("spotify", BrowseKind::Collection) => {
            spotify_id(value, "album").is_some() || spotify_id(value, "playlist").is_some()
        }
        _ => is_browse_ref(value),
    };
    ok.then(|| value.to_owned())
}

/// The permalink to show for an artist of `source`. For Spotify it has to be the public page of that very `id`.
fn artist_permalink(source: &str, id: &str, raw: &str) -> Option<String> {
    match source {
        "soundcloud" => canonical_soundcloud_user(raw),
        "spotify" => spotify_page("artist", id, raw),
        _ => generic_https_permalink(raw),
    }
}

/// The same for an album or playlist. On Spotify EPs and singles are albums too, and a playlist has a page of its own.
fn collection_permalink(source: &str, id: &str, raw: &str) -> Option<String> {
    match source {
        "soundcloud" => canonical_soundcloud_set(raw),
        "spotify" if spotify_id(id, "playlist").is_some() => spotify_page("playlist", id, raw),
        "spotify" => spotify_page("album", id, raw),
        _ => generic_https_permalink(raw),
    }
}

/// Whether the kind fits the id: a Spotify playlist is a playlist and an album is never one. Other sources say what they are.
fn kind_fits(source: &str, id: &str, kind: CollectionKind) -> bool {
    source != "spotify"
        || (spotify_id(id, "playlist").is_some() == (kind == CollectionKind::Playlist))
}

fn spotify_page(kind: &str, uri: &str, raw: &str) -> Option<String> {
    let page = format!("https://open.spotify.com/{kind}/{}", spotify_id(uri, kind)?);
    (raw == page).then_some(page)
}

/// The credits of a track or collection that name an artist page of `source`, in the add-on's order. SoundCloud's page is
/// found from the permalink, so it has none.
pub fn to_credits(source: &str, credits: &[AddonCredit]) -> Vec<ProviderCredit> {
    credits
        .iter()
        .filter_map(|credit| {
            let ok = match source {
                "soundcloud" => false,
                "spotify" => spotify_id(&credit.id, "artist").is_some(),
                _ => item_id(&credit.id),
            };
            let name = clean_text(&credit.name, MAX_TEXT_BYTES).filter(|_| ok)?;
            Some(ProviderCredit {
                id: credit.id.clone(),
                name,
            })
        })
        .collect()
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

/// `YYYY`, `YYYY-MM` or `YYYY-MM-DD`, when that day exists.
pub(crate) fn clean_date(value: &str) -> Option<String> {
    let mut parts = value.split('-');
    let year = clean_year(parts.next()?)?;
    let mut number = |max: u32| match parts.next() {
        None => Some(None),
        Some(part) if part.len() == 2 && part.bytes().all(|b| b.is_ascii_digit()) => part
            .parse()
            .ok()
            .filter(|n| (1..=max).contains(n))
            .map(Some),
        Some(_) => None,
    };
    let (month, day) = (number(12)?, number(31)?);
    if parts.next().is_some() {
        return None;
    }
    let year_number: u32 = year.parse().ok()?;
    let leap = year_number % 4 == 0 && (year_number % 100 != 0 || year_number % 400 == 0);
    let days = match month {
        Some(4 | 6 | 9 | 11) => 30,
        Some(2) if leap => 29,
        Some(2) => 28,
        _ => 31,
    };
    (value.len() <= 10 && day.is_none_or(|day| day <= days)).then(|| value.to_owned())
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
    let permalink = artist_permalink(source, &artist.id, &artist.permalink)?;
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
        banner: false,
    })
}

/// Checks and cleans a collection summary for an artist page.
pub fn to_collection_summary_view(
    source: &str,
    summary: &AddonCollectionSummary,
) -> Option<ProviderCollectionSummaryView> {
    if !item_id(&summary.id) || !kind_fits(source, &summary.id, summary.kind) {
        return None;
    }
    let title = clean_text(&summary.title, MAX_TEXT_BYTES)?;
    let artist = clean_text(&summary.artist, MAX_TEXT_BYTES)?;
    let permalink = collection_permalink(source, &summary.id, &summary.permalink)?;
    Some(ProviderCollectionSummaryView {
        id: summary.id.clone(),
        title,
        kind: summary.kind,
        artist,
        permalink,
        release_year: summary.release_year.as_deref().and_then(clean_year),
        release_date: summary.release_date.as_deref().and_then(clean_date),
        track_count: summary.track_count,
        appears_on: summary.appears_on,
        artists: to_credits(source, &summary.artists),
    })
}

/// Checks and cleans full collection metadata for a collection page.
pub fn to_collection_view(
    source: &str,
    collection: &AddonCollection,
) -> Option<ProviderCollectionView> {
    if !item_id(&collection.id) || !kind_fits(source, &collection.id, collection.kind) {
        return None;
    }
    let title = clean_text(&collection.title, MAX_TEXT_BYTES)?;
    let artist = clean_text(&collection.artist, MAX_TEXT_BYTES)?;
    let permalink = collection_permalink(source, &collection.id, &collection.permalink)?;
    let artists = to_credits(source, &collection.artists);
    let artist_permalink = collection.artist_permalink.as_deref().and_then(|raw| {
        // The link has to be the page of the first credited artist where the source names pages by id.
        let id = artists.first().map_or("", |credit| credit.id.as_str());
        artist_permalink(source, id, raw)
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
        release_date: collection.release_date.as_deref().and_then(clean_date),
        track_count: collection.track_count,
        artists,
    })
}
