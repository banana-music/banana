use super::*;

#[test]
fn search_runs_only_when_connected_and_fills_the_allowlist() {
    let (mut router, _) = router();
    assert!(
        router
            .relay_with_id(
                4,
                Inbound::AppleSearch {
                    query: "song".into()
                }
            )
            .is_empty()
    );
    assert_eq!(
        router.take_apple_requests(),
        [AppleRequest::Search {
            query_id: 4,
            query: "song".into()
        }]
    );
    let mut tracks: Vec<TrackMeta> = (0..30).map(|n| apple(&n.to_string(), "t")).collect();
    tracks.insert(0, local(1));
    let results = search_results(&mut router, 4, tracks);
    let [
        Outbound::AppleSearchResults {
            query_id: 4,
            tracks,
        },
    ] = results.as_slice()
    else {
        panic!("{results:?}");
    };
    assert_eq!(tracks.len(), MAX_APPLE_RESULTS);
    assert!(
        tracks
            .iter()
            .all(|t| matches!(t.identity, TrackIdentity::Catalog(_)))
    );
    assert!(
        router
            .allowed_apple_track(&apple("0", "t").identity)
            .is_some()
    );
    // S5 contract: a failed search answers with `appleSearchFailed` and the id of the search it answers.
    ask_search(&mut router, 5);
    let out = router.apple_event(AppleEvent::SearchFailed {
        query_id: 5,
        busy: true,
    });
    assert!(
        matches!(
            out.as_slice(),
            [Outbound::AppleSearchFailed {
                query_id: 5,
                code: AppleSearchFailure::AppleBusy
            }]
        ),
        "{out:?}"
    );
    ask_search(&mut router, 6);
    let out = router.apple_event(AppleEvent::SearchFailed {
        query_id: 6,
        busy: false,
    });
    assert!(
        matches!(
            out.as_slice(),
            [Outbound::AppleSearchFailed {
                query_id: 6,
                code: AppleSearchFailure::AppleUnavailable
            }]
        ),
        "{out:?}"
    );
    router.apple_event(AppleEvent::Status {
        state: AppleState::Recovering,
        reason: None,
    });
    let out = router.relay_with_id(
        7,
        Inbound::AppleSearch {
            query: "song".into(),
        },
    );
    assert!(
        matches!(
            out.as_slice(),
            [Outbound::AppleSearchFailed {
                query_id: 7,
                code: AppleSearchFailure::AppleUnavailable
            }]
        ),
        "{out:?}"
    );
    // A query over the bound stays a plain error.
    assert!(refused(
        &router.relay_with_id(
            8,
            Inbound::AppleSearch {
                query: "x".repeat(MAX_QUERY_BYTES + 1)
            }
        ),
        IpcError::Bounds
    ));
    assert!(router.take_apple_requests().is_empty());
}

#[test]
fn a_cover_goes_to_the_page_only_for_a_listed_search_and_track() {
    let (mut router, _) = router();
    // Nothing is listed yet: a cover for a search nobody answered is dropped.
    assert!(cover(&mut router, 4, "10", COVER).is_empty());
    search_results(&mut router, 4, vec![apple("10", "t"), apple("11", "u")]);
    let out = cover(&mut router, 4, "10", COVER);
    assert!(
        matches!(
            out.as_slice(),
            [Outbound::AppleArtPage { page: banana_ipc::ArtPage::Search { query: 4 }, items, .. }]
                if items.len() == 1 && items[0].art.art_url.as_deref() == Some(COVER)
        ),
        "{out:?}"
    );
    // It may be told again. A track the search did not return and another search: both dropped.
    assert_eq!(cover(&mut router, 4, "10", COVER).len(), 1);
    assert!(
        cover(&mut router, 4, "99", COVER).is_empty(),
        "not a result"
    );
    assert!(
        cover(&mut router, 5, "11", COVER).is_empty(),
        "not that search"
    );
    // The other track of the search still gets its cover.
    assert_eq!(cover(&mut router, 4, "11", COVER).len(), 1);
}

#[test]
fn a_cover_must_be_a_local_art_path() {
    let (mut router, _) = router();
    search_results(&mut router, 4, vec![apple("10", "t")]);
    for bad in [
        "https://is1-ssl.mzstatic.com/image/a.jpg",
        "//is1-ssl.mzstatic.com/image/a.jpg",
        "http://localhost/art/0123456789abcdef0123456789abcdef.jpg",
        "banana://localhost/art/0123456789abcdef0123456789abcdef.jpg",
        "/art/0123456789ABCDEF0123456789abcdef.jpg",
        "/art/0123456789abcdef0123456789abcdef.gif",
        "/art/0123456789abcdef.jpg",
        "/art/../0123456789abcdef0123456789abcdef.jpg",
        "/art/0123456789abcdef0123456789abcdef.jpg?x=1",
        "/art/0123456789abcdef0123456789abcdef.jpg ",
        "javascript:alert(1)",
        "data:image/png;base64,AAAA",
        "",
    ] {
        assert!(cover(&mut router, 4, "10", bad).is_empty(), "{bad}");
    }
    // The track is still waiting for a good one.
    assert_eq!(
        cover(
            &mut router,
            4,
            "10",
            "/art/0123456789abcdef0123456789abcdef.png"
        )
        .len(),
        1
    );
}

#[test]
fn covers_are_kept_for_the_latest_searches_only_and_a_new_answer_replaces_its_search() {
    let (mut router, _) = router();
    for query_id in 1..=SEARCH_ART_QUERIES as u32 {
        search_results(&mut router, query_id, vec![apple("10", "t")]);
    }
    // One more search pushes out the oldest one.
    let newest = SEARCH_ART_QUERIES as u32 + 1;
    search_results(&mut router, newest, vec![apple("10", "t")]);
    assert!(
        cover(&mut router, 1, "10", COVER).is_empty(),
        "the oldest search"
    );
    assert_eq!(cover(&mut router, 2, "10", COVER).len(), 1);
    assert_eq!(cover(&mut router, newest, "10", COVER).len(), 1);
    assert!(router.apple.search_art.len() <= SEARCH_ART_QUERIES);
    // An answer for a search id that is listed replaces it, so its covers are asked for again.
    search_results(&mut router, 3, vec![apple("20", "t")]);
    assert!(
        cover(&mut router, 3, "10", COVER).is_empty(),
        "the old answer is gone"
    );
    assert_eq!(cover(&mut router, 3, "20", COVER).len(), 1);
}

#[test]
fn a_search_answer_keeps_at_most_the_allowed_results_for_covers() {
    let (mut router, _) = router();
    let mut tracks: Vec<TrackMeta> = (0..40).map(|n| apple(&n.to_string(), "t")).collect();
    tracks.insert(0, local(1));
    search_results(&mut router, 4, tracks);
    let waiting = router
        .apple
        .search_art
        .iter()
        .find(|(known, _)| *known == 4)
        .map(|(_, ids)| ids.len());
    assert_eq!(waiting, Some(MAX_APPLE_RESULTS));
    // Result number 26 was cut from the answer, so it gets no cover either.
    assert!(cover(&mut router, 4, "30", COVER).is_empty());
    assert_eq!(cover(&mut router, 4, "24", COVER).len(), 1);
}

#[test]
fn covers_stop_when_the_route_is_off_and_after_a_sign_out_or_another_account() {
    let (mut router, _) = router();
    search_results(&mut router, 4, vec![apple("10", "t"), apple("11", "u")]);
    router.relay(Inbound::AppleSignOut);
    assert!(
        cover(&mut router, 4, "10", COVER).is_empty(),
        "a sign out forgets the searches"
    );
    let mut off = Router::new(HostMode::Demo);
    assert!(!off.apple_enabled());
    assert!(cover(&mut off, 4, "10", COVER).is_empty());
}
