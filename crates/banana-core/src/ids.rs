//! FROZEN SHARED CONTRACT. Changes only through a separate PR to main.
//! Identity vocabulary shared by every Banana crate.

use serde::{Deserialize, Serialize};
use std::fmt;

/// Session-unique identifier of ONE queue occurrence. Never reused, never
/// derived from a title or a row number. Allocated only by `EntryIdAllocator`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EntryId(u64);

impl EntryId {
    /// For IPC decoding and test fixtures only. Production code allocates.
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// Monotonic allocator. Starts at 1. One allocator per signed-in session;
/// it is replaced (not reset) on account wipe so old IDs can never collide.
#[derive(Debug)]
pub struct EntryIdAllocator {
    next: u64,
}

impl EntryIdAllocator {
    pub const fn new() -> Self {
        Self { next: 1 }
    }
    pub fn allocate(&mut self) -> EntryId {
        let id = EntryId(self.next);
        self.next = self.next.checked_add(1).expect("EntryId space exhausted");
        id
    }
}

impl Default for EntryIdAllocator {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum IdError {
    #[error("identifier is empty")]
    Empty,
    #[error("identifier is longer than {max} bytes")]
    TooLong { max: usize },
    #[error("identifier contains a character outside printable ASCII")]
    InvalidChar,
}

pub const MAX_ID_BYTES: usize = 128;

fn validate_id(s: &str) -> Result<(), IdError> {
    if s.is_empty() {
        return Err(IdError::Empty);
    }
    if s.len() > MAX_ID_BYTES {
        return Err(IdError::TooLong { max: MAX_ID_BYTES });
    }
    if !s.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(IdError::InvalidChar);
    }
    Ok(())
}

macro_rules! string_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            pub fn new(s: impl Into<String>) -> Result<Self, IdError> {
                let s = s.into();
                validate_id(&s)?;
                Ok(Self(s))
            }
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = IdError;
            fn try_from(s: String) -> Result<Self, IdError> {
                Self::new(s)
            }
        }

        impl From<$name> for String {
            fn from(v: $name) -> String {
                v.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

string_id!(
    /// Apple Music catalog song ID (identifies a recording).
    CatalogId
);
string_id!(
    /// Apple Music library item ID (for example `i.AbC123`).
    LibraryId
);
string_id!(
    /// Apple storefront code (the account's regional catalog), for example `us`.
    StorefrontId
);
string_id!(
    /// Opaque local account handle. Never an Apple user token or e-mail.
    AccountId
);
string_id!(
    /// Apple ID of a playlist, album or other collection.
    SourceId
);

/// How a recording is identified for overlap checks.
/// Rule: `Catalog` whenever Apple supplies a catalog ID (including library
/// items that map to the catalog); `LibraryUpload` only when it does not.
/// Never constructed from titles, artists, durations or row numbers.
/// JSON: `{"catalog":"123"}` or `{"libraryUpload":"i.AbC"}`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrackIdentity {
    Catalog(CatalogId),
    LibraryUpload(LibraryId),
}

impl TrackIdentity {
    /// Returns `None` when Apple supplied neither ID. Such an item must be
    /// rejected at the API boundary and never enter the queue.
    pub fn from_apple(catalog: Option<CatalogId>, library: Option<LibraryId>) -> Option<Self> {
        match (catalog, library) {
            (Some(c), _) => Some(Self::Catalog(c)),
            (None, Some(l)) => Some(Self::LibraryUpload(l)),
            (None, None) => None,
        }
    }
}
