use super::*;

fn fresh_click(out: &[Outbound]) -> Option<u32> {
    out.iter().find_map(|m| match m {
        Outbound::AppleStatus {
            state: AppleState::SignedOut,
            click,
            ..
        } => *click,
        _ => None,
    })
}

/// Sol (98ec8ea) finding 1: a legitimate click that arrives after a newer status burned that status's value. The card
/// gets a fresh value so Sign in works again, a bounded number of times per helper status, so a loop cannot farm them.
#[test]
fn a_stale_click_gets_a_fresh_sign_in_value_a_few_times() {
    let (mut router, _) = router();
    let status = router.apple_event(AppleEvent::Status {
        state: AppleState::SignedOut,
        reason: None,
    });
    let old = fresh_click(&status).expect("a value");
    let status = router.apple_event(AppleEvent::Status {
        state: AppleState::SignedOut,
        reason: None,
    });
    let current = fresh_click(&status).expect("a newer value");
    // The click of the older button arrives late.
    let out = router.relay(Inbound::AppleSignIn { click: old });
    assert!(matches!(
        out.first(),
        Some(Outbound::Error {
            code: IpcError::NotAllowed
        })
    ));
    let fresh = fresh_click(&out).expect("a fresh value after the refusal");
    assert_ne!(fresh, current);
    assert!(router.take_apple_requests().is_empty());
    // The fresh value signs in.
    assert!(
        router
            .relay(Inbound::AppleSignIn { click: fresh })
            .is_empty()
    );
    assert_eq!(router.take_apple_requests(), [AppleRequest::SignIn]);
    // The burned value stays refused, also once the attempt ended.
    router.apple_event(AppleEvent::Status {
        state: AppleState::SignedOut,
        reason: None,
    });
    assert!(matches!(
        router
            .relay(Inbound::AppleSignIn { click: current })
            .first(),
        Some(Outbound::Error {
            code: IpcError::NotAllowed
        })
    ));
    assert!(router.take_apple_requests().is_empty());
    // Bounded: after a few refreshes without a helper status, a refusal is only an error.
    let (mut router, _) = self::router();
    router.apple_event(AppleEvent::Status {
        state: AppleState::SignedOut,
        reason: None,
    });
    let mut refreshed = 0;
    for _ in 0..10 {
        if fresh_click(&router.relay(Inbound::AppleSignIn { click: 0 })).is_some() {
            refreshed += 1;
        }
    }
    assert_eq!(refreshed, MAX_CLICK_REFRESHES);
    assert!(router.take_apple_requests().is_empty());
    // A helper status starts the count again.
    router.apple_event(AppleEvent::Status {
        state: AppleState::SignedOut,
        reason: None,
    });
    assert!(fresh_click(&router.relay(Inbound::AppleSignIn { click: 0 })).is_some());
    // Not while signed in, and not while an accepted attempt is under way: that attempt ends with its own status.
    let (mut router, _) = self::router();
    assert!(refused(
        &router.relay(Inbound::AppleSignIn { click: 0 }),
        IpcError::NotAllowed
    ));
    let status = router.apple_event(AppleEvent::Status {
        state: AppleState::SignedOut,
        reason: None,
    });
    let click = fresh_click(&status).unwrap();
    assert!(router.relay(Inbound::AppleSignIn { click }).is_empty());
    assert!(refused(
        &router.relay(Inbound::AppleSignIn { click }),
        IpcError::NotAllowed
    ));
}

#[test]
fn a_click_value_signs_in_once_and_only_while_signed_out() {
    let (mut router, _) = router();
    assert!(
        refused(
            &router.relay(Inbound::AppleSignIn { click: 5 }),
            IpcError::NotAllowed
        ),
        "connected"
    );
    let status = router.apple_event(AppleEvent::Status {
        state: AppleState::SignedOut,
        reason: None,
    });
    let [
        Outbound::AppleStatus {
            click: Some(click), ..
        },
    ] = status.as_slice()
    else {
        panic!("a click value with the Sign in button: {status:?}");
    };
    let click = *click;
    // A wrong value is refused and burns the current one; the card gets a fresh value (see the stale click test).
    let out = router.relay(Inbound::AppleSignIn { click: click ^ 1 });
    assert!(matches!(
        out.first(),
        Some(Outbound::Error {
            code: IpcError::NotAllowed
        })
    ));
    assert!(router.take_apple_requests().is_empty());
    // The burned value stays burned, so it cannot be guessed in a loop.
    assert!(matches!(
        router.relay(Inbound::AppleSignIn { click }).first(),
        Some(Outbound::Error {
            code: IpcError::NotAllowed
        })
    ));
    assert!(router.take_apple_requests().is_empty());
    let status = router.apple_event(AppleEvent::Status {
        state: AppleState::SignedOut,
        reason: None,
    });
    let [
        Outbound::AppleStatus {
            click: Some(click), ..
        },
    ] = status.as_slice()
    else {
        panic!("a new value");
    };
    let click = *click;
    assert!(router.relay(Inbound::AppleSignIn { click }).is_empty());
    assert_eq!(router.take_apple_requests(), [AppleRequest::SignIn]);
    assert!(
        refused(
            &router.relay(Inbound::AppleSignIn { click }),
            IpcError::NotAllowed
        ),
        "one shot; the attempt under way ends with its own status"
    );
    // Other states carry no value.
    let status = router.apple_event(AppleEvent::Status {
        state: AppleState::Connected,
        reason: None,
    });
    assert!(matches!(
        status.as_slice(),
        [Outbound::AppleStatus { click: None, .. }]
    ));
}

/// The player started for this Sign in, so its first status burned the click. The attempt goes on without a second one.
#[test]
fn a_sign_in_that_waited_for_the_player_offers_no_second_one() {
    let (mut router, _) = router();
    let status = |state| AppleEvent::Status {
        state,
        reason: None,
    };
    let click = fresh_click(&router.apple_event(status(AppleState::SignedOut))).expect("a value");
    router.relay(Inbound::AppleSignIn { click });
    assert_eq!(router.take_apple_requests(), [AppleRequest::SignIn]);
    router.apple_event(status(AppleState::Starting));
    let out = router.apple_event(AppleEvent::SigningIn);
    assert!(matches!(
        out.as_slice(),
        [Outbound::AppleStatus {
            state: AppleState::SignedOut,
            reason: None,
            click: None,
            storefront: None,
        }]
    ));
    let out = router.relay(Inbound::AppleSignIn { click });
    assert!(fresh_click(&out).is_none());
    assert!(router.take_apple_requests().is_empty());
    let out = router.apple_event(status(AppleState::SignedOut));
    assert!(fresh_click(&out).is_some(), "the attempt ended");
}
