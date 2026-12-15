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
        let (account_id, matched) = match (&self.account, &self.evidence) {
            (Some(previous), Some(previous_evidence)) => {
                let verdict = previous_evidence.compare(&evidence);
                match verdict {
                    AccountMatch::Confirmed => (previous.clone(), verdict),
                    AccountMatch::Different | AccountMatch::Unknown => {
                        let old = previous.clone();
                        let _ = self.store.delete_account(&old);
                        (self.fresh_account_id(), verdict)
                    }
                }
            }
            (Some(stale), None) => {
                let old = stale.clone();
                let _ = self.store.delete_account(&old);
                (self.fresh_account_id(), AccountMatch::Confirmed)
            }
            (None, _) => (self.fresh_account_id(), AccountMatch::Confirmed),
        };

        let user_key = CredentialKey {
            account: account_id.clone(),
            kind: CredentialKind::MusicUserToken,
        };
        self.store
            .put(&user_key, user.secret())
            .map_err(|_| AuthError::Store)?;
        if let Some(developer) = &self.developer {
            let developer_key = CredentialKey {
                account: account_id.clone(),
                kind: CredentialKind::DeveloperToken,
            };
            self.store
                .put(&developer_key, developer.secret())
                .map_err(|_| AuthError::Store)?;
        }

        self.account = Some(account_id);
        self.user = Some(user);
        self.evidence = Some(evidence);
        self.status = AuthStatus::Active;
        Ok(matched)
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
    fn wipe_account_state(&mut self, _reason: WipeReason) {
        if let Some(account) = self.account.take() {
            let _ = self.store.delete_account(&account);
        }
        self.developer = None;
        self.user = None;
        self.evidence = None;
        self.status = AuthStatus::SignedOut;
    }
}
