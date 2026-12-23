use super::*;

#[test]
fn browse_genre_overflow_preserves_every_song_and_the_cursor() {
    let mut request = browse_request(AppleBrowseView::PlaylistTracks);
    request.detail = Some(apple_ref(
        ResourceNamespace::Library,
        ResourceKind::Playlist,
        "d1",
    ));
    let collection = browse_collection(1);
    let text = PlainText::sanitize(&"\"".repeat(banana_ipc::MAX_APPLE_ROW_TEXT_BYTES));
    let genres: Vec<_> = (0..8)
        .map(|index| PlainText::sanitize(&format!("{index}{}", "\"".repeat(95))))
        .collect();
    let items: Vec<_> = (0..25)
        .map(|index| {
            let mut item = browse_song_row(
                &format!("w1-79-{index}"),
                TrackMeta {
                    title: text.clone(),
                    artist: text.clone(),
                    album: Some(text.clone()),
                    ..apple("701", "Song")
                },
                AppleRowAvailability::Playable,
            );
            let AppleBrowseItem::Song(row) = &mut item else {
                unreachable!()
            };
            row.genre_names.clone_from(&genres);
            item
        })
        .collect();
    let cursor = Some("k-next".to_owned());
    let candidate = Outbound::AppleBrowsePage {
        id: 79,
        provider: ResourceProvider::AppleMusic,
        generation: 1,
        view: request.view,
        detail: request.detail.clone(),
        collection: collection.clone(),
        items: items.clone(),
        next_cursor: cursor.clone(),
        total: Some(59),
    };
    assert!(matches!(
        banana_ipc::encode(&candidate),
        Err(IpcError::TooLarge)
    ));

    let (fitted, next) = fit_browse_page(
        79,
        1,
        &request,
        &collection,
        items,
        cursor.clone(),
        Some(59),
    )
    .unwrap();
    assert_eq!(fitted.len(), 25);
    assert_eq!(next, cursor);
    assert!(
        fitted
            .iter()
            .all(|item| matches!(item, AppleBrowseItem::Song(row) if row.genre_names.is_empty()))
    );
}

#[test]
fn browse_page_is_bounded_before_it_reaches_the_page() {
    let (mut router, _) = router();
    browse_state(&mut router, 1, AppleBrowseEnabled::CONNECTED);
    let request = browse_request(AppleBrowseView::LibrarySongs);
    router.relay_with_id(70, Inbound::AppleBrowse(request.clone()));
    router.take_apple_requests();
    let mut items: Vec<AppleBrowseItem> = (0..30)
        .map(|n| {
            browse_song_row(
                &format!("w1-70-{n}"),
                TrackMeta {
                    title: PlainText::sanitize(&"t".repeat(1024)),
                    artist: PlainText::sanitize(&"a".repeat(1024)),
                    album: Some(PlainText::sanitize(&"b".repeat(1024))),
                    ..apple("701", "x")
                },
                AppleRowAvailability::Playable,
            )
        })
        .collect();
    items.push(AppleBrowseItem::Card(AppleBrowseCard {
        reference: apple_ref(ResourceNamespace::Library, ResourceKind::Playlist, "d1"),
        title: "T".repeat(900),
        subtitle: Some("S".repeat(900)),
        track_count: None,
        catalog_id: None,
        art_key: None,
        year: None,
        can_add: false,
        can_delete: false,
        mix_line: None,
    }));
    items.push(AppleBrowseItem::Shelf(AppleBrowseShelf {
        reference: apple_ref(ResourceNamespace::Catalog, ResourceKind::Shelf, "d2"),
        title: "Shelf".into(),
        artist: None,
        items: (0..20)
            .map(|n| {
                browse_song_row(
                    &format!("nested-{n}"),
                    apple("702", "Nested"),
                    AppleRowAvailability::Playable,
                )
            })
            .collect(),
    }));
    let out = router.apple_event(AppleEvent::BrowsePage {
        playlist_genre_key: None,
        id: 70,
        generation: 1,
        scope: 20,
        collection: browse_collection(1),
        request,
        items,
        next_cursor: Some("k9".into()),
        total: None,
    });
    let [Outbound::AppleBrowsePage { items, .. }] = out.as_slice() else {
        panic!("{out:?}");
    };
    assert_eq!(items.len(), 25);
    for item in items {
        if let AppleBrowseItem::Song(row) = item {
            assert!(row.track.title.as_str().len() <= banana_ipc::MAX_APPLE_ROW_TEXT_BYTES);
            assert!(row.track.artist.as_str().len() <= banana_ipc::MAX_APPLE_ROW_TEXT_BYTES);
            assert!(
                row.track.album.as_ref().unwrap().as_str().len()
                    <= banana_ipc::MAX_APPLE_ROW_TEXT_BYTES
            );
        }
    }
    banana_ipc::encode(&out[0]).expect("the bounded page fits one transport frame");
}

#[test]
fn a_trimmed_browse_page_clears_its_cursor_so_load_more_cannot_skip_rows_or_loop() {
    let (mut router, _) = router();
    browse_state(&mut router, 1, AppleBrowseEnabled::CONNECTED);
    let request = browse_request(AppleBrowseView::Recommendations);
    router.relay_with_id(72, Inbound::AppleBrowse(request.clone()));
    router.take_apple_requests();
    let quotes = "\"".repeat(banana_ipc::MAX_APPLE_CARD_TEXT_BYTES);
    let row = |n: u32| {
        browse_song_row(
            &format!("w1-72-{n}"),
            apple(&format!("{}", 800 + n), "Row"),
            AppleRowAvailability::Playable,
        )
    };
    // Nested quote-heavy shelves overflow one frame even after per-row bounds, so the tail must be trimmed.
    let mut oversized = Vec::new();
    for shelf in 0..4u32 {
        let mut cards = Vec::new();
        for card in 0..9u32 {
            cards.push(AppleBrowseItem::Card(AppleBrowseCard {
                reference: apple_ref(
                    ResourceNamespace::Catalog,
                    ResourceKind::Album,
                    &format!("d{shelf}{card}"),
                ),
                title: quotes.clone(),
                subtitle: Some(quotes.clone()),
                track_count: Some(10),
                catalog_id: None,
                art_key: None,
                year: None,
                can_add: false,
                can_delete: false,
                mix_line: None,
            }));
        }
        cards.push(row(shelf));
        oversized.push(AppleBrowseItem::Shelf(AppleBrowseShelf {
            reference: apple_ref(
                ResourceNamespace::Catalog,
                ResourceKind::Shelf,
                &format!("d{shelf}"),
            ),
            title: quotes.clone(),
            artist: None,
            items: cards,
        }));
    }
    let nested_len = |items: &[AppleBrowseItem]| -> usize {
        items
            .iter()
            .map(|item| match item {
                AppleBrowseItem::Shelf(shelf) => shelf.items.len(),
                _ => 1,
            })
            .sum()
    };
    assert_eq!(nested_len(&oversized), 40);
    assert!(
        serde_json::to_vec(&oversized).unwrap().len() > banana_ipc::MAX_FRAME_BYTES,
        "the unbounded nested page would not fit one frame"
    );

    // The host trims tail rows to fit. The worker's cursor names the page after the full upstream page, so
    // forwarding it would skip the trimmed rows; the host cannot mint a mid-page cursor, so it clears it.
    // Delivering the same oversized input again stays cursorless and trims identically, so retries cannot loop.
    let mut emitted_lens = Vec::new();
    for attempt in 0..2u32 {
        let id = 72 + attempt;
        let out = router.apple_event(AppleEvent::BrowsePage {
            playlist_genre_key: None,
            id,
            generation: 1,
            scope: 22 + u64::from(attempt),
            collection: browse_collection(1),
            request: request.clone(),
            items: oversized.clone(),
            next_cursor: Some("k-next".into()),
            total: None,
        });
        let [
            Outbound::AppleBrowsePage {
                items, next_cursor, ..
            },
        ] = out.as_slice()
        else {
            panic!("{out:?}");
        };
        assert!(
            nested_len(items) < 40,
            "tail rows were trimmed to fit one frame"
        );
        assert_eq!(
            next_cursor.as_deref(),
            None,
            "a trimmed page forwards no cursor, so Load more cannot skip trimmed rows or repeat a page"
        );
        banana_ipc::encode(&out[0]).expect("the trimmed page fits one transport frame");
        emitted_lens.push(nested_len(items));
    }
    assert_eq!(emitted_lens[0], emitted_lens[1]);

    // A page that fits keeps its cursor, so normal Load more still reaches the worker's next page.
    let out = router.apple_event(AppleEvent::BrowsePage {
        playlist_genre_key: None,
        id: 78,
        generation: 1,
        scope: 25,
        collection: browse_collection(1),
        request,
        items: vec![row(0)],
        next_cursor: Some("k-next".into()),
        total: None,
    });
    let [Outbound::AppleBrowsePage { next_cursor, .. }] = out.as_slice() else {
        panic!("{out:?}");
    };
    assert_eq!(next_cursor.as_deref(), Some("k-next"));
}

#[test]
fn nested_recommendation_shelves_with_quote_heavy_text_stay_inside_one_encoded_frame() {
    let (mut router, _) = router();
    browse_state(&mut router, 1, AppleBrowseEnabled::CONNECTED);
    let request = browse_request(AppleBrowseView::Recommendations);
    router.relay_with_id(71, Inbound::AppleBrowse(request.clone()));
    router.take_apple_requests();
    // Each string is at the per-card limit before JSON escaping; quotes double its encoded size.
    let quotes = "\"".repeat(banana_ipc::MAX_APPLE_CARD_TEXT_BYTES);
    let mut original_songs = Vec::new();
    let mut items = Vec::new();
    for shelf in 0..4u32 {
        let mut nested = Vec::new();
        for card in 0..9u32 {
            nested.push(AppleBrowseItem::Card(AppleBrowseCard {
                reference: apple_ref(
                    ResourceNamespace::Catalog,
                    ResourceKind::Album,
                    &format!("d{shelf}{card}"),
                ),
                title: quotes.clone(),
                subtitle: Some(quotes.clone()),
                track_count: Some(10),
                catalog_id: None,
                art_key: None,
                year: None,
                can_add: false,
                can_delete: false,
                mix_line: None,
            }));
        }
        let song_id = format!("75{shelf}");
        original_songs.push(song_id.clone());
        nested.push(browse_song_row(
            &format!("w1-21-{shelf}"),
            apple(&song_id, "Nested row"),
            AppleRowAvailability::Playable,
        ));
        items.push(AppleBrowseItem::Shelf(AppleBrowseShelf {
            reference: apple_ref(
                ResourceNamespace::Catalog,
                ResourceKind::Shelf,
                &format!("d{shelf}"),
            ),
            title: quotes.clone(),
            artist: None,
            items: nested,
        }));
    }
    assert!(
        serde_json::to_vec(&items).unwrap().len() > banana_ipc::MAX_FRAME_BYTES,
        "the unbounded nested page would not fit one frame"
    );
    let out = router.apple_event(AppleEvent::BrowsePage {
        playlist_genre_key: None,
        id: 71,
        generation: 1,
        scope: 21,
        collection: browse_collection(1),
        request,
        items,
        next_cursor: Some("k9".into()),
        total: None,
    });
    let [Outbound::AppleBrowsePage { items: emitted, .. }] = out.as_slice() else {
        panic!("expected one bounded page, got {out:?}");
    };
    let frame = banana_ipc::encode(&out[0]).expect("the complete encoded nested page fits");
    assert!(frame.len() <= 4 + banana_ipc::MAX_FRAME_BYTES);
    let mut emitted_songs = Vec::new();
    let mut nested_count = 0usize;
    for item in emitted {
        match item {
            AppleBrowseItem::Shelf(shelf) => {
                assert!(shelf.title.len() <= banana_ipc::MAX_APPLE_CARD_TEXT_BYTES);
                assert!(shelf.items.len() <= banana_ipc::MAX_APPLE_SHELF_ITEMS);
                nested_count += shelf.items.len();
                for nested in &shelf.items {
                    match nested {
                        AppleBrowseItem::Card(card) => {
                            assert!(card.title.len() <= banana_ipc::MAX_APPLE_CARD_TEXT_BYTES);
                            assert!(card.subtitle.as_ref().is_some_and(|subtitle| {
                                subtitle.len() <= banana_ipc::MAX_APPLE_CARD_TEXT_BYTES
                            }));
                        }
                        AppleBrowseItem::Song(row) => {
                            if let TrackIdentity::Catalog(id) = &row.track.identity {
                                emitted_songs.push(id.as_str().to_owned());
                            }
                        }
                        AppleBrowseItem::Shelf(_) => panic!("no nested shelf expected"),
                    }
                }
            }
            other => panic!("expected shelves only, got {other:?}"),
        }
    }
    assert!(nested_count < 40, "the tail was trimmed to fit the frame");
    // Only rows that actually survived the encoded-page fit were admitted to the allowlist.
    assert!(!emitted_songs.is_empty());
    assert!(emitted_songs.len() < original_songs.len());
    assert_eq!(router.apple.allowed.len(), emitted_songs.len());
    for id in &emitted_songs {
        let identity = TrackIdentity::Catalog(CatalogId::new(id).unwrap());
        assert!(
            router.apple.allowed.contains_key(&identity),
            "{id} admitted"
        );
    }
    for id in &original_songs {
        if !emitted_songs.contains(id) {
            let identity = TrackIdentity::Catalog(CatalogId::new(id).unwrap());
            assert!(
                !router.apple.allowed.contains_key(&identity),
                "trimmed row {id} is never admitted"
            );
        }
    }
}

#[test]
fn an_album_card_keeps_its_catalog_id_and_year_among_an_artists_singles_only() {
    for (view, kept) in [
        (AppleBrowseView::ArtistSingles, true),
        (AppleBrowseView::ArtistAppearsOn, true),
        (AppleBrowseView::Recent, false),
    ] {
        let (mut router, _) = router();
        browse_state(&mut router, 1, AppleBrowseEnabled::CONNECTED);
        let mut request = browse_request(view);
        if kept {
            request.detail = Some(apple_ref(
                ResourceNamespace::Catalog,
                ResourceKind::Artist,
                "d1",
            ));
        }
        router.relay_with_id(70, Inbound::AppleBrowse(request.clone()));
        router.take_apple_requests();
        let out = router.apple_event(AppleEvent::BrowsePage {
            playlist_genre_key: None,
            id: 70,
            generation: 1,
            scope: 20,
            collection: browse_collection(1),
            request,
            items: vec![AppleBrowseItem::Card(AppleBrowseCard {
                reference: apple_ref(ResourceNamespace::Catalog, ResourceKind::Album, "d2"),
                title: "Single".into(),
                subtitle: None,
                track_count: Some(1),
                catalog_id: Some("7001".into()),
                art_key: None,
                year: Some(2023),
                can_add: false,
                can_delete: false,
                mix_line: None,
            })],
            next_cursor: None,
            total: None,
        });
        let [Outbound::AppleBrowsePage { items, .. }] = out.as_slice() else {
            panic!("{out:?}");
        };
        let AppleBrowseItem::Card(card) = &items[0] else {
            panic!("{items:?}");
        };
        assert_eq!(card.catalog_id.is_some(), kept, "{view:?}");
        assert_eq!(card.year.is_some(), kept, "{view:?}");
    }
}
