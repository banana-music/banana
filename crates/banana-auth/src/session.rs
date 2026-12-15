//! Signed-in session: owns tokens in memory and writes them to the store.

use crate::AuthError;
use crate::store::{CredentialKey, CredentialKind, CredentialStore};
use crate::token::{DeveloperToken, MusicUserToken};
use banana_core::account::{AccountEvidence, AccountMatch, AccountScoped, WipeReason};
use banana_core::ids::AccountId;
use std::fmt;

/// Session state for the account boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthStatus {
    SignedOut,
    Active,
    Suspended,
}

/// Holds the current account, its tokens and the evidence used to match it.
pub struct AuthSession<S: CredentialStore> {
    store: S,
    account: Option<AccountId>,
    developer: Option<DeveloperToken>,
    user: Option<MusicUserToken>,
    evidence: Option<AccountEvidence>,
    status: AuthStatus,
    next_account: u64,
    rotated_on_authorize: bool,
    store_cleanup_pending: bool,
}

impl<S: CredentialStore> fmt::Debug for AuthSession<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthSession")
            .field("store_kind", &self.store.kind())
            .field("account", &self.account)
            .field("has_developer_token", &self.developer.is_some())
            .field("has_user_token", &self.user.is_some())
            .field("evidence", &self.evidence)
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}

impl<S: CredentialStore> AuthSession<S> {
    pub fn new(store: S) -> Self {
        Self {
            store,
            account: None,
            developer: None,
            user: None,
            evidence: None,
            status: AuthStatus::SignedOut,
            next_account: 1,
            rotated_on_authorize: false,
            store_cleanup_pending: false,
        }
    }

    pub fn status(&self) -> AuthStatus {
        self.status
    }

    pub fn set_developer_token(&mut self, t: DeveloperToken) {
        self.developer = Some(t);
    }

    /// First sign-in, or re-authorization. Compares evidence with the previous
    /// account when one exists and returns the match for the core.
    pub fn authorize(
        &mut self,
        user: MusicUserToken,
        evidence: AccountEvidence,
    ) -> Result<AccountMatch, AuthError> {
        let (account_id, matched, previous_to_delete, rotation) = {
            let previous_account = self.account.clone();
            let previous_evidence = self.evidence.clone();
            match (previous_account, previous_evidence) {
                (Some(previous), Some(previous_evidence)) => {
                    let verdict = previous_evidence.compare(&evidence);
                    match verdict {
                        AccountMatch::Confirmed => (previous, verdict, None, false),
                        AccountMatch::Different | AccountMatch::Unknown => {
                            let fresh = self.fresh_account_id();
                            (fresh, verdict, Some(previous), true)
                        }
                    }
                }
                (Some(stale), None) => {
                    let fresh = self.fresh_account_id();
                    (fresh, AccountMatch::Confirmed, Some(stale), false)
                }
                (None, _) => {
                    let fresh = self.fresh_account_id();
                    (fresh, AccountMatch::Confirmed, None, false)
                }
            }
        };

        let keeps_previous =
            previous_to_delete.is_none() && self.account.as_ref() == Some(&account_id);
        let user_key = CredentialKey {
            account: account_id.clone(),
            kind: CredentialKind::MusicUserToken,
        };
        let developer_key = CredentialKey {
            account: account_id.clone(),
            kind: CredentialKind::DeveloperToken,
        };
        let saved_user = if keeps_previous {
            self.store.get(&user_key).map_err(|_| AuthError::Store)?
        } else {
            None
        };

        if self.store.put(&user_key, user.secret()).is_err() {
            if !keeps_previous {
                let _ = self.store.delete_account(&account_id);
            }
            return Err(AuthError::Store);
        }
        if let Some(developer) = &self.developer {
            if self.store.put(&developer_key, developer.secret()).is_err() {
                if keeps_previous {
                    match saved_user {
                        Some(value) => {
                            let _ = self.store.put(&user_key, &value);
                        }
                        None => {
                            let _ = self.store.delete(&user_key);
                        }
                    }
                } else {
                    let _ = self.store.delete_account(&account_id);
                }
                return Err(AuthError::Store);
            }
        }

        if let Some(old) = &previous_to_delete {
            if self.store.delete_account(old).is_err() {
                let _ = self.store.delete_account(&account_id);
                return Err(AuthError::Store);
            }
        }

        self.account = Some(account_id);
        self.user = Some(user);
        self.evidence = Some(evidence);
        self.status = AuthStatus::Active;
        self.rotated_on_authorize = rotation;
        self.store_cleanup_pending = false;
        Ok(matched)
    }

    /// True when the last full wipe could not remove stored credentials because
    /// the store returned an error. The app can retry cleanup or show a notice.
    pub fn store_cleanup_pending(&self) -> bool {
        self.store_cleanup_pending
    }

    /// Locks the session after the authorization expires. Tokens stay in memory
    /// but are no longer handed out.
    pub fn suspend(&mut self) {
        if self.status == AuthStatus::Active {
            self.status = AuthStatus::Suspended;
        }
    }

    pub fn account(&self) -> Option<&AccountId> {
        self.account.as_ref()
    }

    pub fn credentials(&self) -> Option<(&DeveloperToken, &MusicUserToken)> {
        if self.status != AuthStatus::Active {
            return None;
        }
        match (&self.developer, &self.user) {
            (Some(developer), Some(user)) => Some((developer, user)),
            _ => None,
        }
    }

    fn fresh_account_id(&mut self) -> AccountId {
        let candidate = format!("banana-account-{:016x}", self.next_account);
        self.next_account = self.next_account.saturating_add(1);
        AccountId::new(candidate)
            .unwrap_or_else(|_| AccountId::new("banana-account").expect("static id is valid"))
    }
}

impl<S: CredentialStore> AccountScoped for AuthSession<S> {
    fn wipe_account_state(&mut self, reason: WipeReason) {
        // The caller's Step 5 wipe after a fresh account rotation must keep the
        // newly authorized account; authorize already removed the old one.
        if self.rotated_on_authorize
            && matches!(
                reason,
                WipeReason::AccountChanged | WipeReason::AccountUnmatched
            )
        {
            self.rotated_on_authorize = false;
            return;
        }
        self.rotated_on_authorize = false;
        if let Some(account) = self.account.take() {
            self.store_cleanup_pending = self.store.delete_account(&account).is_err();
        }
        self.developer = None;
        self.user = None;
        self.evidence = None;
        self.status = AuthStatus::SignedOut;
    }
}
