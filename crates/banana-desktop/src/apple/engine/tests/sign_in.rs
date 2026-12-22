use super::*;

#[test]
fn the_card_state_follows_the_supervisor_and_the_sign_in() {
    use banana_apple::machine::UnavailableReason as Why;
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    let status = |engine: &AppleEngine| match engine.status_event() {
        AppleEvent::Status { state, reason } => (state, reason),
        other => panic!("{other:?}"),
    };
    assert_eq!(status(&engine), (AppleState::Starting, None));
    engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
    assert_eq!(
        status(&engine),
        (AppleState::Starting, None),
        "until the helper says who is signed in"
    );
    let auth = |state| {
        event(Event::AuthStatus(AuthStatus {
            configured: true,
            state,
            reason: None,
        }))
    };
    engine.notice(ms(0), auth(AuthState::SignedOut), &mut helper);
    assert_eq!(status(&engine), (AppleState::SignedOut, None));
    engine.notice(ms(0), auth(AuthState::SignedIn), &mut helper);
    assert_eq!(status(&engine), (AppleState::Connected, None));
    let out = engine.notice(ms(0), auth(AuthState::SignedOut), &mut helper);
    assert!(out.contains(&EngineOut::Event(AppleEvent::Account(
        AppleAccount::SignedOut
    ))));
    engine.notice(
        ms(0),
        Notice::Status(Status::Unavailable(Why::TokenFailed)),
        &mut helper,
    );
    assert_eq!(
        status(&engine),
        (AppleState::Unavailable, Some(AppleReason::TokenInvalid))
    );
    engine.notice(ms(0), Notice::Status(Status::Recovering), &mut helper);
    assert_eq!(status(&engine), (AppleState::Recovering, None));
}

fn auth_status(state: AuthState) -> Notice {
    event(Event::AuthStatus(AuthStatus {
        configured: true,
        state,
        reason: None,
    }))
}

fn status_events(out: &[EngineOut]) -> Vec<(AppleState, Option<AppleReason>)> {
    out.iter()
        .filter_map(|o| match o {
            EngineOut::Event(AppleEvent::Status { state, reason }) => Some((*state, *reason)),
            _ => None,
        })
        .collect()
}

fn auth_with(state: AuthState, reason: Option<AuthReason>) -> Notice {
    event(Event::AuthStatus(AuthStatus {
        configured: true,
        state,
        reason,
    }))
}

/// S5 contract: every sign-in attempt ends with a fresh card status, whatever its outcome, so the page's Sign in button
/// never stays stuck. A failed attempt says why.
#[test]
fn every_sign_in_attempt_ends_with_a_fresh_status() {
    let signed_out = (AppleState::SignedOut, None);
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
    engine.notice(ms(0), auth_status(AuthState::SignedOut), &mut helper);
    helper.take();
    // Without an attempt, the same state again sends nothing.
    assert!(
        status_events(&engine.notice(ms(0), auth_status(AuthState::SignedOut), &mut helper))
            .is_empty()
    );
    for (state, reason, expected) in [
        (
            AuthState::SignedOut,
            Some(AuthReason::Cancelled),
            Some(AppleReason::SignInCancelled),
        ),
        (
            AuthState::Failed,
            Some(AuthReason::Denied),
            Some(AppleReason::SignInDenied),
        ),
        (
            AuthState::Failed,
            Some(AuthReason::Unsupported),
            Some(AppleReason::SignInUnsupported),
        ),
        (
            AuthState::Failed,
            Some(AuthReason::Unknown),
            Some(AppleReason::SignInFailed),
        ),
        (AuthState::Failed, None, Some(AppleReason::SignInFailed)),
        (AuthState::SignedOut, None, None),
    ] {
        assert!(status_events(&engine.sign_in(ms(0), &mut helper)).is_empty());
        assert_eq!(helper.take(), ["other"], "authorize");
        assert!(
            status_events(&engine.notice(ms(0), auth_status(AuthState::Authorizing), &mut helper))
                .is_empty()
        );
        assert_eq!(
            status_events(&engine.notice(
                ms(0),
                auth_reply(state, reason, helper.last_id),
                &mut helper
            )),
            [(AppleState::SignedOut, expected)],
            "{state:?} {reason:?}"
        );
    }
    // The authorize never reached the helper.
    engine.sign_in(ms(0), &mut helper);
    let out = engine.notice(
        ms(0),
        dropped(helper.last_id, DropReason::Busy),
        &mut helper,
    );
    assert_eq!(status_events(&out), [signed_out]);
    assert!(failed_commands(&out).is_empty(), "not a transport failure");
    // The helper answered the authorize with an error.
    engine.sign_in(ms(0), &mut helper);
    let out = engine.notice(
        ms(0),
        Notice::Event(Received {
            event: Event::Error(HelperError {
                code: ErrorCode::MusickitUnavailable,
                message: String::new(),
            }),
            reply_to: Some(helper.last_id),
        }),
        &mut helper,
    );
    assert_eq!(
        status_events(&out),
        [(AppleState::SignedOut, Some(AppleReason::SignInFailed))]
    );
    // A sign-in that works sends one status.
    engine.sign_in(ms(0), &mut helper);
    let out = engine.notice(
        ms(0),
        auth_reply(AuthState::SignedIn, None, helper.last_id),
        &mut helper,
    );
    assert_eq!(status_events(&out), [(AppleState::Connected, None)]);
    // The helper restarting ends the attempt with its own status; a later report is not an answer to it.
    engine.notice(ms(0), auth_status(AuthState::SignedOut), &mut helper);
    engine.sign_in(ms(0), &mut helper);
    let out = engine.notice(ms(0), Notice::Status(Status::Recovering), &mut helper);
    assert_eq!(status_events(&out), [(AppleState::Recovering, None)]);
    engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
    assert!(
        status_events(&engine.notice(ms(0), auth_status(AuthState::SignedOut), &mut helper))
            .is_empty()
    );
}

fn auth_reply(state: AuthState, reason: Option<AuthReason>, reply_to: u32) -> Notice {
    Notice::Event(Received {
        event: Event::AuthStatus(AuthStatus {
            configured: true,
            state,
            reason,
        }),
        reply_to: Some(reply_to),
    })
}

/// Sol (98ec8ea) finding 4: the warning follows the token the helper was configured with; a new longer lived token
/// clears it at once, and a new short lived one brings it back.
#[test]
fn a_new_token_updates_the_expiry_warning() {
    use crate::apple::token::EXPIRY_WARNING;
    let hour = Duration::from_secs(3600);
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
    engine.notice(ms(0), auth_status(AuthState::SignedIn), &mut helper);
    assert_eq!(
        status_events(&engine.token_lifetime(ms(0), hour)),
        [(AppleState::Connected, Some(AppleReason::TokenExpiring))]
    );
    assert_eq!(
        status_events(&engine.token_lifetime(ms(10), EXPIRY_WARNING * 4)),
        [(AppleState::Connected, None)],
        "a rotated token clears the warning"
    );
    assert!(
        status_events(&engine.token_lifetime(ms(20), EXPIRY_WARNING * 4)).is_empty(),
        "no change, no status"
    );
    assert_eq!(
        status_events(&engine.token_lifetime(ms(30), hour)),
        [(AppleState::Connected, Some(AppleReason::TokenExpiring))]
    );
}

/// The stored token can be close to its end while the helper uses the web player's, which it renews by itself: no warning
/// then. The warning stands when the stored one is in use.
#[test]
fn the_web_players_token_has_no_expiry_warning() {
    use banana_apple::protocol::{TokenInUse, TokenOrigin};
    let hour = Duration::from_secs(3600);
    let in_use = |origin| {
        event(Event::Token(TokenInUse {
            origin,
            expires_in: Some(hour),
        }))
    };
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.token_lifetime(ms(0), hour);
    engine.notice(ms(1), in_use(TokenOrigin::Web), &mut helper);
    engine.notice(ms(2), Notice::Status(Status::Ready), &mut helper);
    assert_eq!(
        status_events(&engine.notice(ms(3), auth_status(AuthState::SignedIn), &mut helper)),
        [(AppleState::Connected, None)]
    );
    // The helper restarts and falls back to the stored token.
    engine.notice(ms(4), Notice::Status(Status::Recovering), &mut helper);
    engine.token_lifetime(ms(5), hour);
    engine.notice(ms(6), in_use(TokenOrigin::Stored), &mut helper);
    assert_eq!(
        status_events(&engine.notice(ms(7), Notice::Status(Status::Ready), &mut helper)),
        [(AppleState::Connected, Some(AppleReason::TokenExpiring))]
    );
}

/// Sol (98ec8ea) finding 3: an expired playback authorization suspends the queue and shows the card signed out, so the
/// user can sign in again; it is not a sign-out, so a later signed out report from the helper does not wipe.
#[test]
fn an_expired_authorization_offers_sign_in_without_a_sign_out() {
    let (mut engine, mut helper) = playing(0);
    engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
    engine.notice(ms(0), auth_status(AuthState::SignedIn), &mut helper);
    let out = engine.notice(
        ms(1_000),
        failed("AUTHORIZATION_ERROR: not authorized"),
        &mut helper,
    );
    assert!(out.contains(&EngineOut::Event(AppleEvent::Account(
        AppleAccount::Expired
    ))));
    assert!(!out.contains(&EngineOut::Event(AppleEvent::Account(
        AppleAccount::SignedOut
    ))));
    assert_eq!(status_events(&out), [(AppleState::SignedOut, None)]);
    // MusicKit noticing the expiry is not a sign-out by the user.
    let out = engine.notice(ms(1_100), auth_status(AuthState::SignedOut), &mut helper);
    assert!(!out.contains(&EngineOut::Event(AppleEvent::Account(
        AppleAccount::SignedOut
    ))));
    // Signing in again shows the card connected.
    engine.sign_in(ms(2_000), &mut helper);
    let out = engine.notice(ms(2_100), auth_status(AuthState::SignedIn), &mut helper);
    assert_eq!(status_events(&out), [(AppleState::Connected, None)]);
}

/// Sol (98ec8ea) finding 2: an authorize that MusicKit never settles ends at a deadline with a fresh status, and a
/// late answer to an attempt that already ended does not end a newer one.
#[test]
fn a_sign_in_that_never_settles_ends_at_its_deadline() {
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
    engine.notice(ms(0), auth_status(AuthState::SignedOut), &mut helper);
    engine.sign_in(ms(1_000), &mut helper);
    let first = helper.last_id;
    engine.notice(ms(1_000), auth_status(AuthState::Authorizing), &mut helper);
    assert!(
        status_events(&engine.tick(ms(1_000) + AUTHORIZE_DEADLINE - ms(1), &mut helper)).is_empty()
    );
    assert_eq!(
        status_events(&engine.tick(ms(1_000) + AUTHORIZE_DEADLINE, &mut helper)),
        [(AppleState::SignedOut, Some(AppleReason::SignInFailed))]
    );
    assert!(
        status_events(&engine.tick(ms(2_000) + AUTHORIZE_DEADLINE, &mut helper)).is_empty(),
        "once"
    );
    // A late failure of that attempt changes nothing.
    let late = ms(3_000) + AUTHORIZE_DEADLINE;
    assert!(
        status_events(&engine.notice(
            late,
            auth_reply(AuthState::Failed, Some(AuthReason::Unknown), first),
            &mut helper
        ))
        .is_empty()
    );
    // A newer attempt is not ended by a late answer to the old one, only by its own.
    engine.sign_in(late, &mut helper);
    let second = helper.last_id;
    assert!(
        status_events(&engine.notice(
            late,
            auth_reply(AuthState::SignedOut, Some(AuthReason::Cancelled), first),
            &mut helper
        ))
        .is_empty()
    );
    assert_eq!(
        status_events(&engine.notice(
            late,
            auth_reply(AuthState::SignedOut, Some(AuthReason::Denied), second),
            &mut helper
        )),
        [(AppleState::SignedOut, Some(AppleReason::SignInDenied))]
    );
    // A late success is still the real state: the card shows it, without a sign-in reason.
    engine.sign_in(late, &mut helper);
    let third = helper.last_id;
    engine.tick(late + AUTHORIZE_DEADLINE, &mut helper);
    assert_eq!(
        status_events(&engine.notice(
            late + AUTHORIZE_DEADLINE,
            auth_reply(AuthState::SignedIn, None, third),
            &mut helper
        )),
        [(AppleState::Connected, None)]
    );
}

fn signed_out_account(out: &[EngineOut]) -> bool {
    out.contains(&EngineOut::Event(AppleEvent::Account(
        AppleAccount::SignedOut,
    )))
}

/// Sol (55a294c) High: attempt A times out, B signs in, then A's authorize rejects. A failed attempt is not an
/// authorization state, so it never signs the account out (which would wipe the queue and its evidence); the card
/// stays connected.
#[test]
fn a_late_failure_of_a_timed_out_sign_in_never_signs_the_account_out() {
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
    engine.notice(ms(0), auth_status(AuthState::SignedOut), &mut helper);
    engine.sign_in(ms(0), &mut helper);
    let a = helper.last_id;
    engine.tick(AUTHORIZE_DEADLINE, &mut helper);
    engine.sign_in(AUTHORIZE_DEADLINE, &mut helper);
    let b = helper.last_id;
    assert_ne!(a, b);
    let out = engine.notice(
        AUTHORIZE_DEADLINE,
        auth_reply(AuthState::SignedIn, None, b),
        &mut helper,
    );
    assert_eq!(status_events(&out), [(AppleState::Connected, None)]);
    for late in [
        auth_reply(AuthState::Failed, Some(AuthReason::Unknown), a),
        auth_with(AuthState::Failed, Some(AuthReason::Unknown)),
    ] {
        let out = engine.notice(AUTHORIZE_DEADLINE + ms(1), late, &mut helper);
        assert!(!signed_out_account(&out), "{out:?}");
        assert!(status_events(&out).is_empty(), "{out:?}");
    }
    assert!(matches!(
        engine.status_event(),
        AppleEvent::Status {
            state: AppleState::Connected,
            ..
        }
    ));
    // MusicKit's own signed out state still signs out.
    assert!(signed_out_account(&engine.notice(
        AUTHORIZE_DEADLINE + ms(2),
        auth_status(AuthState::SignedOut),
        &mut helper
    )));
}

/// Sol (55a294c): only the helper's answer to the authorize under way ends that attempt; a report without a reply id
/// (MusicKit's own state change, or a stale notice) is only a state report.
#[test]
fn only_the_answer_to_the_authorize_under_way_ends_the_attempt() {
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
    engine.notice(ms(0), auth_status(AuthState::SignedOut), &mut helper);
    engine.sign_in(ms(0), &mut helper);
    let id = helper.last_id;
    assert!(
        status_events(&engine.notice(
            ms(1),
            auth_with(AuthState::SignedOut, Some(AuthReason::Cancelled)),
            &mut helper
        ))
        .is_empty(),
        "uncorrelated"
    );
    assert_eq!(
        status_events(&engine.notice(
            ms(2),
            auth_reply(AuthState::SignedOut, Some(AuthReason::Cancelled), id),
            &mut helper
        )),
        [(AppleState::SignedOut, Some(AppleReason::SignInCancelled))]
    );
}

/// Security (55a294c): a second Sign in while an attempt is under way opens no second authorize, and still answers
/// with a fresh status so the button never stays stuck. After the deadline a new attempt may start.
#[test]
fn a_second_sign_in_during_an_attempt_sends_no_second_authorize() {
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
    engine.notice(ms(0), auth_status(AuthState::SignedOut), &mut helper);
    helper.take();
    engine.sign_in(ms(0), &mut helper);
    assert_eq!(helper.take(), ["other"]);
    let first = helper.last_id;
    let out = engine.sign_in(ms(10), &mut helper);
    assert!(helper.take().is_empty(), "no second authorize");
    assert_eq!(status_events(&out), [(AppleState::SignedOut, None)]);
    // The first attempt is still the one under way.
    assert_eq!(
        status_events(&engine.notice(
            ms(20),
            auth_reply(AuthState::SignedOut, Some(AuthReason::Denied), first),
            &mut helper
        )),
        [(AppleState::SignedOut, Some(AppleReason::SignInDenied))]
    );
    // Past the deadline, before the tick has ended it, a new Sign in starts a new attempt.
    engine.sign_in(ms(100), &mut helper);
    helper.take();
    engine.sign_in(ms(100) + AUTHORIZE_DEADLINE, &mut helper);
    assert_eq!(helper.take(), ["other"]);
}

/// S5 contract: days before the developer token runs out, `connected` and `signedOut` carry `tokenExpiring`, once the
/// time comes and without a restart.
#[test]
fn the_card_warns_days_before_the_token_runs_out() {
    use crate::apple::token::EXPIRY_WARNING;
    let hour = Duration::from_secs(3600);
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
    engine.notice(ms(0), auth_status(AuthState::SignedIn), &mut helper);
    assert!(status_events(&engine.token_lifetime(ms(0), EXPIRY_WARNING + hour)).is_empty());
    assert!(status_events(&engine.tick(hour - ms(1), &mut helper)).is_empty());
    assert_eq!(
        status_events(&engine.tick(hour, &mut helper)),
        [(AppleState::Connected, Some(AppleReason::TokenExpiring))],
        "the warning arrives when the time comes"
    );
    assert!(
        status_events(&engine.tick(hour + ms(1), &mut helper)).is_empty(),
        "once"
    );
    let out = engine.notice(hour, auth_status(AuthState::SignedOut), &mut helper);
    assert_eq!(
        status_events(&out),
        [(AppleState::SignedOut, Some(AppleReason::TokenExpiring))]
    );
    // Other states keep their own reason.
    engine.notice(hour, Notice::Status(Status::Recovering), &mut helper);
    assert!(matches!(
        engine.status_event(),
        AppleEvent::Status {
            state: AppleState::Recovering,
            reason: None
        }
    ));
    // A token already inside the window warns at once.
    let mut engine = AppleEngine::default();
    engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
    engine.notice(ms(0), auth_status(AuthState::SignedIn), &mut helper);
    assert_eq!(
        status_events(&engine.token_lifetime(ms(0), EXPIRY_WARNING - hour)),
        [(AppleState::Connected, Some(AppleReason::TokenExpiring))]
    );
    // Plenty of time left: no warning.
    let mut engine = AppleEngine::default();
    engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
    engine.notice(ms(0), auth_status(AuthState::SignedIn), &mut helper);
    engine.token_lifetime(ms(0), EXPIRY_WARNING * 4);
    engine.tick(hour, &mut helper);
    assert!(matches!(
        engine.status_event(),
        AppleEvent::Status {
            state: AppleState::Connected,
            reason: None
        }
    ));
}

/// The helper starts for a Sign in: nothing is sent before it says that nobody is signed in, and the card offers no second
/// Sign in meanwhile.
#[test]
fn a_sign_in_that_starts_the_helper_goes_out_once_nobody_is_signed_in() {
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.sign_in_when_ready(ms(0));
    let mut out = engine.notice(ms(0), Notice::Status(Status::Starting), &mut helper);
    out.extend(engine.notice(ms(1), Notice::Status(Status::Recovering), &mut helper));
    out.extend(engine.notice(ms(2), Notice::Status(Status::Ready), &mut helper));
    assert!(helper.take().is_empty(), "the account is not known yet");
    out.extend(engine.notice(ms(3), auth_status(AuthState::SignedOut), &mut helper));
    assert_eq!(helper.take(), ["other"], "the authorize");
    assert!(
        status_events(&out)
            .iter()
            .all(|(state, _)| *state != AppleState::SignedOut)
    );
    assert_eq!(out.last(), Some(&EngineOut::Event(AppleEvent::SigningIn)));
    // It ends like any other attempt, and a later report opens no window.
    let id = helper.last_id;
    let out = engine.notice(
        ms(4),
        Notice::Event(Received {
            event: Event::AuthStatus(AuthStatus {
                configured: true,
                state: AuthState::SignedOut,
                reason: Some(AuthReason::Cancelled),
            }),
            reply_to: Some(id),
        }),
        &mut helper,
    );
    assert_eq!(
        status_events(&out),
        [(AppleState::SignedOut, Some(AppleReason::SignInCancelled))]
    );
    engine.notice(ms(5), Notice::Status(Status::Recovering), &mut helper);
    engine.notice(ms(6), Notice::Status(Status::Ready), &mut helper);
    engine.notice(ms(7), auth_status(AuthState::SignedOut), &mut helper);
    assert!(helper.take().is_empty());
}

#[test]
fn a_waiting_sign_in_is_not_needed_when_signed_in_and_ends_when_the_helper_fails() {
    use banana_apple::machine::UnavailableReason as Why;
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.sign_in_when_ready(ms(0));
    engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
    let out = engine.notice(ms(1), auth_status(AuthState::SignedIn), &mut helper);
    assert!(helper.take().is_empty());
    assert_eq!(status_events(&out), [(AppleState::Connected, None)]);
    for failed in [
        Status::Unavailable(Why::HelperFailing),
        Status::CdmUnavailable(None),
    ] {
        let mut engine = AppleEngine::default();
        engine.sign_in_when_ready(ms(0));
        engine.notice(ms(0), Notice::Status(failed), &mut helper);
        engine.notice(ms(1), Notice::Status(Status::Ready), &mut helper);
        let out = engine.notice(ms(2), auth_status(AuthState::SignedOut), &mut helper);
        assert!(helper.take().is_empty(), "no window long after the click");
        assert_eq!(status_events(&out), [(AppleState::SignedOut, None)]);
    }
}

/// A helper that needs several tries can be ready minutes after the click. No window opens then, and the card offers Sign in.
#[test]
fn a_sign_in_that_waited_too_long_for_the_helper_opens_no_window() {
    for ticked in [true, false] {
        let mut engine = AppleEngine::default();
        let mut helper = FakeHelper::default();
        let clicked = ms(7_000);
        let deadline = clicked + START_SIGN_IN_DEADLINE;
        engine.sign_in_when_ready(clicked);
        engine.notice(clicked, Notice::Status(Status::Recovering), &mut helper);
        assert!(status_events(&engine.tick(deadline - ms(1), &mut helper)).is_empty());
        if ticked {
            let out = engine.tick(deadline, &mut helper);
            assert_eq!(status_events(&out), [(AppleState::Recovering, None)]);
            assert!(status_events(&engine.tick(deadline, &mut helper)).is_empty());
        }
        engine.notice(deadline, Notice::Status(Status::Ready), &mut helper);
        let out = engine.notice(deadline, auth_status(AuthState::SignedOut), &mut helper);
        assert!(helper.take().is_empty(), "no window long after the click");
        assert_eq!(status_events(&out), [(AppleState::SignedOut, None)]);
        // The next click works as usual.
        engine.sign_in(deadline, &mut helper);
        assert_eq!(helper.take(), ["other"], "the authorize");
    }
    // Just in time still goes out.
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.sign_in_when_ready(ms(0));
    let late = START_SIGN_IN_DEADLINE - ms(1);
    engine.notice(late, Notice::Status(Status::Ready), &mut helper);
    engine.notice(late, auth_status(AuthState::SignedOut), &mut helper);
    assert_eq!(helper.take(), ["other"], "the authorize");
}

/// The backup token server's token has a sign-in of its own, so "signed out" on it must not end the listener's account.
#[test]
fn on_the_backup_token_a_signed_out_player_only_sets_the_account_aside() {
    use banana_apple::protocol::{TokenInUse, TokenOrigin};
    let in_use = |origin| {
        event(Event::Token(TokenInUse {
            origin,
            expires_in: Some(Duration::from_secs(12 * 3600)),
        }))
    };
    let account = |out: &[EngineOut]| {
        out.iter()
            .filter_map(|o| match o {
                EngineOut::Event(AppleEvent::Account(account)) => Some(account.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
    engine.notice(ms(0), auth_status(AuthState::SignedIn), &mut helper);
    engine.notice(ms(1), in_use(TokenOrigin::Server), &mut helper);
    let out = engine.notice(ms(2), auth_status(AuthState::SignedOut), &mut helper);
    assert_eq!(account(&out), [AppleAccount::Expired]);
    assert_eq!(
        status_events(&out),
        [(AppleState::SignedOut, Some(AppleReason::BackupSignIn))]
    );
    // Nothing is remembered about the usual sign-in, so the next start still opens the player.
    assert_eq!(engine.signed_in(), None);
    engine.notice(ms(3), auth_status(AuthState::SignedIn), &mut helper);
    assert_eq!(engine.signed_in(), Some(true));
    // Back on the web token, a signed-out report means what it always meant.
    engine.notice(ms(4), in_use(TokenOrigin::Web), &mut helper);
    let out = engine.notice(ms(5), auth_status(AuthState::SignedOut), &mut helper);
    assert_eq!(account(&out), [AppleAccount::SignedOut]);
    assert_eq!(engine.signed_in(), Some(false));
}

/// Sign out ends the account on the backup token too.
#[test]
fn a_sign_out_on_the_backup_token_is_still_a_sign_out() {
    use banana_apple::protocol::{TokenInUse, TokenOrigin};
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
    engine.notice(
        ms(0),
        event(Event::Token(TokenInUse {
            origin: TokenOrigin::Server,
            expires_in: Some(Duration::from_secs(12 * 3600)),
        })),
        &mut helper,
    );
    engine.notice(ms(1), auth_status(AuthState::SignedIn), &mut helper);
    engine.sign_out(&mut helper);
    let answer = auth_reply(AuthState::SignedOut, None, helper.last_id);
    let out = engine.notice(ms(2), answer, &mut helper);
    assert!(out.contains(&EngineOut::Event(AppleEvent::Account(
        AppleAccount::SignedOut
    ))));
    // It is remembered, so the next start does not open the player for nobody.
    assert_eq!(engine.signed_in(), Some(false));
    // Until the next sign-in: an unasked "signed out" after that one says nothing about the usual sign-in again.
    engine.notice(ms(3), auth_status(AuthState::SignedIn), &mut helper);
    engine.notice(ms(4), auth_status(AuthState::SignedOut), &mut helper);
    assert_eq!(engine.signed_in(), None);
}
