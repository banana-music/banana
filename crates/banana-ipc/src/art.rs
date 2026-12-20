//! Covers by opaque token: which queue entry has which cover, what the page shows now, and what it could not show.
//!
//! The page never names an address, a provider id or a title here. It names a token the host gave it, and the host answers
//! with a state and, while it holds the picture, a local `/art/` path. Nothing here formats a token or a path in `Debug`.

use crate::{IpcError, is_art_route};
use banana_core::ids::{CatalogId, EntryId};
use serde::{Deserialize, Serialize};
use std::fmt;

/// The most records in one message, either way.
pub const MAX_ART_RECORDS: usize = 64;

/// An unguessable name of one cover for this session: 32 lowercase hex digits.
#[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ArtTokenText(String);

impl ArtTokenText {
    pub fn from_bytes(raw: [u8; 16]) -> Self {
        Self(format!("{:032x}", u128::from_be_bytes(raw)))
    }

    pub fn bytes(&self) -> [u8; 16] {
        u128::from_str_radix(&self.0, 16)
            .unwrap_or_default()
            .to_be_bytes()
    }
}

impl TryFrom<String> for ArtTokenText {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let valid = text.len() == 32
            && text
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        valid.then_some(Self(text)).ok_or("invalid art token")
    }
}

impl From<ArtTokenText> for String {
    fn from(token: ArtTokenText) -> Self {
        token.0
    }
}

impl fmt::Debug for ArtTokenText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ArtToken(..)")
    }
}

/// Where a cover stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ArtStatus {
    /// Known, and not downloaded: nobody needs it, or Apple has not named its picture yet.
    Registered,
    Requested,
    /// Needed, and waiting for room. With `retry_ms` the page has to ask again after that time.
    Deferred,
    /// Held: `art_url` is its local path.
    Ready,
    /// Apple named no picture.
    Absent,
    /// The picture can't be used, for this session.
    Rejected,
    /// The token or revision is no longer current.
    Stale,
    /// The download failed. `retry_ms` says when it may be asked for again.
    Failed,
}

/// One cover as the page may know it.
#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtRecord {
    pub token: ArtTokenText,
    /// Rises when Apple names another picture for the same item.
    pub revision: u32,
    pub state: ArtStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub art_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_ms: Option<u32>,
}

impl fmt::Debug for ArtRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ArtRecord")
            .field("revision", &self.revision)
            .field("state", &self.state)
            .field("held", &self.art_url.is_some())
            .finish_non_exhaustive()
    }
}

/// The cover of one queue entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct QueueArtBinding {
    pub entry: EntryId,
    pub art: ArtRecord,
}

/// The page whose items a cover message names. Each one is a page the host sent and still holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ArtPage {
    /// A Home, Library, list or catalog search page, by the collection it belongs to.
    Browse {
        generation: u64,
        collection: crate::CollectionScope,
    },
    /// The answer to the `appleSearch` message with this id.
    Search { query: u32 },
    /// The answer to the `appleArtist` message with this id.
    Artist { request: u32 },
}

/// Which item of an [`ArtPage`] a cover is for.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ArtSlot {
    /// A browse row or card: the key it carried, and its occurrence key or reference id.
    Item {
        key: crate::AppleBrowseArtKey,
        id: String,
    },
    /// A picture of an artist page, or (as a song) a search result.
    Picture {
        role: crate::ArtistArtKind,
        id: CatalogId,
    },
}

/// The cover of one item of a page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PageArtBinding {
    pub slot: ArtSlot,
    pub art: ArtRecord,
}

/// How much the page needs a cover. It can't claim the urgency of the playing or next songs: the host knows its own queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ArtVisibility {
    Visible,
    /// Just outside what is on screen.
    Near,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArtWant {
    pub token: ArtTokenText,
    pub revision: u32,
    pub visibility: ArtVisibility,
}

/// One change of what the page shows. `subscription` names one life of the page: a new one releases what the old one asked
/// for. `sequence` rises with every change, so a late one can't undo a newer one.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppleArtDemand {
    pub generation: u32,
    pub subscription: u32,
    pub sequence: u32,
    pub add: Vec<ArtWant>,
    pub remove: Vec<ArtTokenText>,
}

impl AppleArtDemand {
    pub(crate) fn validate(&self) -> Result<(), IpcError> {
        if self.add.len() + self.remove.len() > MAX_ART_RECORDS {
            return Err(IpcError::Bounds);
        }
        Ok(())
    }
}

/// The page could not show the picture at `art_url`, a local path it was given for this token.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppleArtMiss {
    pub generation: u32,
    pub token: ArtTokenText,
    pub revision: u32,
    pub art_url: String,
}

impl AppleArtMiss {
    pub(crate) fn validate(&self) -> Result<(), IpcError> {
        if is_art_route(&self.art_url) {
            Ok(())
        } else {
            Err(IpcError::Bounds)
        }
    }
}

impl fmt::Debug for AppleArtMiss {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AppleArtMiss")
    }
}
