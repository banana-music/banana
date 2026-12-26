//! Listen together's Apple Music lookups: asked only with a sign-in, a song found may play, and nothing outlives the account.

use super::*;

fn signed_in() -> Router {
    let (mut router, _) = router();
    router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
        "us", "f1",
    ))));
    router.take_apple_requests();
    router
}

/// The Listen together lookups among the work for the Apple worker.
fn listen_asks(router: &mut Router) -> Vec<AppleRequest> {
    router
        .take_apple_requests()
        .into_iter()
        .filter(|request| matches!(request, AppleRequest::ListenLookup { .. }))
        .collect()
}

fn looked(router: &mut Router, lookup: u32, found: AppleListenFound) {
    router.apple_event(AppleEvent::ListenLooked { lookup, found });
}

#[test]
fn a_listen_lookup_asks_by_the_catalog_id_alone_and_a_song_found_may_play() {
    let mut router = signed_in();
    assert_eq!(router.ask_apple_listen(7, cid("1440857781")), None);
    assert_eq!(
        listen_asks(&mut router),
        [AppleRequest::ListenLookup {
            lookup: 7,
            song: cid("1440857781"),
        }]
    );
    // Apple offers the song here under another id: that one plays.
    let here = apple("1440857782", "Paper Boats");
    assert!(router.allowed_apple_track(&here.identity).is_none());
    looked(
        &mut router,
        7,
        AppleListenFound::Song(Box::new(here.clone())),
    );
    assert_eq!(
        router.take_apple_listen_looked(),
        [(7, AppleListenFound::Song(Box::new(here.clone())))]
    );
    assert!(router.allowed_apple_track(&here.identity).is_some());
    // Answered once: a second answer, or one for a lookup never asked, is dropped.
    looked(&mut router, 7, AppleListenFound::NotHere);
    looked(&mut router, 9, AppleListenFound::NotHere);
    assert!(router.take_apple_listen_looked().is_empty());
}

#[test]
fn a_song_only_a_guest_named_may_play_but_only_apple_names_it() {
    let mut router = signed_in();
    let real = apple("1440857781", "Paper Boats");
    let asked = apple("1440857781", "False Name");
    router.allow_song_as_asked(&asked);
    assert_eq!(router.allowed_apple_track(&real.identity), Some(&asked));
    assert_eq!(router.named_song(&real.identity), None);
    // An open page of Apple's names it, and so does a lookup.
    router.allow_apple_browse_tracks(4, [real.clone()]);
    assert_eq!(router.named_song(&real.identity), Some(&real));
    router.allow_song_as_asked(&asked);
    router.allow_apple_listen_track(&real);
    assert_eq!(router.named_song(&real.identity), Some(&real));
}

#[test]
fn a_library_upload_is_never_a_listen_song() {
    let mut router = signed_in();
    assert_eq!(router.ask_apple_listen(3, cid("1440857781")), None);
    let upload = upload_only("i.KoJeg8VCZ5PRJ");
    looked(
        &mut router,
        3,
        AppleListenFound::Song(Box::new(upload.clone())),
    );
    assert_eq!(
        router.take_apple_listen_looked(),
        [(3, AppleListenFound::NotHere)]
    );
    assert!(router.allowed_apple_track(&upload.identity).is_none());
}

#[test]
fn without_a_sign_in_nothing_is_asked_and_a_sign_out_answers_what_waits() {
    let mut off = Router::new(HostMode::Demo);
    assert_eq!(
        off.ask_apple_listen(1, cid("1440857781")),
        Some(AppleListenFound::Off)
    );
    let (mut router, _) = router();
    router.apple_event(AppleEvent::Status {
        state: AppleState::SignedOut,
        reason: None,
    });
    assert_eq!(
        router.ask_apple_listen(1, cid("1440857781")),
        Some(AppleListenFound::NotConnected)
    );
    assert!(listen_asks(&mut router).is_empty());

    let mut router = signed_in();
    assert_eq!(router.ask_apple_listen(2, cid("1440857781")), None);
    router.relay(Inbound::AppleSignOut);
    assert_eq!(
        router.take_apple_listen_looked(),
        [(2, AppleListenFound::NotConnected)]
    );
    // The late answer of the old account names no song.
    let late = apple("1440857781", "Old song");
    looked(
        &mut router,
        2,
        AppleListenFound::Song(Box::new(late.clone())),
    );
    assert!(router.take_apple_listen_looked().is_empty());
    assert!(router.allowed_apple_track(&late.identity).is_none());
}

#[test]
fn while_apple_music_starts_a_lookup_is_tried_again_not_given_up() {
    let (mut router, _) = router();
    // Connected, the sign-in not confirmed yet.
    assert_eq!(
        router.ask_apple_listen(1, cid("1440857781")),
        Some(AppleListenFound::Failed)
    );
    for state in [AppleState::Starting, AppleState::Recovering] {
        router.apple_event(AppleEvent::Status {
            state,
            reason: None,
        });
        assert_eq!(
            router.ask_apple_listen(2, cid("1440857781")),
            Some(AppleListenFound::Failed),
            "{state:?}"
        );
    }
    router.apple_event(AppleEvent::Status {
        state: AppleState::Unavailable,
        reason: None,
    });
    assert_eq!(
        router.ask_apple_listen(3, cid("1440857781")),
        Some(AppleListenFound::Off)
    );
    assert!(listen_asks(&mut router).is_empty());
}

#[test]
fn only_the_newest_lookups_wait() {
    let mut router = signed_in();
    for lookup in 0..=APPLE_LISTEN_REQUESTS as u32 {
        assert_eq!(router.ask_apple_listen(lookup, cid("1440857781")), None);
    }
    looked(&mut router, 0, AppleListenFound::NotHere);
    looked(&mut router, 1, AppleListenFound::NotHere);
    assert_eq!(
        router.take_apple_listen_looked(),
        [(1, AppleListenFound::NotHere)]
    );
}
