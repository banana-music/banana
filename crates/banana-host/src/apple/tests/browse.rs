use super::*;

#[test]
fn a_playable_browse_row_takes_its_artist_link_and_an_unplayable_one_does_not() {
    let (mut router, _) = router();
    browse_state(&mut router, 1, AppleBrowseEnabled::CONNECTED);
    let request = browse_request(AppleBrowseView::Recent);
    router.relay_with_id(61, Inbound::AppleBrowse(request.clone()));
    router.take_apple_requests();
    router.apple_event(AppleEvent::BrowsePage {
        playlist_genre_key: None,
        id: 61,
        generation: 1,
        scope: 12,
        collection: browse_collection(1),
        request,
        items: vec![
            browse_song_row(
                "w1-12-0",
                apple("701", "Flutter"),
                AppleRowAvailability::Playable,
            ),
            browse_song_row(
                "w1-12-1",
                apple("702", "Not here"),
                AppleRowAvailability::Unavailable,
            ),
        ],
        next_cursor: None,
        total: None,
    });
    // The worker names the artists after the page: the playable row's link reaches the page, so its artist name
    // opens the artist page wherever the song is drawn (row, player bar, Now playing, queue).
    let out = router.apple_event(AppleEvent::TrackArtists(vec![
        (cid("701"), credit("5001")),
        (cid("702"), credit("5002")),
    ]));
    let [Outbound::AppleTrackArtists { tracks }] = out.as_slice() else {
        panic!("{out:?}");
    };
    assert_eq!(
        tracks
            .iter()
            .map(|t| (t.id.as_str(), t.artist.as_str()))
            .collect::<Vec<_>>(),
        [("701", "5001")]
    );
    // That artist can now be opened; the unplayable row's artist was never handed out.
    assert!(!not_listed(&open_artist(&mut router, 62, "5001"), 62));
    assert!(not_listed(&open_artist(&mut router, 63, "5002"), 63));
}

#[test]
fn browse_pages_are_scoped_correlated_and_only_playable_rows_enter_the_allowlist() {
    let (mut router, _) = router();
    let state = browse_state(&mut router, 1, AppleBrowseEnabled::CONNECTED);
    assert_eq!(
        json_out(&state),
        serde_json::json!([{
            "op": "appleBrowseState",
            "payload": {
                "provider": "appleMusic",
                "generation": 1,
                "enabled": {
                    "recommendations": true, "recent": true, "librarySongs": true,
                    "libraryAlbums": true, "libraryArtists": true, "favorites": true,
                    "libraryPlaylists": true, "playlistTracks": true, "albumTracks": true,
                    "artistAlbums": true, "artistSingles": true, "artistAppearsOn": true, "search": true, "genres": true,
                    "charts": true
                }
            }
        }])
    );
    let request = browse_request(AppleBrowseView::LibrarySongs);
    let out = router.relay_with_id(41, Inbound::AppleBrowse(request.clone()));
    assert!(out.is_empty());
    assert_eq!(
        router.take_apple_requests(),
        [AppleRequest::Browse {
            id: 41,
            request: request.clone()
        }]
    );
    let upload = upload_only("i.upload");
    let items = vec![
        browse_song_row(
            "w1-9-0",
            apple("501", "Trusted title"),
            AppleRowAvailability::Playable,
        ),
        browse_song_row("w1-9-1", upload.clone(), AppleRowAvailability::UploadOnly),
    ];
    let out = router.apple_event(AppleEvent::BrowsePage {
        playlist_genre_key: None,
        id: 41,
        generation: 1,
        scope: 9,
        collection: browse_collection(1),
        request: request.clone(),
        items: items.clone(),
        next_cursor: Some("k3".into()),
        total: None,
    });
    assert_eq!(
        json_out(&out),
        serde_json::json!([{
            "op": "appleBrowsePage",
            "payload": {
                "id": 41,
                "provider": "appleMusic",
                "generation": 1,
                "view": "librarySongs",
                "collection": {"provider": "appleMusic", "key": "c1", "revision": 1},
                "items": serde_json::to_value(&items).unwrap(),
                "next_cursor": "k3"
            }
        }])
    );
    // Page-supplied TrackMeta never wins: the queued row uses what the worker-verified page gave the allowlist.
    let spoofed = TrackMeta {
        title: PlainText::sanitize("Spoofed title"),
        ..apple("501", "x")
    };
    play_now(&mut router, spoofed);
    let window = apple_window(&mut router);
    assert_eq!(
        window.current.expect("current").track.title.as_str(),
        "Trusted title"
    );
    // An upload-only row stays visible in the page but is refused cleanly for play.
    let refused_out = play_now(&mut router, upload);
    assert!(refused(&refused_out, IpcError::NotAllowed));

    // Cards keep their typed kind, source and opaque reference only.
    let (mut second, _) = self::router();
    let router = &mut second;
    browse_state(router, 1, AppleBrowseEnabled::CONNECTED);
    let request = browse_request(AppleBrowseView::Recent);
    router.relay_with_id(42, Inbound::AppleBrowse(request.clone()));
    router.take_apple_requests();
    let cards = vec![
        AppleBrowseItem::Card(AppleBrowseCard {
            reference: apple_ref(ResourceNamespace::Library, ResourceKind::Album, "d4"),
            title: "Album card".into(),
            subtitle: Some("Artist".into()),
            track_count: Some(9),
            catalog_id: None,
            art_key: None,
            year: None,
            can_add: false,
            can_delete: false,
            mix_line: None,
        }),
        AppleBrowseItem::Card(AppleBrowseCard {
            reference: apple_ref(ResourceNamespace::Catalog, ResourceKind::Playlist, "d5"),
            title: "Playlist card".into(),
            subtitle: None,
            track_count: None,
            catalog_id: Some("pl.5".into()),
            art_key: None,
            year: None,
            can_add: false,
            can_delete: false,
            mix_line: None,
        }),
    ];
    let out = router.apple_event(AppleEvent::BrowsePage {
        playlist_genre_key: None,
        id: 42,
        generation: 1,
        scope: 10,
        collection: browse_collection(1),
        request: request.clone(),
        items: cards.clone(),
        next_cursor: None,
        total: None,
    });
    assert_eq!(
        json_out(&out),
        serde_json::json!([{
            "op": "appleBrowsePage",
            "payload": {
                "id": 42,
                "provider": "appleMusic",
                "generation": 1,
                "view": "recent",
                "collection": {"provider": "appleMusic", "key": "c1", "revision": 1},
                "items": serde_json::to_value(&cards).unwrap()
            }
        }])
    );
    // Cards never enter the play allowlist.
    assert!(refused(
        &play_now(router, apple("777", "Never returned")),
        IpcError::NotAllowed
    ));
}

#[test]
fn a_search_page_keeps_typed_shelves_catalog_ids_and_years_and_its_songs_play() {
    let card = |kind, handle: &str, catalog: &str, year| {
        AppleBrowseItem::Card(AppleBrowseCard {
            reference: apple_ref(ResourceNamespace::Catalog, kind, handle),
            title: format!("{handle} title"),
            subtitle: Some("Someone".into()),
            track_count: None,
            catalog_id: Some(catalog.into()),
            art_key: None,
            year,
            can_add: false,
            can_delete: false,
            mix_line: None,
        })
    };
    let shelf = |handle: &str, title: &str, items| {
        AppleBrowseItem::Shelf(AppleBrowseShelf {
            reference: apple_ref(ResourceNamespace::Catalog, ResourceKind::Shelf, handle),
            title: title.into(),
            artist: None,
            items,
        })
    };
    // Fifteen songs: more than a recommendations shelf keeps, fewer than a search shelf's bound.
    let songs: Vec<AppleBrowseItem> = (0..15u32)
        .map(|i| {
            AppleBrowseItem::Song(AppleBrowseSongRow {
                popular: false,
                genre_names: Vec::new(),
                occurrence_key: format!("w1-70-{i}"),
                position: i,
                track: apple(&format!("90{i}"), "Found"),
                availability: AppleRowAvailability::Playable,
                art_key: None,
                year: None,
                lyric: None,
            })
        })
        .collect();
    let items = vec![
        shelf("d1", "Songs", songs),
        shelf(
            "d2",
            "Artists",
            vec![card(ResourceKind::Artist, "d3", "4466387", Some(1999))],
        ),
        shelf(
            "d4",
            "Albums",
            vec![
                card(ResourceKind::Album, "d5", "1105573547", Some(2016)),
                card(ResourceKind::Album, "d6", "1105573548", Some(3016)),
                card(ResourceKind::Album, "d7", "../x", Some(2016)),
            ],
        ),
        shelf(
            "d8",
            "Playlists",
            vec![card(
                ResourceKind::Playlist,
                "d9",
                "pl.2b0e6e332fdf4b7a91164da3162127b5",
                Some(2020),
            )],
        ),
    ];
    let relay = |view: AppleBrowseView, items: Vec<AppleBrowseItem>| {
        let (mut router, _) = router();
        browse_state(&mut router, 1, AppleBrowseEnabled::CONNECTED);
        let request = AppleBrowseRequest {
            query: (view == AppleBrowseView::Search).then(|| "his world".into()),
            ..browse_request(view)
        };
        assert!(
            router
                .relay_with_id(70, Inbound::AppleBrowse(request.clone()))
                .is_empty()
        );
        assert!(matches!(
            router.take_apple_requests().as_slice(),
            [AppleRequest::Browse { id: 70, request: sent }] if *sent == request
        ));
        let out = router.apple_event(AppleEvent::BrowsePage {
            playlist_genre_key: None,
            id: 70,
            generation: 1,
            scope: 70,
            collection: browse_collection(1),
            request,
            items,
            next_cursor: None,
            total: None,
        });
        let items = match out.as_slice() {
            [Outbound::AppleBrowsePage { items, .. }] => items.clone(),
            other => panic!("{other:?}"),
        };
        (router, items)
    };
    let shelf_items = |items: &[AppleBrowseItem], at: usize| match &items[at] {
        AppleBrowseItem::Shelf(shelf) => shelf.items.clone(),
        other => panic!("{other:?}"),
    };
    let card_fields = |item: &AppleBrowseItem| match item {
        AppleBrowseItem::Card(card) => (card.catalog_id.clone(), card.year),
        other => panic!("{other:?}"),
    };
    let (mut router, found) = relay(AppleBrowseView::Search, items.clone());
    assert_eq!(
        shelf_items(&found, 0).len(),
        15,
        "a search shelf is not cut to ten"
    );
    // Artist and album cards keep their catalog id in a search; only an album keeps a plausible year.
    assert_eq!(
        card_fields(&shelf_items(&found, 1)[0]),
        (Some("4466387".into()), None)
    );
    assert_eq!(
        shelf_items(&found, 2)
            .iter()
            .map(card_fields)
            .collect::<Vec<_>>(),
        [
            (Some("1105573547".into()), Some(2016)),
            (Some("1105573548".into()), None),
            (None, Some(2016)),
        ]
    );
    assert_eq!(
        card_fields(&shelf_items(&found, 3)[0]),
        (Some("pl.2b0e6e332fdf4b7a91164da3162127b5".into()), None)
    );
    // The artist card of the search opens its page.
    assert!(!not_listed(&open_artist(&mut router, 71, "4466387"), 71));
    // Found songs join the play allowlist like any browse row.
    let window = {
        play_now(&mut router, apple("9014", "Found"));
        apple_window(&mut router)
    };
    assert_eq!(
        window.current.expect("current").track.title.as_str(),
        "Found"
    );
    // Outside a search the old rules hold: ten per shelf, catalog ids on playlists only, no year.
    let (_, browsed) = relay(AppleBrowseView::Recommendations, items);
    assert_eq!(
        shelf_items(&browsed, 0).len(),
        banana_ipc::MAX_APPLE_SHELF_ITEMS
    );
    assert_eq!(card_fields(&shelf_items(&browsed, 1)[0]), (None, None));
    assert_eq!(card_fields(&shelf_items(&browsed, 2)[0]), (None, None));
    assert_eq!(
        card_fields(&shelf_items(&browsed, 3)[0]),
        (Some("pl.2b0e6e332fdf4b7a91164da3162127b5".into()), None)
    );
}

#[test]
fn every_artist_card_of_a_search_page_can_be_opened_without_one_of_their_songs() {
    let card = |namespace, handle: &str, catalog: &str| {
        AppleBrowseItem::Card(AppleBrowseCard {
            reference: apple_ref(namespace, ResourceKind::Artist, handle),
            title: "Made Up".into(),
            subtitle: None,
            track_count: None,
            catalog_id: Some(catalog.into()),
            art_key: None,
            year: None,
            can_add: false,
            can_delete: false,
            mix_line: None,
        })
    };
    let (mut router, _) = router();
    browse_state(&mut router, 1, AppleBrowseEnabled::CONNECTED);
    let request = AppleBrowseRequest {
        query: Some("made up".into()),
        ..browse_request(AppleBrowseView::Search)
    };
    router.relay_with_id(80, Inbound::AppleBrowse(request.clone()));
    router.take_apple_requests();
    router.apple_event(AppleEvent::BrowsePage {
        playlist_genre_key: None,
        id: 80,
        generation: 1,
        scope: 80,
        collection: browse_collection(1),
        request,
        items: vec![
            card(ResourceNamespace::Catalog, "d1", "8001"),
            AppleBrowseItem::Shelf(AppleBrowseShelf {
                reference: apple_ref(ResourceNamespace::Catalog, ResourceKind::Shelf, "d2"),
                title: "Artists".into(),
                artist: None,
                items: vec![
                    card(ResourceNamespace::Catalog, "d3", "8002"),
                    card(ResourceNamespace::Library, "d4", "8003"),
                ],
            }),
        ],
        next_cursor: None,
        total: None,
    });
    for (request, artist) in [(81, "8001"), (82, "8002")] {
        assert!(!not_listed(
            &open_artist(&mut router, request, artist),
            request
        ));
    }
    // A library card carries no catalog id to the page, so nothing was handed out for it.
    assert!(not_listed(&open_artist(&mut router, 83, "8003"), 83));
}
