//! FROZEN SHARED CONTRACT. Changes only through a separate PR to main.
//! Account boundary vocabulary used by core, auth, store, api, os and playback.

use crate::ids::StorefrontId;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WipeReason {
    SignOut,
    AccountChanged,
    AccountUnmatched,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AccountMatch {
    Confirmed,
    Different,
    /// Not enough evidence. Treated exactly like `Different` (fail closed).
    Unknown,
}

/// Evidence gathered after an authorization to decide whether the listener
/// is the same account as before. Apple exposes no stable account ID, so
/// this is a conservative comparison, never a guess from display names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountEvidence {
    pub storefront: StorefrontId,
    /// Opaque lowercase hex digest computed by banana-api. `None` if unknown.
    pub library_fingerprint: Option<String>,
}

impl AccountEvidence {
    pub fn compare(&self, newer: &AccountEvidence) -> AccountMatch {
        if self.storefront != newer.storefront {
            return AccountMatch::Different;
        }
        match (&self.library_fingerprint, &newer.library_fingerprint) {
            (Some(a), Some(b)) if a == b => AccountMatch::Confirmed,
            (Some(_), Some(_)) => AccountMatch::Different,
            _ => AccountMatch::Unknown,
        }
    }
}

/// Implemented by every component that holds account data. The app calls
/// all implementors, in the order fixed in the architecture spec, on wipe.
pub trait AccountScoped {
    fn wipe_account_state(&mut self, reason: WipeReason);
}
