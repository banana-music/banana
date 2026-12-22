use super::*;
use banana_ipc::AppleFavoriteResult as Told;

fn like(router: &mut Router, id: u32, song: &str) -> Vec<Outbound> {
    router.relay_with_id(id, Inbound::AppleFavorite { song: cid(song) })
}

fn told(out: &[Outbound]) -> Vec<(u32, Told)> {
    out.iter()
        .filter_map(|message| match message {
            Outbound::AppleFavorite { request, result } => Some((*request, *result)),
            _ => None,
        })
        .collect()
}

fn asked(router: &mut Router) -> Vec<AppleRequest> {
    router
        .take_apple_requests()
        .into_iter()
        .filter(|request| matches!(request, AppleRequest::Favorite { .. }))
        .collect()
}

#[test]
fn only_a_known_song_is_sent_and_only_while_connected() {
    let (mut router, _) = router();
    assert_eq!(told(&like(&mut router, 3, "100")), [(3, Told::NotListed)]);
    found(&mut router, &[apple("100", "Song")]);
    router.take_apple_requests();
    assert!(like(&mut router, 4, "100").is_empty());
    assert_eq!(
        asked(&mut router),
        [AppleRequest::Favorite {
            request: 4,
            song: cid("100")
        }]
    );
    for state in [AppleState::Recovering, AppleState::SignedOut] {
        router.apple_event(AppleEvent::Status {
            state,
            reason: None,
        });
        assert_eq!(
            told(&like(&mut router, 5, "100")),
            [(5, Told::AppleUnavailable)]
        );
        assert!(asked(&mut router).is_empty());
    }
}

#[test]
fn an_answer_settles_its_request_once_and_an_unknown_one_is_dropped() {
    let (mut router, _) = router();
    found(&mut router, &[apple("100", "Song")]);
    like(&mut router, 4, "100");
    let answer = |request| AppleEvent::Favorite {
        request,
        result: Told::Added,
    };
    assert!(router.apple_event(answer(9)).is_empty());
    assert_eq!(told(&router.apple_event(answer(4))), [(4, Told::Added)]);
    assert!(router.apple_event(answer(4)).is_empty());
}

#[test]
fn too_many_waiting_likes_are_refused_instead_of_forgotten() {
    let (mut router, _) = router();
    found(&mut router, &[apple("100", "Song")]);
    for id in 0..APPLE_FAVORITE_REQUESTS as u32 {
        assert!(like(&mut router, id, "100").is_empty());
    }
    assert_eq!(told(&like(&mut router, 50, "100")), [(50, Told::AppleBusy)]);
    assert_eq!(asked(&mut router).len(), APPLE_FAVORITE_REQUESTS);
}

/// A like never crosses into another account: not the one still in the router, and not a late answer.
#[test]
fn a_sign_out_or_another_account_ends_waiting_likes() {
    for next in [
        AppleAccount::SignedOut,
        AppleAccount::SignedIn(evidence("us", "bb")),
    ] {
        let (mut router, _) = router();
        router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
            "us", "aa",
        ))));
        found(&mut router, &[apple("100", "Song")]);
        like(&mut router, 4, "100");
        let out = router.apple_event(AppleEvent::Account(next));
        assert_eq!(told(&out), [(4, Told::AppleUnavailable)]);
        assert!(asked(&mut router).is_empty());
        assert!(
            router
                .apple_event(AppleEvent::Favorite {
                    request: 4,
                    result: Told::Added
                })
                .is_empty()
        );
    }
}

/// The worker drops its likes when the connection or the sign-in goes. Each gets its answer, and none keeps its place.
#[test]
fn a_lost_connection_or_sign_in_answers_every_waiting_like_and_frees_its_place() {
    for lost in [
        AppleEvent::Status {
            state: AppleState::Recovering,
            reason: None,
        },
        AppleEvent::Account(AppleAccount::Expired),
    ] {
        let (mut router, _) = router();
        router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
            "us", "aa",
        ))));
        found(&mut router, &[apple("100", "Song")]);
        like(&mut router, 1, "100");
        like(&mut router, 2, "100");
        assert_eq!(asked(&mut router).len(), 2, "the worker has these");
        like(&mut router, 3, "100");
        like(&mut router, 4, "100");
        let out = router.apple_event(lost);
        assert_eq!(
            told(&out),
            [
                (1, Told::Unconfirmed),
                (2, Told::Unconfirmed),
                (3, Told::AppleUnavailable),
                (4, Told::AppleUnavailable)
            ]
        );
        assert!(asked(&mut router).is_empty(), "taken back from the worker");
        router.apple_event(AppleEvent::Status {
            state: AppleState::Connected,
            reason: None,
        });
        assert!(like(&mut router, 9, "100").is_empty(), "its place is free");
        assert_eq!(asked(&mut router).len(), 1);
    }
}
