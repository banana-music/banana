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

/// Sign out, then Sign in (twice) before the player has answered.
fn signed_in_again_too_soon() -> (AppleEngine, FakeHelper, u32) {
    let (mut engine, mut helper) = pressed_while_restarting();
    engine.notice(ms(1), Notice::Status(Status::Ready), &mut helper);
    helper.take();
    let sign_out = helper.last_id;
    engine.sign_in(ms(2), &mut helper);
    engine.sign_in(ms(2), &mut helper);
    assert!(helper.take().is_empty(), "the sign in waits");
    (engine, helper, sign_out)
}

#[test]
fn a_sign_in_waits_for_the_sign_out_before_it() {
    let (mut engine, mut helper, sign_out) = signed_in_again_too_soon();
    engine.notice(
        ms(3),
        auth(AuthState::SignedOut, Some(sign_out)),
        &mut helper,
    );
    assert_eq!(helper.take(), ["other"], "the authorize, after the answer");
    let authorize = helper.last_id;
    engine.notice(
        ms(4),
        auth(AuthState::SignedIn, Some(authorize)),
        &mut helper,
    );
    assert_eq!(card(&engine).0, AppleState::Connected);
    engine.notice(ms(5), Notice::Status(Status::Recovering), &mut helper);
    engine.notice(ms(6), Notice::Status(Status::Ready), &mut helper);
    assert!(
        helper.take().is_empty(),
        "the new account is never signed out"
    );
}

#[test]
fn a_waiting_sign_in_keeps_the_sign_out_owed_when_busy_or_restarted() {
    let (mut engine, mut helper, sign_out) = signed_in_again_too_soon();
    engine.notice(ms(3), dropped(sign_out, DropReason::Busy), &mut helper);
    helper.take();
    engine.tick(ms(1_003), &mut helper);
    assert_eq!(
        helper.take(),
        ["other"],
        "the sign out again, not the sign in"
    );
    engine.notice(ms(1_004), Notice::Status(Status::Recovering), &mut helper);
    helper.take();
    engine.notice(ms(1_005), Notice::Status(Status::Ready), &mut helper);
    assert_eq!(helper.take(), ["other"]);
    // The restart ended the sign in, so the answer sends nothing.
    engine.notice(
        ms(1_006),
        auth(AuthState::SignedOut, Some(helper.last_id)),
        &mut helper,
    );
    assert!(helper.take().is_empty());
    assert!(!engine.owes_sign_out());
}

#[test]
fn a_waiting_sign_in_ends_at_its_deadline_or_when_the_sign_out_is_refused() {
    let (mut engine, mut helper, _) = signed_in_again_too_soon();
    let out = engine.tick(ms(2) + AUTHORIZE_DEADLINE, &mut helper);
    assert_eq!(
        status_of(&out),
        [(AppleState::SignedOut, Some(AppleReason::SignInFailed))]
    );
    assert!(engine.owes_sign_out());
    // No answer came: the next Sign in sends the sign out again and waits for it.
    engine.sign_in(ms(3) + AUTHORIZE_DEADLINE, &mut helper);
    assert_eq!(helper.take(), ["other"], "the sign out again");
    engine.notice(
        ms(4) + AUTHORIZE_DEADLINE,
        auth(AuthState::SignedOut, Some(helper.last_id)),
        &mut helper,
    );
    assert_eq!(helper.take(), ["other"], "then the authorize");

    let (mut engine, mut helper, sign_out) = signed_in_again_too_soon();
    engine.notice(
        ms(3),
        auth(AuthState::SignedIn, Some(sign_out)),
        &mut helper,
    );
    assert!(
        helper.take().is_empty(),
        "still signed in, nothing to authorize"
    );
    assert_eq!(card(&engine).0, AppleState::Connected);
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

/// A song picked during the restart is loaded again once the player is ready, but never before the owed sign out.
#[test]
fn an_owed_sign_out_goes_before_a_song_that_is_loaded_again() {
    let (mut engine, mut helper) = pressed_while_restarting();
    engine.player(
        ms(1),
        window(1, Some(slot(1, "a1")), [None, None], true, 0),
        &mut helper,
    );
    let play = helper.last_id;
    engine.notice(ms(1), dropped(play - 1, DropReason::NotReady), &mut helper);
    engine.notice(ms(1), dropped(play, DropReason::NotReady), &mut helper);
    helper.take();
    engine.notice(ms(2), Notice::Status(Status::Ready), &mut helper);
    assert_eq!(
        helper.take(),
        ["other", "target a1 0 playing", "setQueue a1", "play"]
    );
    assert!(engine.owes_sign_out());
}

/// A song that was still waiting on a resting helper or a volume write before sign-out is not loaded again when the helper
/// wakes or on a later sign-in.
#[test]
fn a_song_waiting_before_sign_out_is_not_reloaded_after_sign_out() {
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
    engine.notice(ms(0), auth(AuthState::SignedIn, None), &mut helper);
    engine.notice(ms(0), Notice::Status(Status::Resting), &mut helper);
    engine.player(
        ms(1),
        window(1, Some(slot(1, "a1")), [None, None], true, 0),
        &mut helper,
    );
    let play = helper.last_id;
    let queue = play - 1;
    helper.take();

    // Sign out while the play is still parked: the session hears Paused at once so Starting ends, the restore target is
    // updated before SignOut, and the supervisor's drops do not report Apple Music as unavailable.
    let sign_out_out = engine.sign_out(&mut helper);
    assert!(
        sign_out_out.iter().any(|e| matches!(
            e,
            EngineOut::Event(AppleEvent::Report(PlayerReport::Paused {
                entry,
                position_ms: 0,
            })) if *entry == EntryId::from_raw(1)
        )),
        "sign_out must emit Paused for a pending play so Starting ends: {sign_out_out:?}"
    );
    assert_eq!(helper.take(), ["target a1 0 stopped", "other"]);

    let out_q = engine.notice(ms(2), dropped(queue, DropReason::NotReady), &mut helper);
    let out_p = engine.notice(ms(2), dropped(play, DropReason::NotReady), &mut helper);
    assert!(
        !out_q
            .iter()
            .chain(&out_p)
            .any(|e| matches!(e, EngineOut::Event(AppleEvent::CommandFailed { .. }))),
        "dropped pre-sign-out load must not show Apple Music unavailable"
    );

    // The wake triggered by SignOut must send only SignOut, never setQueue or play.
    engine.notice(ms(3), Notice::Status(Status::Ready), &mut helper);
    let sent = helper.take();
    assert!(
        !sent
            .iter()
            .any(|c| c.starts_with("setQueue") || c == "play"),
        "pre-sign-out song must not reload on Ready: {sent:?}"
    );
    assert!(sent.contains(&"other".to_owned()), "{sent:?}");

    // Even after sign-out finishes and a new sign-in completes, the old song stays gone; a newly picked song loads.
    let sign_out_id = helper.last_id;
    engine.notice(
        ms(4),
        auth(AuthState::SignedOut, Some(sign_out_id)),
        &mut helper,
    );
    engine.notice(ms(5), auth(AuthState::SignedIn, None), &mut helper);
    assert!(helper.take().is_empty());

    engine.player(
        ms(6),
        window(2, Some(slot(2, "a2")), [None, None], true, 0),
        &mut helper,
    );
    assert_eq!(
        helper.take(),
        ["target a2 0 playing", "setQueue a2", "play"]
    );
}

/// Pressing Play after an unanswered or refused sign-out reloads the paused song and arms the start deadline so Starting
/// never hangs.
#[test]
fn play_after_refused_or_unanswered_sign_out_reloads_and_arms_start_deadline() {
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
    engine.notice(ms(0), auth(AuthState::SignedIn, None), &mut helper);
    engine.notice(ms(0), Notice::Status(Status::Resting), &mut helper);
    engine.player(
        ms(1),
        window(1, Some(slot(1, "a1")), [None, None], true, 0),
        &mut helper,
    );
    helper.take();

    engine.sign_out(&mut helper);
    helper.take();
    engine.notice(ms(2), Notice::Status(Status::Ready), &mut helper);
    helper.take();

    // Unanswered sign-out: Play reloads the song and arms the 30s start deadline.
    engine.player(ms(3), PlayerCommand::Play, &mut helper);
    assert_eq!(
        helper.take(),
        ["target a1 0 playing", "setQueue a1", "play"]
    );
    let deadline_out = engine.tick(ms(35_000), &mut helper);
    assert!(
        deadline_out.iter().any(|e| matches!(
            e,
            EngineOut::Event(AppleEvent::Report(PlayerReport::Paused {
                entry,
                position_ms: 0,
            })) if *entry == EntryId::from_raw(1)
        )),
        "start deadline must end Starting if helper never confirms after Play: {deadline_out:?}"
    );
    helper.take();

    // Refused sign-out on a fresh paused song: pressing Play reloads the song cleanly.
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
    engine.notice(ms(0), auth(AuthState::SignedIn, None), &mut helper);
    engine.notice(ms(0), Notice::Status(Status::Resting), &mut helper);
    engine.player(
        ms(1),
        window(1, Some(slot(1, "a1")), [None, None], true, 0),
        &mut helper,
    );
    helper.take();
    engine.sign_out(&mut helper);
    helper.take();
    engine.notice(ms(2), Notice::Status(Status::Ready), &mut helper);
    let sign_out_id = helper.last_id;
    helper.take();
    engine.notice(
        ms(3),
        auth(AuthState::SignedIn, Some(sign_out_id)),
        &mut helper,
    );
    engine.player(ms(4), PlayerCommand::Play, &mut helper);
    assert_eq!(
        helper.take(),
        ["target a1 0 playing", "setQueue a1", "play"]
    );
}
