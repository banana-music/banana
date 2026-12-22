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
