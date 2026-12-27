use super::*;

#[test]
fn engine_restarted_only_when_the_supervisor_gives_up_a_restore_lapses_or_the_user_retries() {
    use banana_apple::machine::UnavailableReason as Why;
    let restarted = |out: &[EngineOut]| reports(out).contains(&PlayerReport::EngineRestarted);
    // A restart that restores the item is invisible.
    let (mut engine, mut helper) = playing(0);
    assert!(!restarted(&engine.notice(
        ms(1_000),
        Notice::Status(Status::Recovering),
        &mut helper
    )));
    assert!(!restarted(&engine.notice(
        ms(9_000),
        Notice::Status(Status::Ready),
        &mut helper
    )));
    // A loss older than the resume limit did not come back.
    assert!(!restarted(&engine.notice(
        ms(10_000),
        Notice::Status(Status::Recovering),
        &mut helper
    )));
    assert!(restarted(&engine.notice(
        ms(140_000),
        Notice::Status(Status::Ready),
        &mut helper
    )));
    // Given up: once.
    let (mut engine, mut helper) = playing(0);
    assert!(restarted(&engine.notice(
        ms(1_000),
        Notice::Status(Status::Unavailable(Why::HelperFailing)),
        &mut helper
    )));
    assert!(!restarted(&engine.retry(&mut helper)), "already told");
    assert_eq!(helper.retries, 1);
    // Retry from protected playback: the item starts over in the core.
    let (mut engine, mut helper) = playing(0);
    engine.notice(
        ms(1_000),
        Notice::Status(Status::CdmUnavailable(None)),
        &mut helper,
    );
    assert!(restarted(&engine.retry(&mut helper)));
    // Without an Apple item there is nothing to restart.
    let mut engine = AppleEngine::default();
    assert!(!restarted(&engine.notice(
        ms(1_000),
        Notice::Status(Status::Unavailable(Why::HelperFailing)),
        &mut helper
    )));
}

#[test]
fn playback_failures_name_a_reason_and_an_expired_authorization_suspends() {
    let (mut engine, mut helper) = playing(0);
    let out = engine.notice(
        ms(1_000),
        failed("The user's subscription has lapsed"),
        &mut helper,
    );
    assert_eq!(
        reports(&out),
        [PlayerReport::Failed {
            entry: entry(1),
            reason: UnavailableReason::SubscriptionInactive
        }]
    );
    assert_eq!(helper.take(), ["pause", "target a1 0 stopped"]);
    // A restricted current item stays on the same paused entry: pause first so a failed queue load cannot leave
    // the previous track playing, and never advance to another occurrence.
    let (mut engine, mut helper) = playing(0);
    let out = engine.notice(
        ms(1_000),
        failed("CONTENT_RESTRICTED explicit content"),
        &mut helper,
    );
    assert_eq!(
        reports(&out),
        [PlayerReport::Failed {
            entry: entry(1),
            reason: UnavailableReason::Restricted
        }]
    );
    assert_eq!(helper.take(), ["pause", "target a1 0 stopped"]);
    let (mut engine, mut helper) = playing(0);
    let out = engine.notice(
        ms(1_000),
        failed("AUTHORIZATION_ERROR: not authorized"),
        &mut helper,
    );
    assert!(out.contains(&EngineOut::Event(AppleEvent::Account(
        AppleAccount::Expired
    ))));
    for (message, reason) in [
        (
            "CONTENT_RESTRICTED explicit content",
            UnavailableReason::Restricted,
        ),
        (
            "NETWORK_ERROR: request timed out",
            UnavailableReason::Connection,
        ),
        (
            "This item is not available in your storefront",
            UnavailableReason::NotInStorefront,
        ),
        ("decode failed", UnavailableReason::Unknown),
        // Words that only look like a region.
        (
            "play() is not available in this context",
            UnavailableReason::Unknown,
        ),
        ("region of the buffer", UnavailableReason::Unknown),
        // The helper leads with MusicKit's reason code (and, for a restriction, MusicKit's own web flag). The code
        // decides, whatever language the text after it is in.
        (
            "CONTENT_RESTRICTED: Content restricted [web restrictions flag on]",
            UnavailableReason::Restricted,
        ),
        (
            "CONTENT_RESTRICTED: Conteudo restrito [web restrictions flag off]",
            UnavailableReason::Restricted,
        ),
        (
            "SUBSCRIPTION_ERROR: Assinatura necessaria",
            UnavailableReason::SubscriptionInactive,
        ),
        ("TOKEN_EXPIRED: x", UnavailableReason::AuthorizationExpired),
        ("GEO_BLOCK: x", UnavailableReason::NotInStorefront),
        // A known code is never overridden by words in the text, and an unknown code is an honest unknown.
        (
            "CONTENT_UNAVAILABLE: restricted in your region",
            UnavailableReason::Unknown,
        ),
        (
            "MEDIA_KEY: explicit parental restricted",
            UnavailableReason::Unknown,
        ),
    ] {
        assert_eq!(failure_reason(message), reason, "{message}");
    }
    // No Apple item: nothing to fail.
    let mut engine = AppleEngine::default();
    assert!(reports(&engine.notice(ms(0), failed("subscription"), &mut helper)).is_empty());
}

#[test]
fn each_restriction_source_has_its_own_log_line() {
    for (message, line) in [
        (
            "CONTENT_RESTRICTED: Content restricted [web restrictions flag on, storefront default]",
            "apple playback failed: restricted, MusicKit storefront default kept after a sign-out, restart Banana",
        ),
        (
            "CONTENT_RESTRICTED: Content restricted [web restrictions flag off]",
            "apple playback failed: restricted by Apple, MusicKit web restrictions flag off",
        ),
        (
            "CONTENT_RESTRICTED: Content restricted",
            "apple playback failed: restricted",
        ),
    ] {
        let (mut engine, mut helper) = playing(0);
        let out = engine.notice(ms(1_000), failed(message), &mut helper);
        assert!(out.contains(&EngineOut::Log(line)), "{message}: {out:?}");
    }
}

#[test]
fn a_refused_play_after_a_restricted_queue_changes_nothing_and_logs_the_web_flag() {
    // MusicKit removed the explicit song itself (its web restrictions flag is on): the item is restricted and paused.
    let (mut engine, mut helper) = playing(0);
    let out = engine.notice(
        ms(1_000),
        failed("CONTENT_RESTRICTED: Content restricted [web restrictions flag on]"),
        &mut helper,
    );
    assert_eq!(
        reports(&out),
        [PlayerReport::Failed {
            entry: entry(1),
            reason: UnavailableReason::Restricted
        }]
    );
    assert!(out.contains(&EngineOut::Log(
        "apple playback failed: restricted, MusicKit web restrictions flag on from Apple's sign-in answer"
    )));
    helper.take();
    // The helper then refuses the play queued behind the failed load. That refusal is not a failure of the page or of
    // the sign in: no report, no status change, no command, no account event.
    let refused = engine.notice(
        ms(1_010),
        event(Event::Error(HelperError {
            code: ErrorCode::QueueNotLoaded,
            message: "queue not loaded".into(),
        })),
        &mut helper,
    );
    assert_eq!(
        refused,
        [EngineOut::Log("apple play refused: queue not loaded")]
    );
    assert!(helper.take().is_empty());
}

/// The song after a1 is loaded and its play is on the way.
fn next_song(t: u64, position_ms: u32) -> (AppleEngine, FakeHelper) {
    let (mut engine, mut helper) = playing(0);
    engine.player(
        ms(t),
        window(2, Some(slot(2, "a2")), [None, None], true, position_ms),
        &mut helper,
    );
    helper.take();
    (engine, helper)
}

fn answered(message: &str, id: u32) -> Notice {
    Notice::Event(Received {
        event: Event::Error(HelperError {
            code: ErrorCode::PlaybackFailed,
            message: message.into(),
        }),
        reply_to: Some(id),
    })
}

fn code_line(code: &str, played: bool, again: bool) -> EngineOut {
    EngineOut::Failure {
        code: code.into(),
        played,
        again,
    }
}

const LOADING: [PlayerReport; 1] = [PlayerReport::Loading {
    entry: EntryId::from_raw(2),
}];

fn gave_up(reason: UnavailableReason) -> [PlayerReport; 1] {
    [PlayerReport::Failed {
        entry: entry(2),
        reason,
    }]
}

#[test]
fn a_song_that_fails_for_no_known_reason_is_loaded_once_more_and_plays() {
    for message in [
        "MEDIA_SESSION: unknown",
        "NETWORK_ERROR: network",
        "unknown",
    ] {
        let (mut engine, mut helper) = next_song(1_000, 0);
        let out = engine.notice(ms(2_000), failed(message), &mut helper);
        assert_eq!(reports(&out), LOADING, "loading, not failed");
        assert_eq!(helper.take(), ["pause", "target a2 0 playing"]);
        // The same failure told a second time, and what the player says meanwhile, change nothing.
        for notice in [
            failed(message),
            now_playing("a2"),
            state(Playback::Playing),
            state(Playback::Ended),
            time(50.0),
        ] {
            assert!(reports(&engine.notice(ms(2_100), notice, &mut helper)).is_empty());
        }
        engine.tick(ms(2_900), &mut helper);
        assert!(helper.take().is_empty(), "a short wait first");
        engine.tick(ms(3_000), &mut helper);
        assert_eq!(
            helper.take(),
            ["target a2 0 playing", "setQueue a2", "play"]
        );
        engine.notice(ms(3_500), now_playing("a2"), &mut helper);
        let out = engine.notice(ms(3_600), state(Playback::Playing), &mut helper);
        assert_eq!(reports(&out), [PlayerReport::Started { entry: entry(2) }]);
        engine.tick(ms(60_000), &mut helper);
        assert!(helper.take().is_empty(), "nothing more to do");
    }
}

#[test]
fn a_second_failure_shows_the_message_and_retry_loads_the_song_again() {
    let (mut engine, mut helper) = next_song(1_000, 0);
    let out = engine.notice(ms(2_000), failed("MEDIA_SESSION: unknown"), &mut helper);
    assert!(out.contains(&code_line("MEDIA_SESSION", false, true)));
    engine.tick(ms(3_000), &mut helper);
    helper.take();
    let out = engine.notice(ms(4_000), failed("MEDIA_SESSION: unknown"), &mut helper);
    assert!(out.contains(&code_line("MEDIA_SESSION", false, false)));
    assert_eq!(reports(&out), gave_up(UnavailableReason::Unknown));
    assert_eq!(helper.take(), ["pause", "target a2 0 stopped"]);
    engine.tick(ms(60_000), &mut helper);
    assert!(helper.take().is_empty(), "no loop");
    // Retry: the song is loaded, since the player may have none. The turn has had its automatic try.
    engine.player(ms(61_000), PlayerCommand::Play, &mut helper);
    assert_eq!(
        helper.take(),
        ["target a2 0 playing", "setQueue a2", "play"]
    );
    let out = engine.notice(ms(62_000), failed("MEDIA_SESSION: unknown"), &mut helper);
    assert_eq!(reports(&out), gave_up(UnavailableReason::Unknown));
}

#[test]
fn a_song_that_stops_in_the_middle_goes_on_from_there() {
    let (mut engine, mut helper) = next_song(1_000, 0);
    engine.notice(ms(1_500), now_playing("a2"), &mut helper);
    engine.notice(ms(1_600), state(Playback::Playing), &mut helper);
    engine.notice(ms(60_000), time(58.0), &mut helper);
    helper.take();
    let out = engine.notice(ms(61_000), failed("NETWORK_ERROR: network"), &mut helper);
    assert_eq!(reports(&out), LOADING);
    assert!(out.contains(&code_line("NETWORK_ERROR", true, true)));
    helper.take();
    // A seek during the wait only moves the place it starts from.
    engine.player(
        ms(61_200),
        PlayerCommand::Seek {
            position_ms: 70_000,
        },
        &mut helper,
    );
    assert_eq!(helper.take(), ["target a2 70 playing"]);
    engine.tick(ms(62_000), &mut helper);
    assert_eq!(
        helper.take(),
        ["target a2 70 playing", "setQueue a2", "seek 70", "play"]
    );
    // The new load starts at 0 before its seek lands: the position does not jump back.
    engine.notice(ms(62_100), now_playing("a2"), &mut helper);
    assert!(reports(&engine.notice(ms(62_200), time(0.1), &mut helper)).is_empty());
    let out = engine.notice(ms(62_500), state(Playback::Playing), &mut helper);
    assert_eq!(reports(&out), [PlayerReport::Started { entry: entry(2) }]);
}

#[test]
fn failures_with_a_known_reason_are_not_tried_again() {
    for (message, reason) in [
        (
            "CONTENT_RESTRICTED: restricted",
            UnavailableReason::Restricted,
        ),
        (
            "SUBSCRIPTION_ERROR: subscription",
            UnavailableReason::SubscriptionInactive,
        ),
        (
            "TOKEN_EXPIRED: authorization",
            UnavailableReason::AuthorizationExpired,
        ),
        ("GEO_BLOCK: storefront", UnavailableReason::NotInStorefront),
    ] {
        let (mut engine, mut helper) = next_song(1_000, 0);
        let out = engine.notice(ms(2_000), failed(message), &mut helper);
        assert_eq!(reports(&out), gave_up(reason), "{message}");
        helper.take();
        engine.tick(ms(5_000), &mut helper);
        assert!(helper.take().is_empty(), "{message}");
        // Also when it comes out while the song waits for its second try.
        let (mut engine, mut helper) = next_song(1_000, 0);
        engine.notice(ms(2_000), failed("unknown"), &mut helper);
        let out = engine.notice(ms(2_100), failed(message), &mut helper);
        assert_eq!(reports(&out), gave_up(reason), "{message}");
        helper.take();
        engine.tick(ms(5_000), &mut helper);
        assert!(helper.take().is_empty(), "{message}");
    }
}

#[test]
fn pause_stop_another_song_and_the_time_limit_end_the_wait() {
    // Pause: nothing starts by itself, and Play loads the song.
    let (mut engine, mut helper) = next_song(1_000, 0);
    engine.notice(ms(2_000), failed("unknown"), &mut helper);
    engine.player(ms(2_200), PlayerCommand::Pause, &mut helper);
    helper.take();
    engine.tick(ms(5_000), &mut helper);
    assert!(helper.take().is_empty());
    engine.player(ms(6_000), PlayerCommand::Play, &mut helper);
    assert_eq!(
        helper.take(),
        ["target a2 0 playing", "setQueue a2", "play"]
    );
    // Stop.
    let (mut engine, mut helper) = next_song(1_000, 0);
    engine.notice(ms(2_000), failed("unknown"), &mut helper);
    engine.player(ms(2_200), PlayerCommand::ResetSession, &mut helper);
    helper.take();
    engine.tick(ms(5_000), &mut helper);
    assert!(helper.take().is_empty());
    // Another song: only that one is loaded, and it has a try of its own.
    let (mut engine, mut helper) = next_song(1_000, 0);
    engine.notice(ms(2_000), failed("unknown"), &mut helper);
    engine.player(
        ms(2_200),
        window(3, Some(slot(3, "a3")), [None, None], true, 0),
        &mut helper,
    );
    helper.take();
    engine.tick(ms(5_000), &mut helper);
    assert!(helper.take().is_empty());
    let out = engine.notice(ms(5_100), failed("unknown"), &mut helper);
    assert_eq!(reports(&out), [PlayerReport::Loading { entry: entry(3) }]);
    // The 30 seconds of a start count from the first try.
    let (mut engine, mut helper) = next_song(1_000, 0);
    engine.notice(ms(30_500), failed("unknown"), &mut helper);
    helper.take();
    let out = engine.tick(ms(31_100), &mut helper);
    assert_eq!(
        reports(&out),
        [PlayerReport::Paused {
            entry: entry(2),
            position_ms: 0
        }]
    );
    assert_eq!(helper.take(), ["pause", "target a2 0 stopped"]);
    engine.tick(ms(40_000), &mut helper);
    assert!(helper.take().is_empty());
}

/// A song that waits while the helper restarts is loaded once, when it is back.
#[test]
fn a_restart_of_the_helper_during_the_wait_loads_the_song_once() {
    let (mut engine, mut helper) = next_song(1_000, 0);
    engine.notice(ms(2_000), failed("unknown"), &mut helper);
    engine.notice(ms(2_100), Notice::Status(Status::Recovering), &mut helper);
    helper.take();
    engine.notice(ms(2_500), Notice::Status(Status::Ready), &mut helper);
    assert_eq!(
        helper.take(),
        ["target a2 0 playing", "setQueue a2", "play"]
    );
    engine.tick(ms(9_000), &mut helper);
    assert!(helper.take().is_empty());
}

/// The answer to a command of the song before must not be taken for a failure of this one.
#[test]
fn a_late_answer_about_the_song_before_does_not_fail_this_one() {
    let (mut engine, mut helper) = playing(0);
    engine.player(ms(500), PlayerCommand::Pause, &mut helper);
    engine.player(ms(600), PlayerCommand::Play, &mut helper);
    let old = helper.last_id;
    engine.player(
        ms(1_000),
        window(2, Some(slot(2, "a2")), [None, None], true, 0),
        &mut helper,
    );
    helper.take();
    for message in ["AbortError", "CONTENT_RESTRICTED: restricted"] {
        let out = engine.notice(ms(1_100), answered(message, old), &mut helper);
        assert!(reports(&out).is_empty(), "{message}: {out:?}");
        assert!(helper.take().is_empty(), "{message}");
    }
    // An answer to its own play is about it.
    let own = helper.last_id;
    let out = engine.notice(ms(1_200), answered("AbortError", own), &mut helper);
    assert_eq!(reports(&out), LOADING);
    // After the second load the answers to the first one are old too.
    engine.tick(ms(2_200), &mut helper);
    helper.take();
    let out = engine.notice(ms(2_300), answered("AbortError", own), &mut helper);
    assert!(reports(&out).is_empty());
    // The end of the sign in concerns every song.
    let out = engine.notice(
        ms(2_400),
        answered("TOKEN_EXPIRED: authorization", old),
        &mut helper,
    );
    assert_eq!(
        reports(&out),
        gave_up(UnavailableReason::AuthorizationExpired)
    );
}

#[test]
fn the_log_gets_a_short_code_and_nothing_else_of_the_message() {
    for (message, code) in [
        ("MEDIA_SESSION: unknown", "MEDIA_SESSION"),
        (
            "CONTENT_RESTRICTED: restricted [web restrictions flag on]",
            "CONTENT_RESTRICTED",
        ),
        ("AbortError", "AbortError"),
        ("network", "network"),
        ("unknown", "none"),
        ("", "none"),
        ("Walk by Pantera failed", "none"),
        ("1440837096: x", "none"),
        ("A1440837096: x", "none"),
        ("eyJhbGciOiJFUzI1NiJ9.x.y", "none"),
        ("https://example.com/a: x", "none"),
    ] {
        assert_eq!(failure_code(message), code, "{message}");
    }
}

#[test]
fn a_song_the_player_did_not_find_waits_for_the_catalog_before_its_second_try() {
    use CatalogAnswer::{Gone, Missing, Playable, Unclear};
    let failing = || {
        let (mut engine, mut helper) = next_song(1_000, 0);
        let out = engine.notice(ms(2_000), failed("NOT_FOUND: x"), &mut helper);
        assert_eq!(reports(&out), LOADING);
        assert!(out.iter().any(|out| matches!(out,
            EngineOut::Lookup { items, .. } if *items == [(entry(2), "a2".to_owned())])));
        engine.tick(ms(2_500), &mut helper);
        assert_eq!(
            helper.take(),
            ["pause", "target a2 0 playing"],
            "no blind try"
        );
        (engine, helper)
    };
    for answer in [Playable, Unclear] {
        let (mut engine, mut helper) = failing();
        assert!(engine.confirmed(WindowRev(1), entry(2), answer).is_empty());
        engine.tick(ms(2_900), &mut helper);
        assert!(helper.take().is_empty(), "the short wait first");
        engine.tick(ms(3_000), &mut helper);
        assert_eq!(
            helper.take(),
            ["target a2 0 playing", "setQueue a2", "play"]
        );
    }
    for (answer, reason) in [
        (Missing, UnavailableReason::NotInStorefront),
        (Gone, UnavailableReason::Unknown),
    ] {
        let (mut engine, mut helper) = failing();
        engine.confirmed(WindowRev(1), entry(2), answer);
        assert_eq!(
            reports(&engine.tick(ms(4_100), &mut helper)),
            gave_up(reason)
        );
        assert_eq!(helper.take(), ["target a2 0 stopped"]);
        engine.tick(ms(60_000), &mut helper);
        assert!(helper.take().is_empty(), "no loop");
    }
    // Without an answer the second try goes out all the same.
    let (mut engine, mut helper) = failing();
    engine.tick(ms(10_000), &mut helper);
    assert_eq!(
        helper.take(),
        ["target a2 0 playing", "setQueue a2", "play"]
    );
}

#[test]
fn altered_player_files_are_told_apart_from_a_start_that_failed() {
    use banana_apple::machine::UnavailableReason as Why;
    for (why, reason) in [
        (Why::HelperAltered, AppleReason::HelperAltered),
        (Why::ConfigureFailed, AppleReason::ConfigureFailed),
    ] {
        let (mut engine, mut helper) = playing(0);
        engine.notice(
            ms(1_000),
            Notice::Status(Status::Unavailable(why)),
            &mut helper,
        );
        assert_eq!(
            engine.status_event(),
            AppleEvent::Status {
                state: AppleState::Unavailable,
                reason: Some(reason),
            }
        );
    }
}
