use super::*;

fn station(id: &str) -> Inbound {
    Inbound::AppleStation {
        station: apple_ref(ResourceNamespace::Catalog, ResourceKind::Station, id),
    }
}

fn failed(out: &[Outbound], id: u32, why: AppleMixFailure) -> bool {
    matches!(out, [Outbound::AppleStationFailed { request, code }] if *request == id && *code == why)
}

#[test]
fn a_station_is_asked_only_while_apple_is_connected() {
    let (mut router, _) = router();
    assert!(router.relay_with_id(4, station("d7")).is_empty());
    assert_eq!(
        router.take_apple_requests(),
        [AppleRequest::Station {
            request: 4,
            station: apple_ref(ResourceNamespace::Catalog, ResourceKind::Station, "d7"),
        }]
    );
    router.apple_event(AppleEvent::Status {
        state: AppleState::Recovering,
        reason: None,
    });
    let out = router.relay_with_id(5, station("d7"));
    assert!(
        failed(&out, 5, AppleMixFailure::AppleUnavailable),
        "{out:?}"
    );
    assert!(router.take_apple_requests().is_empty());
}

#[test]
fn the_songs_of_a_station_keep_their_order_and_can_be_queued_after_their_answer() {
    let (mut router, _) = router();
    let refused_before = play_now(&mut router, apple("300", "New"));
    assert!(refused(&refused_before, IpcError::NotAllowed));
    router.relay_with_id(9, station("d7"));
    let songs = || AppleEvent::StationReady {
        request: 9,
        tracks: vec![
            apple("300", "New"),
            local(1),
            apple("301", "Newer"),
            apple("300", "New"),
        ],
    };
    let out = router.apple_event(songs());
    let [Outbound::AppleStation { request: 9, tracks }] = out.as_slice() else {
        panic!("{out:?}");
    };
    let titles: Vec<&str> = tracks.iter().map(|track| track.title.as_str()).collect();
    assert_eq!(titles, ["New", "Newer"], "only Apple songs, each once");
    assert!(!refused(
        &play_now(&mut router, apple("301", "Newer")),
        IpcError::NotAllowed
    ));
    // One answer settles the question.
    assert!(router.apple_event(songs()).is_empty());
    let late = AppleEvent::StationFailed {
        request: 9,
        failure: AppleMixFailure::AppleBusy,
    };
    assert!(router.apple_event(late).is_empty());
}

#[test]
fn a_station_without_songs_and_a_failed_one_say_so() {
    let (mut router, _) = router();
    router.relay_with_id(9, station("d7"));
    let out = router.apple_event(AppleEvent::StationReady {
        request: 9,
        tracks: Vec::new(),
    });
    assert!(failed(&out, 9, AppleMixFailure::Empty), "{out:?}");
    router.relay_with_id(10, station("d7"));
    let out = router.apple_event(AppleEvent::StationFailed {
        request: 10,
        failure: AppleMixFailure::NotFound,
    });
    assert!(failed(&out, 10, AppleMixFailure::NotFound), "{out:?}");
}

#[test]
fn an_account_change_ends_a_waiting_station_and_drops_its_late_songs() {
    let (mut router, _) = router();
    let sign_in =
        |fingerprint| AppleEvent::Account(AppleAccount::SignedIn(evidence("us", fingerprint)));
    router.apple_event(sign_in("aa"));
    router.relay_with_id(11, station("d7"));
    let out = router.apple_event(sign_in("bb"));
    assert!(
        out.iter().any(|message| matches!(
            message,
            Outbound::AppleStationFailed {
                request: 11,
                code: AppleMixFailure::AppleUnavailable
            }
        )),
        "{out:?}"
    );
    let late = AppleEvent::StationReady {
        request: 11,
        tracks: vec![apple("300", "Late")],
    };
    assert!(router.apple_event(late).is_empty());
    let identity = apple("300", "Late").identity;
    assert!(router.allowed_apple_track(&identity).is_none());
}

#[test]
fn the_artist_a_shelf_title_names_opens_and_a_card_of_another_kind_is_left_out() {
    let (mut router, _) = router();
    browse_state(&mut router, 1, AppleBrowseEnabled::CONNECTED);
    let artist = |namespace, kind, id: Option<&str>| {
        Some(Box::new(AppleBrowseCard {
            reference: apple_ref(namespace, kind, "d9"),
            title: "Made Up".into(),
            subtitle: Some("dropped".into()),
            track_count: Some(3),
            catalog_id: id.map(str::to_owned),
            art_key: None,
            year: None,
            can_add: true,
            can_delete: true,
            mix_line: None,
        }))
    };
    let shelf = |n: u32, artist| {
        AppleBrowseItem::Shelf(AppleBrowseShelf {
            reference: apple_ref(
                ResourceNamespace::Catalog,
                ResourceKind::Shelf,
                &format!("d{n}"),
            ),
            title: "More from Made Up".into(),
            artist,
            items: Vec::new(),
        })
    };
    let (catalog, library) = (ResourceNamespace::Catalog, ResourceNamespace::Library);
    let request = browse_request(AppleBrowseView::Recommendations);
    router.relay_with_id(72, Inbound::AppleBrowse(request.clone()));
    let out = router.apple_event(AppleEvent::BrowsePage {
        playlist_genre_key: None,
        id: 72,
        generation: 1,
        scope: 20,
        collection: browse_collection(1),
        request,
        items: vec![
            shelf(1, artist(catalog, ResourceKind::Artist, Some("5765"))),
            shelf(2, artist(catalog, ResourceKind::Album, Some("5766"))),
            shelf(3, artist(library, ResourceKind::Artist, Some("5767"))),
            shelf(4, artist(catalog, ResourceKind::Artist, None)),
        ],
        next_cursor: None,
        total: None,
    });
    let page = json_out(&out);
    let items = &page[0]["payload"]["items"];
    assert_eq!(items[0]["artist"]["catalogId"], "5765");
    assert_eq!(items[0]["artist"]["title"], "Made Up");
    assert!(
        items[0]["artist"]
            .get("subtitle")
            .is_none_or(|v| v.is_null())
    );
    for other in 1..4 {
        assert!(items[other].get("artist").is_none(), "{other}: {items}");
    }
    assert!(router.apple.artists.contains_key(&cid("5765")));
    assert!(!router.apple.artists.contains_key(&cid("5766")));
    assert!(!router.apple.artists.contains_key(&cid("5767")));
}
