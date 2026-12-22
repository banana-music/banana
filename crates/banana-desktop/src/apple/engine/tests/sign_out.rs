use super::*;

fn auth(state: AuthState, reply_to: Option<u32>) -> Notice {
    Notice::Event(Received {
        event: Event::AuthStatus(AuthStatus {
            configured: true,
            state,
            reason: None,
        }),
        reply_to,
    })
}

fn card(engine: &AppleEngine) -> (AppleState, Option<AppleReason>) {
    match engine.status_event() {
        AppleEvent::Status { state, reason } => (state, reason),
        other => panic!("{other:?}"),
    }
}

/// Signed in, then Sign out pressed while the player restarts, so the command is dropped.
fn pressed_while_restarting() -> (AppleEngine, FakeHelper) {
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
    engine.notice(ms(0), auth(AuthState::SignedIn, None), &mut helper);
    engine.notice(ms(0), Notice::Status(Status::Recovering), &mut helper);
    helper.take();
    engine.sign_out(&mut helper);
    let id = helper.last_id;
    engine.notice(ms(0), dropped(id, DropReason::NotReady), &mut helper);
    assert_eq!(helper.take(), ["other"]);
    (engine, helper)
}

#[test]
fn a_sign_out_dropped_during_a_restart_is_sent_to_each_new_player_until_one_answers() {
    let (mut engine, mut helper) = pressed_while_restarting();
    engine.notice(ms(1), Notice::Status(Status::Ready), &mut helper);
    assert_eq!(helper.take(), ["other"], "sent to the new player");
    assert_eq!(card(&engine).0, AppleState::SignedOut);
    // The player restores the sign in before it reads the command: the account stays unused.
    engine.notice(ms(1), auth(AuthState::SignedIn, None), &mut helper);
    assert_eq!(card(&engine).0, AppleState::SignedOut);
    // A second restart before the answer.
    engine.notice(ms(2), Notice::Status(Status::Recovering), &mut helper);
    engine.notice(ms(3), Notice::Status(Status::Ready), &mut helper);
    assert_eq!(helper.take(), ["other"]);
    engine.notice(
        ms(3),
        auth(AuthState::SignedOut, Some(helper.last_id)),
        &mut helper,
    );
    assert!(!engine.owes_sign_out());
    engine.notice(ms(4), Notice::Status(Status::Recovering), &mut helper);
    engine.notice(ms(5), Notice::Status(Status::Ready), &mut helper);
    assert!(helper.take().is_empty(), "nothing is owed after the answer");
}

#[test]
fn a_new_sign_in_is_never_signed_out_by_an_older_sign_out() {
    let (mut engine, mut helper) = pressed_while_restarting();
    engine.notice(ms(1), Notice::Status(Status::Ready), &mut helper);
    helper.take();
    engine.sign_in(ms(2), &mut helper);
    assert_eq!(helper.take(), ["other"], "only the authorize");
    let authorize = helper.last_id;
    engine.notice(
        ms(3),
        auth(AuthState::SignedIn, Some(authorize)),
        &mut helper,
    );
    assert_eq!(card(&engine).0, AppleState::Connected);
    engine.notice(ms(4), Notice::Status(Status::Recovering), &mut helper);
    engine.notice(ms(5), Notice::Status(Status::Ready), &mut helper);
    assert!(helper.take().is_empty());
}

#[test]
fn a_refused_sign_out_says_so_and_is_not_repeated() {
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
    engine.notice(ms(0), auth(AuthState::SignedIn, None), &mut helper);
    helper.take();
    engine.sign_out(&mut helper);
    let out = engine.notice(
        ms(1),
        auth(AuthState::SignedIn, Some(helper.last_id)),
        &mut helper,
    );
    assert_eq!(
        status_of(&out),
        [(AppleState::Connected, Some(AppleReason::SignOutFailed))]
    );
    assert!(!engine.owes_sign_out());
}

#[test]
fn a_sign_out_refused_as_busy_is_sent_again() {
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
    helper.take();
    engine.sign_out(&mut helper);
    engine.notice(
        ms(0),
        dropped(helper.last_id, DropReason::Busy),
        &mut helper,
    );
    helper.take();
    engine.tick(ms(500), &mut helper);
    assert!(helper.take().is_empty());
    engine.tick(ms(1_000), &mut helper);
    assert_eq!(helper.take(), ["other"]);
}

fn status_of(out: &[EngineOut]) -> Vec<(AppleState, Option<AppleReason>)> {
    out.iter()
        .filter_map(|o| match o {
            EngineOut::Event(AppleEvent::Status { state, reason }) => Some((*state, *reason)),
            _ => None,
        })
        .collect()
}
