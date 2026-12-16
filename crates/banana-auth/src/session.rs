//! Signed-in session: owns tokens in memory and writes them to the store.

use crate::AuthError;
use crate::store::{CredentialKey, CredentialKind, CredentialStore};
use crate::token::{DeveloperToken, MusicUserToken};
use banana_core::account::{AccountEvidence, AccountMatch, AccountScoped, WipeReason};
use banana_core::ids::AccountId;
use std::collections::BTreeSet;
use std::fmt;

/// Session state for the account boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthStatus {
    SignedOut,
    Active,
    Suspended,
}

struct PendingSwitch {
    previous: AccountId,
    account: AccountId,
    user: MusicUserToken,
    evidence: AccountEvidence,
    cleanup_failed: bool,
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
    pending_switch: Option<PendingSwitch>,
    cleanup_accounts: BTreeSet<AccountId>,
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
            pending_switch: None,
            cleanup_accounts: BTreeSet::new(),
        }
    }

    pub fn status(&self) -> AuthStatus {
        self.status
    }

    pub fn set_developer_token(&mut self, t: DeveloperToken) {
        self.developer = Some(t);
    }

    /// First sign-in, or re-authorization. Compares evidence with the previous
    /// account when one exists and returns the match for the core. A mismatch
    /// stages the new credentials and stays suspended until Step 5 of the wipe.
    pub fn authorize(
        &mut self,
        user: MusicUserToken,
        evidence: AccountEvidence,
    ) -> Result<AccountMatch, AuthError> {
        if self.pending_switch.is_some() {
            return Err(AuthError::AccountSwitchPending);
        }
        self.retry_account_deletes();
        if !self.cleanup_accounts.is_empty() {
            return Err(AuthError::Store);
        }

        let (account_id, matched, previous_to_delete) = match self.account.clone() {
            Some(previous) => {
                let verdict = self
                    .evidence
                    .as_ref()
                    .map_or(AccountMatch::Unknown, |old| old.compare(&evidence));
                if verdict == AccountMatch::Confirmed {
                    (previous, verdict, None)
                } else {
                    (self.fresh_account_id(), verdict, Some(previous))
                }
            }
            None => (self.fresh_account_id(), AccountMatch::Confirmed, None),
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
                self.delete_or_queue(account_id);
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
                    self.delete_or_queue(account_id);
                }
                return Err(AuthError::Store);
            }
        }

        if let Some(previous) = previous_to_delete {
            self.status = AuthStatus::Suspended;
            self.pending_switch = Some(PendingSwitch {
                previous,
                account: account_id,
                user,
                evidence,
                cleanup_failed: false,
            });
        } else {
            self.activate(account_id, user, evidence);
        }
        Ok(matched)
    }

    fn activate(&mut self, account: AccountId, user: MusicUserToken, evidence: AccountEvidence) {
        self.account = Some(account);
        self.user = Some(user);
        self.evidence = Some(evidence);
        self.status = AuthStatus::Active;
    }

    /// True while failed credential deletes remain unresolved. If Step 5
    /// fails, retry the same account wipe before continuing to Step 6. A
    /// failed sign-out can be retried with another sign-out.
    pub fn store_cleanup_pending(&self) -> bool {
        !self.cleanup_accounts.is_empty()
            || self
                .pending_switch
                .as_ref()
                .is_some_and(|switch| switch.cleanup_failed)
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

    fn delete_or_queue(&mut self, account: AccountId) {
        if self.store.delete_account(&account).is_err() {
            self.cleanup_accounts.insert(account);
        }
    }

    fn retry_account_deletes(&mut self) {
        self.cleanup_accounts
            .retain(|account| self.store.delete_account(account).is_err());
    }

    fn clear_session_and_delete(&mut self) {
        self.cleanup_accounts.extend(self.account.take());
        if let Some(switch) = self.pending_switch.take() {
            self.cleanup_accounts.insert(switch.account);
        }
        self.developer = None;
        self.user = None;
        self.evidence = None;
        self.status = AuthStatus::SignedOut;
        self.retry_account_deletes();
    }
}

impl<S: CredentialStore> AccountScoped for AuthSession<S> {
    fn wipe_account_state(&mut self, reason: WipeReason) {
        match reason {
            WipeReason::AccountChanged | WipeReason::AccountUnmatched => {
                if let Some(mut switch) = self.pending_switch.take() {
                    if self.store.delete_account(&switch.previous).is_ok() {
                        self.activate(switch.account, switch.user, switch.evidence);
                    } else {
                        switch.cleanup_failed = true;
                        self.pending_switch = Some(switch);
                    }
                } else {
                    self.clear_session_and_delete();
                }
            }
            WipeReason::SignOut => self.clear_session_and_delete(),
        }
    }
}
