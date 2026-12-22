//! A sign out the player has not answered yet.
//!
//! The command is lost when it is pressed while the player restarts, so it is owed until the player answers it: it is sent
//! again each time a player is ready. The answer is an `authStatus` that names the command. `signedOut` ends the debt;
//! `signedIn` means Apple's script refused.

use super::*;

/// How long a sign out refused as busy waits before it is sent again.
const RETRY: Duration = Duration::from_secs(1);

#[derive(Debug, Default)]
pub(super) struct SignOut {
    owed: bool,
    /// The newest command sent for it.
    id: Option<u32>,
    retry_at: Option<Duration>,
}

impl AppleEngine {
    /// The user pressed Sign out.
    pub(crate) fn sign_out(&mut self, helper: &mut impl HelperPort) -> Vec<EngineOut> {
        let mut out = Vec::new();
        self.signing_in = None;
        self.signing_out.owed = true;
        self.send_sign_out(helper, &mut out);
        out
    }

    /// The listener asked to sign out and the player has not done it yet, so its account is not to be used.
    pub(crate) fn owes_sign_out(&self) -> bool {
        self.signing_out.owed
    }

    /// Whether this answers the sign out that is owed.
    pub(crate) fn answers_sign_out(&self, reply_to: Option<u32>) -> bool {
        self.signing_out.owed && reply_to.is_some() && reply_to == self.signing_out.id
    }

    pub(super) fn send_sign_out(&mut self, helper: &mut impl HelperPort, out: &mut Vec<EngineOut>) {
        self.signing_out.retry_at = None;
        match helper.send(&HelperCommand::SignOut) {
            Ok(id) => self.signing_out.id = Some(id),
            Err(_) => out.push(EngineOut::Log("apple command not sent: supervisor stopped")),
        }
    }

    /// The listener signs in again. A ready player already has the sign out ahead of this sign in, so nothing is owed
    /// after it: it must never sign out the new account. A player that is not ready drops the sign in, and the debt stays.
    pub(super) fn sign_out_before_sign_in(
        &mut self,
        helper: &mut impl HelperPort,
        out: &mut Vec<EngineOut>,
    ) {
        if !self.signing_out.owed || !matches!(self.status, Some(Status::Ready)) {
            return;
        }
        if self.signing_out.retry_at.is_some() {
            self.send_sign_out(helper, out);
        }
        self.signing_out = SignOut::default();
    }

    /// The command was never delivered. A player that is not ready gets it when it is; a busy one a moment later.
    pub(super) fn sign_out_dropped(&mut self, now: Duration, id: u32, reason: DropReason) -> bool {
        if !self.signing_out.owed || self.signing_out.id != Some(id) {
            return false;
        }
        if reason == DropReason::Busy {
            self.signing_out.retry_at = Some(now + RETRY);
        }
        true
    }

    pub(super) fn retry_sign_out(
        &mut self,
        now: Duration,
        helper: &mut impl HelperPort,
        out: &mut Vec<EngineOut>,
    ) {
        if self.signing_out.retry_at.is_some_and(|at| now >= at) {
            self.send_sign_out(helper, out);
        }
    }

    /// An `authStatus` while a sign out is owed. `true` when it is dealt with here.
    pub(super) fn auth_during_sign_out(
        &mut self,
        auth: &AuthStatus,
        reply_to: Option<u32>,
        out: &mut Vec<EngineOut>,
    ) -> bool {
        if !self.signing_out.owed {
            return false;
        }
        let answered = self.answers_sign_out(reply_to);
        match auth.state {
            // A restarted player restores the sign in before the sign out reaches it.
            AuthState::SignedIn if !answered => true,
            AuthState::SignedIn => {
                self.signing_out = SignOut::default();
                self.signed_in = Some(true);
                out.push(EngineOut::Log("apple sign out refused"));
                out.push(EngineOut::Event(match self.status_event() {
                    AppleEvent::Status { state, .. } => AppleEvent::Status {
                        state,
                        reason: Some(AppleReason::SignOutFailed),
                    },
                    other => other,
                }));
                true
            }
            AuthState::SignedOut => {
                if answered {
                    self.signing_out = SignOut::default();
                }
                false
            }
            AuthState::Authorizing | AuthState::Failed => false,
        }
    }
}
