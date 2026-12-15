//! In-memory local likes. Never persisted.

use banana_core::account::{AccountScoped, WipeReason};
use banana_core::ids::TrackIdentity;
use std::collections::BTreeSet;

/// Local "liked" set keyed by track identity only.
#[derive(Debug, Default)]
pub struct LocalLikes {
    liked: BTreeSet<TrackIdentity>,
}

impl LocalLikes {
    /// Adds the track when absent, removes it when present. Returns whether the
    /// track is liked afterwards.
    pub fn toggle(&mut self, id: &TrackIdentity) -> bool {
        if self.liked.remove(id) {
            false
        } else {
            self.liked.insert(id.clone());
            true
        }
    }

    pub fn contains(&self, id: &TrackIdentity) -> bool {
        self.liked.contains(id)
    }
}

impl AccountScoped for LocalLikes {
    fn wipe_account_state(&mut self, _reason: WipeReason) {
        self.liked.clear();
    }
}
