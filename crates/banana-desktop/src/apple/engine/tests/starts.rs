use super::*;

#[test]
fn started_confirms_after_playing_and_now_playing_in_either_order() {
    for state_first in [false, true] {
        let mut engine = AppleEngine::default();
        let mut helper = FakeHelper::default();
        engine.player(
            ms(0),
            window(1, Some(slot(1, "a1")), [None, None], true, 0),
            &mut helper,
        );
        helper.take();
        if state_first {
            // Loading and Waiting are transient: no start, no pause and no extra command.
            let out = engine.notice(ms(10), state(Playback::Loading), &mut helper);
            assert!(reports(&out).is_empty(), "{:?}", reports(&out));
            let out = engine.notice(ms(20), state(Playback::Waiting), &mut helper);
            assert!(reports(&out).is_empty(), "{:?}", reports(&out));
            let out = engine.notice(ms(30), state(Playback::Playing), &mut helper);
            assert!(
                !reports(&out)
                    .iter()
                    .any(|r| matches!(r, PlayerReport::Started { .. })),
                "no confirmation before NowPlaying names the item"
            );
            let out = engine.notice(ms(40), now_playing("a1"), &mut helper);
            let seen = reports(&out);
            assert!(
                matches!(
                    seen.as_slice(),
                    [
                        PlayerReport::Accepted { entry: accepted, .. },
                        PlayerReport::Started { entry: started }
                    ] if *accepted == entry(1) && *started == entry(1)
                ),
                "{seen:?}"
            );
        } else {
            let out = engine.notice(ms(10), now_playing("a1"), &mut helper);
            assert!(matches!(
                reports(&out).as_slice(),
                [PlayerReport::Accepted { entry: accepted, .. }] if *accepted == entry(1)
            ));
            let out = engine.notice(ms(20), state(Playback::Playing), &mut helper);
            assert!(matches!(
                reports(&out).as_slice(),
                [PlayerReport::Started { entry: started }] if *started == entry(1)
            ));
        }
        let out = engine.notice(ms(50), state(Playback::Playing), &mut helper);
        assert!(
            reports(&out).is_empty(),
            "a repeated state does not confirm twice"
        );
    }
}

#[test]
fn a_pre_start_pause_after_settle_keeps_intent_while_post_start_pause_reports() {
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.player(
        ms(0),
        window(1, Some(slot(1, "a1")), [None, None], true, 0),
        &mut helper,
    );
    engine.notice(ms(10), now_playing("a1"), &mut helper);
    // Well past SETTLE, but before any Playing: this is a startup transient, not the user's pause.
    let out = engine.notice(ms(5_000), state(Playback::Paused), &mut helper);
    assert!(
        reports(&out).is_empty(),
        "pre-start pause must not clear intent: {:?}",
        reports(&out)
    );
    let out = engine.notice(ms(5_100), state(Playback::Playing), &mut helper);
    assert!(matches!(
        reports(&out).as_slice(),
        [PlayerReport::Started { entry: started }] if *started == entry(1)
    ));
    // Once playback started, a settled Paused is genuine and clears intent as before.
    engine.notice(ms(9_700), state(Playback::Paused), &mut helper);
    let out = engine.tick(ms(10_000), &mut helper);
    assert!(matches!(
        reports(&out).as_slice(),
        [PlayerReport::Paused { entry: paused, position_ms: 0 }] if *paused == entry(1)
    ));
    // Playing again after that pause needs a fresh confirmation.
    engine.player(ms(10_100), PlayerCommand::Play, &mut helper);
    assert!(helper.take().contains(&"play".to_owned()));
    let out = engine.notice(ms(10_200), state(Playback::Playing), &mut helper);
    assert!(matches!(
        reports(&out).as_slice(),
        [PlayerReport::Started { entry: started }] if *started == entry(1)
    ));
}

#[test]
fn a_user_pause_while_pending_still_reports_paused() {
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.player(
        ms(0),
        window(1, Some(slot(1, "a1")), [None, None], true, 0),
        &mut helper,
    );
    engine.notice(ms(10), now_playing("a1"), &mut helper);
    engine.player(ms(20), PlayerCommand::Pause, &mut helper);
    assert!(helper.take().contains(&"pause".to_owned()));
    let out = engine.notice(ms(30), state(Playback::Paused), &mut helper);
    assert!(matches!(
        reports(&out).as_slice(),
        [PlayerReport::Paused { entry: paused, position_ms: 0 }] if *paused == entry(1)
    ));
}

#[test]
fn a_late_playing_after_the_user_paused_does_not_confirm_or_consume_the_next_start() {
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.player(
        ms(0),
        window(1, Some(slot(1, "a1")), [None, None], true, 0),
        &mut helper,
    );
    helper.take();
    engine.notice(ms(10), now_playing("a1"), &mut helper);
    // MusicKit reports a startup Paused: ignored while the user still wants to play.
    let out = engine.notice(ms(20), state(Playback::Paused), &mut helper);
    assert!(reports(&out).is_empty(), "{:?}", reports(&out));
    engine.player(ms(30), PlayerCommand::Pause, &mut helper);
    assert!(helper.take().contains(&"pause".to_owned()));
    // A Playing report from before the pause arrives late: the user wants pause, so it is not a confirmation.
    let out = engine.notice(ms(40), state(Playback::Playing), &mut helper);
    assert!(
        reports(&out).is_empty(),
        "a late Playing while paused must not report or consume the next start: {:?}",
        reports(&out)
    );
    // Resuming now needs a fresh Playing, which confirms the start.
    engine.player(ms(50), PlayerCommand::Play, &mut helper);
    assert!(helper.take().contains(&"play".to_owned()));
    let out = engine.notice(ms(60), state(Playback::Playing), &mut helper);
    assert!(
        matches!(
            reports(&out).as_slice(),
            [PlayerReport::Started { entry: started }] if *started == entry(1)
        ),
        "{:?}",
        reports(&out)
    );
}

#[test]
fn pause_then_play_inside_settle_needs_a_fresh_playing_report() {
    let (mut engine, mut helper) = playing(0);
    helper.take();
    // The user pauses: the earlier start confirmation is cleared even before a Paused report arrives.
    engine.player(ms(100), PlayerCommand::Pause, &mut helper);
    assert!(
        helper.take().contains(&"pause".to_owned()),
        "the pause goes to the helper"
    );
    // Play right away, inside SETTLE, with no Paused report in between: the play is sent, not dropped as settled.
    engine.player(ms(200), PlayerCommand::Play, &mut helper);
    assert_eq!(helper.take(), ["play"]);
    // The stale Playing from before the pause cannot confirm; a fresh Playing does.
    let out = engine.notice(ms(300), state(Playback::Playing), &mut helper);
    assert!(
        matches!(
            reports(&out).as_slice(),
            [PlayerReport::Started { entry: started }] if *started == entry(1)
        ),
        "{:?}",
        reports(&out)
    );
}

#[test]
fn a_start_that_never_confirms_gives_up_at_its_deadline_and_returns_to_paused() {
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.player(
        ms(0),
        window(1, Some(slot(1, "a1")), [None, None], true, 0),
        &mut helper,
    );
    engine.notice(ms(10), now_playing("a1"), &mut helper);
    helper.take();
    assert!(
        engine.tick(ms(29_999), &mut helper).is_empty(),
        "still pending just before the deadline"
    );
    let out = engine.tick(ms(30_000), &mut helper);
    assert!(
        matches!(
            reports(&out).as_slice(),
            [PlayerReport::Paused { entry: paused, position_ms: 0 }] if *paused == entry(1)
        ),
        "a start that never confirmed reports paused at the deadline: {:?}",
        reports(&out)
    );
    assert!(
        helper.take().contains(&"pause".to_owned()),
        "the helper is told to pause when the pending start is given up"
    );
    // A Playing after giving up neither confirms nor reports a start.
    let out = engine.notice(ms(30_100), state(Playback::Playing), &mut helper);
    assert!(reports(&out).is_empty(), "{:?}", reports(&out));
}

#[test]
fn a_held_play_released_after_the_production_volume_budget_still_starts_before_the_deadline() {
    let budget = banana_apple::supervisor::volume_gate_release_budget();
    // Production-equivalent relation: the supervisor may hold Play for the whole volume budget before releasing it;
    // the helper then needs time to actually start. The engine deadline must not cut that off.
    let helper_start = Duration::from_secs(3);
    assert!(
        budget + helper_start < START_DEADLINE,
        "volume budget {budget:?} plus helper start {helper_start:?} must fit inside the start deadline {START_DEADLINE:?}"
    );
    let budget_ms = u64::try_from(budget.as_millis()).expect("budget fits u64");
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.player(
        ms(0),
        window(1, Some(slot(1, "a1")), [None, None], true, 0),
        &mut helper,
    );
    engine.notice(ms(10), now_playing("a1"), &mut helper);
    helper.take();
    // The supervisor holds Play behind an unconfirmed volume write for the full budget; the engine still waits.
    let out = engine.tick(ms(budget_ms), &mut helper);
    assert!(
        reports(&out).is_empty(),
        "the engine must not cancel a play the supervisor is still holding behind volume: {:?}",
        reports(&out)
    );
    assert!(
        !helper.take().contains(&"pause".to_owned()),
        "no deadline Pause is sent while the held play can still be released in time"
    );
    // Once released, the helper starts three seconds later, still inside the deadline, and confirms Started.
    let started_at = ms(budget_ms + 3_000);
    assert!(started_at < START_DEADLINE);
    let out = engine.notice(started_at, state(Playback::Playing), &mut helper);
    assert!(
        matches!(
            reports(&out).as_slice(),
            [PlayerReport::Started { entry: started }] if *started == entry(1)
        ),
        "{:?}",
        reports(&out)
    );
}

#[test]
fn a_user_pause_after_settle_sends_an_explicit_pause_while_play_is_pending() {
    // The helper reports a pre-start Paused, which leaves the play intent active. Long past SETTLE, the user pauses:
    // the engine must still send Pause so the supervisor cancels a play it may be holding behind volume.
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.player(
        ms(0),
        window(1, Some(slot(1, "a1")), [None, None], true, 0),
        &mut helper,
    );
    engine.notice(ms(10), now_playing("a1"), &mut helper);
    let out = engine.notice(ms(20), state(Playback::Paused), &mut helper);
    assert!(reports(&out).is_empty(), "{:?}", reports(&out));
    helper.take();
    engine.player(ms(10_000), PlayerCommand::Pause, &mut helper);
    let taken = helper.take();
    assert!(
        taken.contains(&"pause".to_owned()),
        "an explicit Pause goes out even though the helper already reports a settled Paused: {taken:?}"
    );
    assert!(
        taken.contains(&"target a1 0 stopped".to_owned()),
        "{taken:?}"
    );

    // Stopping the item in the same pending state also sends the explicit Pause.
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.player(
        ms(0),
        window(1, Some(slot(1, "a1")), [None, None], true, 0),
        &mut helper,
    );
    engine.notice(ms(10), now_playing("a1"), &mut helper);
    let out = engine.notice(ms(20), state(Playback::Paused), &mut helper);
    assert!(reports(&out).is_empty(), "{:?}", reports(&out));
    helper.take();
    engine.player(ms(10_000), PlayerCommand::ResetSession, &mut helper);
    let taken = helper.take();
    assert!(
        taken.contains(&"pause".to_owned()),
        "stopping a pending item sends an explicit Pause even with a settled Paused report: {taken:?}"
    );
}

#[test]
fn recovery_waits_for_a_fresh_playing_report_to_confirm_again() {
    let (mut engine, mut helper) = playing(0);
    helper.take();
    engine.notice(ms(2_000), Notice::Status(Status::Recovering), &mut helper);
    engine.notice(ms(3_000), Notice::Status(Status::Ready), &mut helper);
    helper.take();
    // The new page reports Playing; that fresh report is the confirmation.
    let out = engine.notice(ms(3_100), state(Playback::Playing), &mut helper);
    assert!(matches!(
        reports(&out).as_slice(),
        [PlayerReport::Started { entry: started }] if *started == entry(1)
    ));
    let out = engine.notice(ms(3_200), now_playing("a1"), &mut helper);
    assert!(
        !reports(&out)
            .iter()
            .any(|r| matches!(r, PlayerReport::Started { .. })),
        "NowPlaying after the fresh Playing does not confirm twice"
    );
}

/// After the start MusicKit can wait for sound again: loading the rest, a slow network, a seek. Only the clock waits; the
/// song stays started, so nothing else sees a pause or a new start.
#[test]
fn a_wait_for_sound_after_the_start_holds_the_clock_once_and_lets_it_go() {
    let (mut engine, mut helper) = playing(0);
    let held = |held| PlayerReport::Held {
        entry: entry(1),
        held,
    };
    let out = engine.notice(ms(1_000), state(Playback::Waiting), &mut helper);
    assert_eq!(reports(&out), [held(true)]);
    for wait in [Playback::Stalled, Playback::Loading, Playback::Seeking] {
        let out = engine.notice(ms(1_100), state(wait), &mut helper);
        assert!(reports(&out).is_empty(), "{wait:?}: {out:?}");
    }
    let out = engine.notice(ms(1_500), state(Playback::Playing), &mut helper);
    assert_eq!(reports(&out), [held(false)], "no second Started");
    assert!(helper.take().is_empty(), "no command to the helper");
    let out = engine.notice(ms(2_000), state(Playback::Seeking), &mut helper);
    assert_eq!(reports(&out), [held(true)]);
    let out = engine.notice(ms(2_100), state(Playback::Playing), &mut helper);
    assert_eq!(reports(&out), [held(false)]);
    // Paused, waiting is no wait for sound.
    engine.player(ms(5_000), PlayerCommand::Pause, &mut helper);
    engine.notice(ms(5_100), state(Playback::Paused), &mut helper);
    let out = engine.notice(ms(5_200), state(Playback::Waiting), &mut helper);
    assert!(
        !reports(&out)
            .iter()
            .any(|r| matches!(r, PlayerReport::Held { .. })),
        "{out:?}"
    );
}

/// Before the start, Loading and Waiting are part of starting: the pending start already holds the clock.
#[test]
fn a_wait_before_the_start_is_no_hold() {
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.player(
        ms(0),
        window(1, Some(slot(1, "a1")), [None, None], true, 0),
        &mut helper,
    );
    engine.notice(ms(10), now_playing("a1"), &mut helper);
    for wait in [Playback::Loading, Playback::Waiting, Playback::Stalled] {
        let out = engine.notice(ms(20), state(wait), &mut helper);
        assert!(reports(&out).is_empty(), "{wait:?}: {out:?}");
    }
    let out = engine.notice(ms(30), state(Playback::Playing), &mut helper);
    assert_eq!(reports(&out), [PlayerReport::Started { entry: entry(1) }]);
}
