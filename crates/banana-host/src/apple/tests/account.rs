use super::*;

#[test]
fn a_search_in_flight_at_sign_out_cannot_name_songs_or_artists_to_the_next_account() {
    let (mut router, _) = router();
    ask_search(&mut router, 5);
    ask_search(&mut router, 6);
    // The page signs out: each waiting search ends with a calm failure that names it.
    let out = router.relay(Inbound::AppleSignOut);
    let failed: Vec<u32> = out
        .iter()
        .filter_map(|m| match m {
            Outbound::AppleSearchFailed {
                query_id,
                code: AppleSearchFailure::AppleUnavailable,
            } => Some(*query_id),
            _ => None,
        })
        .collect();
    assert_eq!(failed, [5, 6]);
    // The delayed results, their covers and their artist links arrive after the reconnect: nothing is accepted.
    router.apple_event(AppleEvent::Status {
        state: AppleState::Connected,
        reason: None,
    });
    let out = router.apple_event(AppleEvent::SearchResults {
        query_id: 5,
        tracks: vec![apple("100", "Old song")],
    });
    assert!(out.is_empty(), "{out:?}");
    assert!(
        router
            .allowed_apple_track(&apple("100", "Old song").identity)
            .is_none()
    );
    assert!(
        cover(&mut router, 5, "100", COVER).is_empty(),
        "no cover for a dropped search"
    );
    let out = router.apple_event(AppleEvent::TrackArtists(vec![(cid("100"), credit("5765"))]));
    assert!(out.is_empty(), "{out:?}");
    assert!(not_listed(&open_artist(&mut router, 7, "5765"), 7));
    assert!(
        router
            .apple_event(AppleEvent::SearchFailed {
                query_id: 6,
                busy: false
            })
            .is_empty()
    );
    // A search made after the reconnect works as usual, and only then is its artist openable.
    let out = search_results(&mut router, 8, vec![apple("100", "Song")]);
    assert!(matches!(
        out.as_slice(),
        [Outbound::AppleSearchResults { query_id: 8, .. }]
    ));
    let out = router.apple_event(AppleEvent::TrackArtists(vec![(cid("100"), credit("5765"))]));
    assert!(matches!(
        out.as_slice(),
        [Outbound::AppleTrackArtists { .. }]
    ));
    assert!(open_artist(&mut router, 9, "5765").is_empty());
}

#[test]
fn songs_and_artists_from_a_playback_lookup_go_with_the_account_and_a_fresh_lookup_works() {
    let (mut router, _) = router();
    // A lookup on the live account: its tracks may be queued from the page, and their artists may be opened.
    router.apple_event(AppleEvent::Tracks(vec![apple("100", "Song")]));
    let out = router.apple_event(AppleEvent::TrackArtists(vec![(cid("100"), credit("5765"))]));
    assert!(matches!(
        out.as_slice(),
        [Outbound::AppleTrackArtists { .. }]
    ));
    assert!(open_artist(&mut router, 3, "5765").is_empty());
    router.take_apple_requests();
    // Signed out: the songs and the artist are forgotten, and the worker sends nothing more for the old account. A link
    // event for a song the router no longer knows is dropped, so the old artist stays closed after the reconnect.
    router.relay(Inbound::AppleSignOut);
    router.apple_event(AppleEvent::Status {
        state: AppleState::Connected,
        reason: None,
    });
    assert!(
        router
            .allowed_apple_track(&apple("100", "Song").identity)
            .is_none()
    );
    let out = router.apple_event(AppleEvent::TrackArtists(vec![(cid("100"), credit("5765"))]));
    assert!(out.is_empty(), "{out:?}");
    assert!(not_listed(&open_artist(&mut router, 4, "5765"), 4));
    // A fresh lookup of the same account works as usual.
    router.apple_event(AppleEvent::Tracks(vec![apple("100", "Song")]));
    let out = router.apple_event(AppleEvent::TrackArtists(vec![(cid("100"), credit("5765"))]));
    assert!(matches!(
        out.as_slice(),
        [Outbound::AppleTrackArtists { .. }]
    ));
    assert!(open_artist(&mut router, 5, "5765").is_empty());
}

#[test]
fn a_search_nobody_asked_for_or_answered_before_changes_nothing() {
    let (mut router, _) = router();
    let out = router.apple_event(AppleEvent::SearchResults {
        query_id: 5,
        tracks: vec![apple("100", "t")],
    });
    assert!(out.is_empty(), "{out:?}");
    assert!(
        router
            .allowed_apple_track(&apple("100", "t").identity)
            .is_none()
    );
    assert!(
        router
            .apple_event(AppleEvent::SearchFailed {
                query_id: 5,
                busy: true
            })
            .is_empty()
    );
    // A search settles once: its answer is taken, and a second one for it is dropped.
    assert_eq!(
        search_results(&mut router, 6, vec![apple("100", "t")]).len(),
        1
    );
    let out = router.apple_event(AppleEvent::SearchResults {
        query_id: 6,
        tracks: vec![apple("101", "u")],
    });
    assert!(out.is_empty(), "{out:?}");
    assert!(
        router
            .allowed_apple_track(&apple("101", "u").identity)
            .is_none()
    );
}

#[test]
fn another_account_ends_the_waiting_searches_too_and_their_number_is_capped() {
    let (mut router, _) = router();
    router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
        "us", "aa",
    ))));
    ask_search(&mut router, 5);
    let same = router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
        "us", "aa",
    ))));
    assert!(
        !same
            .iter()
            .any(|m| matches!(m, Outbound::AppleSearchFailed { .. })),
        "the same account keeps its search"
    );
    let other = router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
        "us", "bb",
    ))));
    assert!(
        other.iter().any(|m| matches!(
            m,
            Outbound::AppleSearchFailed {
                query_id: 5,
                code: AppleSearchFailure::AppleUnavailable
            }
        )),
        "{other:?}"
    );
    let out = router.apple_event(AppleEvent::SearchResults {
        query_id: 5,
        tracks: vec![apple("100", "t")],
    });
    assert!(out.is_empty(), "{out:?}");
    // The oldest of too many waiting searches is forgotten, and its answer is dropped.
    for n in 0..=APPLE_SEARCH_REQUESTS as u32 {
        ask_search(&mut router, 100 + n);
    }
    assert_eq!(router.apple.search_requests.len(), APPLE_SEARCH_REQUESTS);
    let results = |router: &mut Router, query_id: u32| {
        router.apple_event(AppleEvent::SearchResults {
            query_id,
            tracks: Vec::new(),
        })
    };
    assert!(results(&mut router, 100).is_empty());
    assert_eq!(results(&mut router, 101).len(), 1);
}

#[test]
fn waiting_artist_requests_are_capped_and_the_oldest_answer_is_dropped() {
    let (mut router, _) = router();
    for n in 0..=APPLE_ARTIST_REQUESTS as u32 {
        ask_artist(&mut router, 100 + n, "5765");
    }
    assert_eq!(router.apple.artist_requests.len(), APPLE_ARTIST_REQUESTS);
    let page = |router: &mut Router, request: u32| {
        router.apple_event(AppleEvent::ArtistPage {
            play_excluded: Vec::new(),
            motion: false,
            banner: false,
            singles: None,
            appears_on: None,
            latest: None,
            similar: Vec::new(),
            years: Vec::new(),
            request,
            artist: cid("5765"),
            name: PlainText::sanitize("Band"),
            songs: Vec::new(),
            albums: Vec::new(),
        })
    };
    assert!(
        page(&mut router, 100).is_empty(),
        "the oldest was forgotten"
    );
    assert_eq!(page(&mut router, 101).len(), 1);
    assert_eq!(
        router.apple.artist_requests.len(),
        APPLE_ARTIST_REQUESTS - 1
    );
}

/// The status in a reply, when there is exactly one.
fn status_in(out: &[Outbound]) -> Option<(AppleState, Option<AppleReason>, Option<u32>)> {
    let mut statuses = out.iter().filter_map(|message| match message {
        Outbound::AppleStatus {
            state,
            reason,
            click,
            ..
        } => Some((*state, *reason, *click)),
        _ => None,
    });
    let status = statuses.next();
    assert!(statuses.next().is_none(), "one status: {out:?}");
    status
}

/// The page waits for a status after Retry and Sign out before it turns those buttons on again, so each gets the
/// card's status at once, also when nothing changed. The worker's status that follows replaces it.
#[test]
fn retry_and_sign_out_always_get_a_fresh_apple_status() {
    for (state, reason) in [
        (AppleState::Connected, None),
        (AppleState::Connected, Some(AppleReason::TokenExpiring)),
        (AppleState::SignedOut, None),
        (AppleState::Unavailable, Some(AppleReason::HelperFailing)),
    ] {
        for sign_out in [false, true] {
            let message = if sign_out {
                Inbound::AppleSignOut
            } else {
                Inbound::AppleRetry
            };
            let (mut router, _) = router();
            let status = router.apple_event(AppleEvent::Status { state, reason });
            let (_, _, click) = status_in(&status).expect("a status");
            router.take_apple_requests();
            let out = router.relay(message);
            assert_eq!(
                status_in(&out),
                Some((state, reason, click)),
                "sign out {sign_out} in {state:?}"
            );
            let expected = if sign_out {
                AppleRequest::SignOut
            } else {
                AppleRequest::Retry
            };
            assert_eq!(router.take_apple_requests().first(), Some(&expected));
            // The Sign in value it carries still works.
            if let Some(click) = click {
                assert!(router.relay(Inbound::AppleSignIn { click }).is_empty());
            }
        }
    }
}

#[test]
fn settings_requests_also_get_the_apple_status() {
    let (mut router, _) = router();
    let reply = router.relay(Inbound::RequestSettings);
    assert!(matches!(
        reply.as_slice(),
        [
            Outbound::Settings(_),
            Outbound::AppleStatus {
                state: AppleState::Connected,
                ..
            }
        ]
    ));
    let mut plain = Router::with_local(Box::new(Recorder::default()), library());
    assert!(matches!(
        plain.relay(Inbound::RequestSettings).as_slice(),
        [Outbound::Settings(_)]
    ));
}

/// What the helper reported before the page had loaded never reached the page. A refused helper reports only once.
#[test]
fn a_page_that_has_just_loaded_gets_the_apple_status() {
    let (mut router, _) = router();
    router.apple_event(AppleEvent::Status {
        state: AppleState::Unavailable,
        reason: Some(AppleReason::ConfigureFailed),
    });
    assert_eq!(
        status_in(&router.relay(Inbound::Activate)),
        Some((
            AppleState::Unavailable,
            Some(AppleReason::ConfigureFailed),
            None
        ))
    );
    let mut plain = Router::with_local(Box::new(Recorder::default()), library());
    assert_eq!(status_in(&plain.relay(Inbound::Activate)), None);
}

#[test]
fn the_first_sign_in_keeps_the_queue_and_a_different_account_wipes_it() {
    let (mut router, _) = router();
    found(&mut router, &[apple("1", "One")]);
    play_now(&mut router, apple("1", "One"));
    router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
        "us", "aa",
    ))));
    assert!(router.take_wiped().is_empty());
    assert!(open(&router).0.is_some());
    // The same account again: nothing changes.
    router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
        "us", "aa",
    ))));
    assert!(router.take_wiped().is_empty());
    assert!(open(&router).0.is_some());
    // Another account: wiped, and the remembered Apple tracks are gone.
    router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
        "us", "bb",
    ))));
    assert_eq!(router.take_wiped(), [WipeReason::AccountChanged]);
    assert!(open(&router).0.is_none());
    assert!(refused(
        &play_now(&mut router, apple("1", "One")),
        IpcError::NotAllowed
    ));
    // Evidence that cannot be read fails closed.
    router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(None)));
    assert_eq!(router.take_wiped(), [WipeReason::AccountUnmatched]);
    // Local music keeps working after a wipe.
    command(
        &mut router,
        Command::PlayNow {
            track: local(2),
            origin: Origin::Pick,
        },
    );
    assert_eq!(title(&open(&router).0.unwrap()), "Local 2");
}

#[test]
fn signing_out_removes_the_apple_songs_and_an_expiry_sets_them_aside() {
    let (mut router, _) = router();
    found(&mut router, &[apple("1", "One")]);
    play_now(&mut router, apple("1", "One"));
    // Signed out before any sign-in is the helper's starting state: nothing to wipe.
    router.apple_event(AppleEvent::Account(AppleAccount::SignedOut));
    assert!(router.take_wiped().is_empty());
    router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
        "us", "aa",
    ))));
    router.apple_event(AppleEvent::Account(AppleAccount::Expired));
    assert!(open(&router).0.is_none(), "set aside");
    assert!(refused(
        &play_now(&mut router, apple("1", "One")),
        IpcError::NotAllowed
    ));
    router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
        "us", "aa",
    ))));
    assert!(
        open(&router).0.is_some(),
        "the same account resumes the queue"
    );
    router.apple_event(AppleEvent::Account(AppleAccount::SignedOut));
    assert_eq!(router.take_wiped(), [WipeReason::SignOut]);
    assert!(open(&router).0.is_none());
    // From Banana: the helper is told, then the same wipe.
    router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
        "us", "aa",
    ))));
    found(&mut router, &[apple("1", "One")]);
    play_now(&mut router, apple("1", "One"));
    router.take_apple_requests();
    router.relay(Inbound::AppleSignOut);
    let requests = router.take_apple_requests();
    assert_eq!(requests.first(), Some(&AppleRequest::SignOut));
    assert_eq!(router.take_wiped(), [WipeReason::SignOut]);
    assert!(open(&router).0.is_none());
    assert!(refused(
        &play_now(&mut router, apple("1", "One")),
        IpcError::NotAllowed
    ));
}

fn refreshed(router: &mut Router, storefront: &str, fingerprint: Option<&str>) {
    let mut newer = evidence(storefront, "x").unwrap();
    newer.library_fingerprint = fingerprint.map(str::to_owned);
    let before = router.snapshot();
    assert!(
        router
            .apple_event(AppleEvent::AccountRefreshed(newer))
            .is_empty(),
        "nothing for the page"
    );
    assert_eq!(router.snapshot(), before);
    assert!(router.take_wiped().is_empty());
}

fn sign_in(router: &mut Router, storefront: &str, fingerprint: &str) -> Vec<WipeReason> {
    router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
        storefront,
        fingerprint,
    ))));
    router.take_wiped()
}

#[test]
fn a_refreshed_library_keeps_the_queue_at_the_next_sign_in_and_another_account_still_clears_it() {
    let (mut router, _) = router();
    found(&mut router, &[apple("1", "One")]);
    play_now(&mut router, apple("1", "One"));
    assert!(sign_in(&mut router, "us", "aa").is_empty());
    // A song was added while signed in, and then the helper restarts.
    refreshed(&mut router, "us", Some("bb"));
    assert!(sign_in(&mut router, "us", "bb").is_empty());
    assert!(open(&router).0.is_some());
    // The old library is another account's now, like any other.
    refreshed(&mut router, "us", Some("cc"));
    assert_eq!(
        sign_in(&mut router, "us", "bb"),
        [WipeReason::AccountChanged]
    );
}

#[test]
fn a_refresh_that_does_not_fit_the_sign_in_changes_nothing() {
    let (mut router, _) = router();
    found(&mut router, &[apple("1", "One")]);
    play_now(&mut router, apple("1", "One"));
    // Before the first sign-in there is nothing to refresh.
    refreshed(&mut router, "us", Some("bb"));
    assert!(sign_in(&mut router, "us", "aa").is_empty());
    refreshed(&mut router, "gb", Some("bb"));
    refreshed(&mut router, "us", None);
    assert!(
        sign_in(&mut router, "us", "aa").is_empty(),
        "still the first"
    );
    // The songs of an expired sign-in stay aside.
    router.apple_event(AppleEvent::Account(AppleAccount::Expired));
    refreshed(&mut router, "us", Some("aa"));
    assert!(open(&router).0.is_none(), "still set aside");
    // After a sign-out nothing is remembered, so the next account has nothing to be compared with.
    router.apple_event(AppleEvent::Account(AppleAccount::SignedOut));
    router.take_wiped();
    refreshed(&mut router, "us", Some("bb"));
    assert!(router.apple.evidence.is_none());
}

#[test]
fn the_page_s_sign_out_is_marked_to_be_saved_until_it_is_done() {
    let (mut router, _) = router();
    router.take_prefs_to_save();
    router.relay(Inbound::AppleSignOut);
    let saved = router.take_prefs_to_save().expect("the mark is saved");
    assert!(saved.apple_sign_out_owed);
    router.set_apple_sign_out_owed(false);
    let saved = router.take_prefs_to_save().expect("and cleared");
    assert!(!saved.apple_sign_out_owed);
    router.set_apple_sign_out_owed(false);
    assert!(router.take_prefs_to_save().is_none());
}

#[test]
fn the_sign_in_mark_follows_the_player_but_not_a_stray_signed_out_report() {
    let (mut router, _) = router();
    let mark = |router: &Router| router.preferences().apple_signed_in;
    // Nothing known yet: the first word counts.
    router.set_apple_signed_in(false);
    assert_eq!(mark(&router), Some(false));
    router.set_apple_signed_in(true);
    assert_eq!(mark(&router), Some(true));
    assert!(router.take_prefs_to_save().is_some());
    router.set_apple_signed_in(false);
    assert_eq!(mark(&router), Some(true), "it may still be there");
    assert!(router.take_prefs_to_save().is_none());
    // A sign out that is done, and one that Apple refused.
    for still_signed_in in [false, true] {
        router.set_apple_signed_in(true);
        router.relay(Inbound::AppleSignOut);
        assert_eq!(mark(&router), None);
        router.set_apple_sign_out_owed(false);
        router.set_apple_signed_in(still_signed_in);
        assert_eq!(mark(&router), Some(still_signed_in));
    }
}

/// The PC song that plays keeps its engine and its place, and what is saved for the next start holds no Apple song.
#[test]
fn a_pc_song_plays_on_when_apple_signs_out_or_expires() {
    for account in [
        AppleAccount::SignedOut,
        AppleAccount::Expired,
        AppleAccount::SignedIn(evidence("us", "bb")),
        AppleAccount::SignedIn(None),
    ] {
        let (mut router, engine) = router();
        assert!(sign_in(&mut router, "us", "aa").is_empty());
        found(&mut router, &[apple("1", "One")]);
        play_now(&mut router, local(1));
        for track in [apple("1", "One"), local(2)] {
            command(&mut router, Command::AddToEnd { track });
        }
        let playing = open(&router).0.unwrap().entry.id;
        engine.take();
        apple_players(&mut router);
        router.apple_event(AppleEvent::Account(account));
        assert_eq!(open(&router).0.unwrap().entry.id, playing);
        let commands = engine.take();
        assert!(
            matches!(commands.as_slice(), [PlayerCommand::LoadWindow(window)]
                if window.playing
                    && window.current.as_ref().is_some_and(|slot| slot.entry == playing)
                    && window.next[0].as_ref().is_some_and(|slot| slot.track.title.as_str() == "Local 2")),
            "{commands:?}"
        );
        assert!(apple_window(&mut router).next.iter().all(Option::is_none));
    }
}

/// An Apple song that plays stops at once, and the PC song after it waits for Play.
#[test]
fn an_apple_song_that_plays_stops_and_the_pc_song_after_it_waits() {
    for account in [
        AppleAccount::SignedOut,
        AppleAccount::Expired,
        AppleAccount::SignedIn(evidence("us", "bb")),
        AppleAccount::SignedIn(None),
    ] {
        let (mut router, engine) = router();
        assert!(sign_in(&mut router, "us", "aa").is_empty());
        found(&mut router, &[apple("1", "One")]);
        play_now(&mut router, apple("1", "One"));
        command(&mut router, Command::AddToEnd { track: local(2) });
        apple_players(&mut router);
        router.apple_event(AppleEvent::Account(account));
        assert_eq!(title(&open(&router).0.unwrap()), "Local 2");
        assert!(apple_window(&mut router).current.is_none(), "Apple stops");
        let window = engine.last_window().expect("loaded");
        assert!(window.current.is_some() && !window.playing);
        command(&mut router, Command::TogglePlay);
        assert_eq!(engine.take().last(), Some(&PlayerCommand::Play));
    }
}

/// The songs set aside come back for the evidence they were taken with, never for a newer one that arrives meanwhile.
#[test]
fn songs_set_aside_do_not_follow_a_refreshed_library() {
    let (mut router, _) = router();
    assert!(sign_in(&mut router, "us", "aa").is_empty());
    found(&mut router, &[apple("1", "One")]);
    play_now(&mut router, apple("1", "One"));
    router.apple_event(AppleEvent::Account(AppleAccount::Expired));
    refreshed(&mut router, "us", Some("bb"));
    assert_eq!(
        sign_in(&mut router, "us", "bb"),
        [WipeReason::AccountChanged]
    );
    assert!(open(&router).0.is_none());
    // The page's Sign out while they are aside drops them as well.
    found(&mut router, &[apple("1", "One")]);
    play_now(&mut router, apple("1", "One"));
    router.apple_event(AppleEvent::Account(AppleAccount::Expired));
    router.relay(Inbound::AppleSignOut);
    assert_eq!(router.take_wiped(), [WipeReason::SignOut]);
    assert!(sign_in(&mut router, "us", "bb").is_empty());
    assert!(open(&router).0.is_none());
}

#[test]
fn a_page_that_missed_the_connection_gets_it_with_the_settings() {
    let (mut router, _) = router();
    let ops = |router: &mut Router| -> Vec<String> {
        json_out(&router.relay(Inbound::RequestSettings))
            .as_array()
            .unwrap()
            .iter()
            .map(|message| message["op"].as_str().unwrap().to_owned())
            .filter(|op| op.starts_with("apple"))
            .collect()
    };
    router.apple_event(AppleEvent::Status {
        state: AppleState::Connected,
        reason: None,
    });
    assert_eq!(ops(&mut router), ["appleStatus"], "nothing to read yet");
    let state = browse_state(&mut router, 3, AppleBrowseEnabled::CONNECTED);
    assert_eq!(ops(&mut router), ["appleStatus", "appleBrowseState"]);
    // The same message as the first one: the page keeps what it read under this generation.
    let again = json_out(&router.relay(Inbound::RequestSettings));
    assert!(again.as_array().unwrap().contains(&json_out(&state)[0]));
    router.relay(Inbound::AppleSignOut);
    assert_eq!(ops(&mut router), ["appleStatus"], "not after a sign out");
}
