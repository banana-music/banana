//! A sign out the player has not answered yet.
//!
//! The command is lost when it is pressed while the player restarts, so it is owed until the player answers it: it is sent
//! again each time a player is ready. The answer is an `authStatus` that names the command. `signedOut` ends the debt;
//! `signedIn` means Apple's script refused.
//!
//! The player runs `signOut` and `authorize` side by side, so a Sign in pressed while a sign out is owed is held here until
//! the answer. Sent earlier, a slow sign out could end after it and sign out the new account.

use super::*;

/// How long a sign out refused as busy waits before it is sent again.
const RETRY: Duration = Duration::from_secs(1);

#[derive(Debug, Default)]
pub(super) struct SignOut {
    owed: bool,
    /// The newest command sent for it.
    id: Option<u32>,
    retry_at: Option<Duration>,
    /// The deadline of a Sign in waiting for the answer.
    sign_in: Option<Duration>,
    /// A held Sign in reached its deadline with no answer, so the next one sends the sign out again.
    unanswered: bool,
}

impl AppleEngine {
    /// The user pressed Sign out.
    pub(crate) fn sign_out(&mut self, helper: &mut impl HelperPort) -> Vec<EngineOut> {
        let mut out = Vec::new();
        self.signing_in = None;
        self.sign_in_waits = None;
        self.signing_out.sign_in = None;
        self.signing_out.owed = true;
        // Drop any song that was still waiting to load or play from before sign-out so a later Ready does not start it,
        // and tell the session it paused so Starting does not hang even if sign-out is refused or unanswered.
        let was_playing = self.want_playing;
        self.want_playing = false;
        self.pending_since = None;
        self.pending_seek = None;
        self.seek_wait_since = None;
        self.seek_sent = None;
        self.stuck_tries = 0;
        self.reload = None;
        self.load_ids.clear();
        self.sent.clear();
        if let Some(current) = &mut self.current {
            current.accepted = false;
            current.started = false;
            current.needs_load = true;
            if was_playing {
                out.push(EngineOut::Event(AppleEvent::Report(PlayerReport::Paused {
                    entry: current.entry,
                    position_ms: current.position_ms,
                })));
            }
            self.feed_target(helper);
        }
        self.forget_ahead();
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

    /// The listener signs in while a sign out is owed: the sign in waits for the answer, and `true` says so. A player that
    /// is not ready drops a sign in anyway, so none is held for it.
    pub(super) fn hold_sign_in(
        &mut self,
        now: Duration,
        helper: &mut impl HelperPort,
        out: &mut Vec<EngineOut>,
    ) -> bool {
        if !self.signing_out.owed || !matches!(self.status, Some(Status::Ready | Status::Resting)) {
            return false;
        }
        self.signing_out.sign_in = Some(now + AUTHORIZE_DEADLINE);
        if std::mem::take(&mut self.signing_out.unanswered) || self.signing_out.retry_at.is_some() {
            self.send_sign_out(helper, out);
        }
        true
    }

    pub(super) fn holds_sign_in(&self, now: Duration) -> bool {
        self.signing_out
            .sign_in
            .is_some_and(|deadline| now < deadline)
    }

    /// A held sign in does not outlive the player or its deadline. The sign out stays owed.
    pub(super) fn end_held_sign_in(&mut self) {
        self.signing_out.sign_in = None;
    }

    pub(super) fn held_sign_in_expired(&mut self, now: Duration) -> bool {
        let expired = self
            .signing_out
            .sign_in
            .is_some_and(|deadline| now >= deadline);
        if expired {
            self.end_held_sign_in();
            self.signing_out.unanswered = true;
        }
        expired
    }

    /// Sends the held Sign in once the sign out has been done.
    pub(super) fn send_held_sign_in(
        &mut self,
        now: Duration,
        helper: &mut impl HelperPort,
        out: &mut Vec<EngineOut>,
    ) {
        if !self.signing_out.owed && self.signing_out.sign_in.take().is_some() {
            self.send_authorize(now, helper, out);
        }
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
                    self.signing_out = SignOut {
                        sign_in: self.signing_out.sign_in,
                        ..SignOut::default()
                    };
                }
                false
            }
            AuthState::Authorizing | AuthState::Failed => false,
        }
    }
}
