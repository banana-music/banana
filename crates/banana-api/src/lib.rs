//! banana-api: Apple catalog and library client traits, MockAppleCatalog, library loader. Lane: Orca.

mod editorial;
mod loader;
mod mock;
mod storefront;

pub mod apple_json;
#[cfg(test)]
mod apple_json_tests;
pub mod soundcloud;
#[cfg(test)]
mod tests;

pub use editorial::editorial_to_plain;
pub use loader::{LibraryLoader, LoaderAction, LoaderState};
pub use mock::MockAppleCatalog;
pub use storefront::{StorefrontChange, StorefrontTracker};

use banana_core::ids::StorefrontId;
use banana_core::track::{SourceRef, TrackMeta};

/// Maximum byte length of an opaque page cursor path.
pub const MAX_CURSOR_BYTES: usize = 512;
/// Required prefix of every opaque page cursor path.
pub const CURSOR_PREFIX: &str = "/v1/";

/// Opaque Apple `next` path. Must start with `/v1/` and be at most 512 bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageCursor(String);

impl PageCursor {
    pub fn new(path: &str) -> Result<Self, ApiError> {
        if !path.starts_with(CURSOR_PREFIX) || path.len() > MAX_CURSOR_BYTES {
            return Err(ApiError::Decode);
        }
        if path.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err(ApiError::Decode);
        }
        Ok(Self(path.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// One page of results and the cursor for the next page, if any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next: Option<PageCursor>,
}

/// Boundary errors. Display strings carry no payload values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ApiError {
    #[error("rate limited")]
    RateLimited { retry_after_ms: Option<u64> },
    #[error("server error")]
    Server { status: u16 },
    #[error("not authorized")]
    Unauthorized,
    #[error("forbidden")]
    Forbidden,
    #[error("not found")]
    NotFound,
    #[error("item has neither catalog nor library id")]
    MissingIdentity,
    #[error("response could not be decoded")]
    Decode,
    #[error("offline")]
    Offline,
    #[error("cancelled")]
    Cancelled,
}

/// Catalog side of the Apple Music API.
pub trait AppleCatalog {
    fn storefront(&self) -> Result<StorefrontId, ApiError>;
    fn search_songs(
        &self,
        storefront: &StorefrontId,
        term: &str,
        limit: u8,
        offset: u32,
    ) -> Result<Page<TrackMeta>, ApiError>;
    fn collection_tracks(
        &self,
        storefront: &StorefrontId,
        source: &SourceRef,
        cursor: Option<&PageCursor>,
    ) -> Result<Page<TrackMeta>, ApiError>;
}

/// Library side of the Apple Music API.
pub trait AppleLibrary {
    fn library_songs(
        &self,
        cursor: Option<&PageCursor>,
        limit: u16,
    ) -> Result<Page<TrackMeta>, ApiError>;
    /// Digest of the first 25 library song IDs in API order. Stable only within
    /// one process (queue state never outlives the process). None if empty.
    fn library_fingerprint(&self) -> Result<Option<String>, ApiError>;
}
