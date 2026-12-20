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

mod account;
mod artist;
mod artwork;
mod browse;
mod charts;
mod fields;
mod library;
mod recommendations;
mod search;
mod songs;

pub use self::{
    account::*, artist::*, artwork::*, browse::*, charts::*, fields::*, library::*,
    recommendations::*, search::*, songs::*,
};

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
