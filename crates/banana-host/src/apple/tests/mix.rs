use super::*;

#[test]
fn a_mix_request_needs_a_known_seed_and_artist_and_connected_apple() {
    let (mut router, _) = router();
    let out = router.relay_with_id(
        3,
        Inbound::AppleMix {
            seed: cid("100"),
            artist: cid("5765"),
        },
    );
    assert!(
        matches!(
            out.as_slice(),
            [Outbound::AppleMixFailed {
                request: 3,
                code: AppleMixFailure::NotListed
            }]
        ),
        "{out:?}"
    );
    assert!(router.take_apple_requests().is_empty());
    found(&mut router, &[apple("100", "Seed")]);
    router.apple_event(AppleEvent::TrackArtists(vec![(cid("100"), credit("5765"))]));
    let out = router.relay_with_id(
        4,
        Inbound::AppleMix {
            seed: cid("100"),
            artist: cid("5765"),
        },
    );
    assert!(out.is_empty(), "{out:?}");
    assert_eq!(
        router.take_apple_requests(),
        [AppleRequest::Mix {
            request: 4,
            artist: cid("5765")
        }]
    );
    router.apple_event(AppleEvent::Status {
        state: AppleState::Recovering,
        reason: None,
    });
    let out = router.relay_with_id(
        5,
        Inbound::AppleMix {
            seed: cid("100"),
            artist: cid("5765"),
        },
    );
    assert!(
        matches!(
            out.as_slice(),
            [Outbound::AppleMixFailed {
                request: 5,
                code: AppleMixFailure::AppleUnavailable
            }]
        ),
        "{out:?}"
    );
    assert!(router.take_apple_requests().is_empty());
}

#[test]
fn mix_ready_keeps_the_seed_first_drops_current_and_tail_and_allowlists_new_tracks() {
    let (mut router, _) = router();
    found(
        &mut router,
        &[
            apple("100", "Seed"),
            apple("200", "Current"),
            apple("300", "New"),
            apple("400", "Tail"),
        ],
    );
    router.apple_event(AppleEvent::TrackArtists(vec![(cid("100"), credit("5765"))]));
    play_now(&mut router, apple("200", "Current"));
    command(
        &mut router,
        Command::AddToEnd {
            track: apple("400", "Tail"),
        },
    );
    router.take_apple_requests();
    let out = router.relay_with_id(
        9,
        Inbound::AppleMix {
            seed: cid("100"),
            artist: cid("5765"),
        },
    );
    assert!(out.is_empty(), "{out:?}");
    router.take_apple_requests();
    let out = router.apple_event(AppleEvent::MixReady {
        request: 9,
        tracks: vec![
            apple("100", "Seed"),
            apple("200", "Current"),
            apple("300", "New"),
            apple("400", "Tail"),
            apple("300", "New"),
        ],
    });
    let [Outbound::AppleMix { request, tracks }] = out.as_slice() else {
        panic!("{out:?}");
    };
    assert_eq!(*request, 9);
    let ids: Vec<&str> = tracks
        .iter()
        .map(|track| match &track.identity {
            TrackIdentity::Catalog(id) => id.as_str(),
            _ => panic!("not catalog"),
        })
        .collect();
    assert_eq!(
        ids,
        ["100", "300"],
        "seed first, queued current/tail dropped, duplicate dropped"
    );
    assert!(
        router
            .allowed_apple_track(&apple("300", "New").identity)
            .is_some()
    );
    // One answer settles the request; a later failure or repeated ready is dropped.
    assert!(
        router
            .apple_event(AppleEvent::MixFailed {
                request: 9,
                failure: AppleMixFailure::AppleBusy
            })
            .is_empty()
    );
    assert!(
        router
            .apple_event(AppleEvent::MixReady {
                request: 9,
                tracks: vec![apple("300", "New")]
            })
            .is_empty()
    );
}

#[test]
fn an_account_change_ends_a_waiting_mix_request_and_a_late_answer_is_dropped() {
    let (mut router, _) = router();
    router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
        "us", "aa",
    ))));
    found(&mut router, &[apple("100", "Seed")]);
    router.apple_event(AppleEvent::TrackArtists(vec![(cid("100"), credit("5765"))]));
    assert!(
        router
            .relay_with_id(
                11,
                Inbound::AppleMix {
                    seed: cid("100"),
                    artist: cid("5765")
                }
            )
            .is_empty()
    );
    router.take_apple_requests();
    let out = router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
        "us", "bb",
    ))));
    assert!(
        out.iter().any(|message| matches!(
            message,
            Outbound::AppleMixFailed {
                request: 11,
                code: AppleMixFailure::AppleUnavailable
            }
        )),
        "{out:?}"
    );
    let late = router.apple_event(AppleEvent::MixReady {
        request: 11,
        tracks: vec![apple("300", "Late")],
    });
    assert!(late.is_empty(), "{late:?}");
    assert!(
        router
            .allowed_apple_track(&apple("300", "Late").identity)
            .is_none()
    );
}

#[test]
fn a_page_of_another_artist_than_the_one_asked_for_is_not_an_answer() {
    let (mut router, _) = router();
    ask_artist(&mut router, 5, "5765");
    let out = router.apple_event(AppleEvent::ArtistPage {
        play_excluded: Vec::new(),
        motion: false,
        banner: false,
        singles: None,
        appears_on: None,
        latest: None,
        similar: Vec::new(),
        years: Vec::new(),
        request: 5,
        artist: cid("9999"),
        name: PlainText::sanitize("Someone else"),
        songs: vec![apple("100", "t")],
        albums: vec![album("500")],
    });
    assert!(
        matches!(
            out.as_slice(),
            [Outbound::AppleArtistFailed {
                request: 5,
                code: AppleArtistFailure::NotFound
            }]
        ),
        "{out:?}"
    );
    assert!(!router.apple.artists.contains_key(&cid("9999")));
    assert!(
        router
            .allowed_apple_track(&apple("100", "t").identity)
            .is_none()
    );
    assert!(picture(&mut router, 5, ArtistArtKind::Artist, "9999", COVER).is_empty());
    assert!(picture(&mut router, 5, ArtistArtKind::Album, "500", COVER).is_empty());
}
