//! Storefront change tracking across authorizations.

use banana_core::account::{AccountScoped, WipeReason};
use banana_core::ids::StorefrontId;

/// Result of observing a storefront from an API response.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StorefrontChange {
    Unchanged,
    First(StorefrontId),
    Changed {
        from: StorefrontId,
        to: StorefrontId,
    },
}

/// Remembers the storefront last seen for the signed-in account.
#[derive(Debug, Default)]
pub struct StorefrontTracker {
    current: Option<StorefrontId>,
}

impl StorefrontTracker {
    pub fn observe(&mut self, sf: StorefrontId) -> StorefrontChange {
        match &self.current {
            None => {
                let first = sf.clone();
                self.current = Some(sf);
                StorefrontChange::First(first)
            }
            Some(existing) if *existing == sf => StorefrontChange::Unchanged,
            Some(existing) => {
                let from = existing.clone();
                self.current = Some(sf.clone());
                StorefrontChange::Changed { from, to: sf }
            }
        }
    }

    pub fn current(&self) -> Option<&StorefrontId> {
        self.current.as_ref()
    }
}

impl AccountScoped for StorefrontTracker {
    fn wipe_account_state(&mut self, _reason: WipeReason) {
        self.current = None;
    }
}
