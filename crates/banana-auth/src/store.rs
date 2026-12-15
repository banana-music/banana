//! Credential store contract and the in-memory fallback.

use crate::AuthError;
use banana_core::ids::AccountId;
use banana_core::secret::Secret;
use std::collections::BTreeMap;

/// Which kind of secret a credential entry holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CredentialKind {
    DeveloperToken,
    MusicUserToken,
}

/// Address of one credential entry.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CredentialKey {
    pub account: AccountId,
    pub kind: CredentialKind,
}

/// Where a store keeps credentials.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreKind {
    Os,
    MemoryFallback,
}

/// Storage boundary for credentials. Implementations must never log values.
pub trait CredentialStore {
    fn kind(&self) -> StoreKind;
    fn get(&self, key: &CredentialKey) -> Result<Option<Secret>, AuthError>;
    fn put(&mut self, key: &CredentialKey, value: &Secret) -> Result<(), AuthError>;
    fn delete(&mut self, key: &CredentialKey) -> Result<(), AuthError>;
    fn delete_account(&mut self, account: &AccountId) -> Result<(), AuthError>;
}

/// Session-only credential store. Nothing is written to disk.
#[derive(Debug, Default)]
pub struct MemoryCredentialStore {
    entries: BTreeMap<CredentialKey, Secret>,
}

impl MemoryCredentialStore {
    /// Always returns the warning; the UI must show it.
    pub fn new() -> (Self, crate::AuthWarning) {
        (Self::default(), crate::AuthWarning::CredentialsNotPersisted)
    }
}

impl CredentialStore for MemoryCredentialStore {
    fn kind(&self) -> StoreKind {
        StoreKind::MemoryFallback
    }

    fn get(&self, key: &CredentialKey) -> Result<Option<Secret>, AuthError> {
        Ok(self.entries.get(key).cloned())
    }

    fn put(&mut self, key: &CredentialKey, value: &Secret) -> Result<(), AuthError> {
        self.entries.insert(key.clone(), value.clone());
        Ok(())
    }

    fn delete(&mut self, key: &CredentialKey) -> Result<(), AuthError> {
        self.entries.remove(key);
        Ok(())
    }

    fn delete_account(&mut self, account: &AccountId) -> Result<(), AuthError> {
        self.entries.retain(|key, _| &key.account != account);
        Ok(())
    }
}
