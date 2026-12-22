use super::*;

#[test]
fn browse_scope_retirement_and_generation_change_remove_browse_allowlist_entries() {
    let (mut router, _) = router();
    browse_state(&mut router, 1, AppleBrowseEnabled::CONNECTED);
    let request = browse_request(AppleBrowseView::LibrarySongs);
    router.relay_with_id(50, Inbound::AppleBrowse(request.clone()));
    router.take_apple_requests();
    let row = |scope: u64| {
        AppleBrowseItem::Song(AppleBrowseSongRow {
            popular: false,
            genre_names: Vec::new(),
            occurrence_key: format!("w1-{scope}-0"),
            position: 0,
            track: apple("601", "Browse one"),
            availability: AppleRowAvailability::Playable,
            art_key: None,
            year: None,
        })
    };
    // Page scope 11 allows the row.
    router.apple_event(AppleEvent::BrowsePage {
        playlist_genre_key: None,
        id: 50,
        generation: 1,
        scope: 11,
        collection: browse_collection(1),
        request: request.clone(),
        items: vec![row(11)],
        next_cursor: None,
        total: None,
    });
    // The worker evicting or replacing that page retires its allowlist entries.
    assert!(
        router
            .apple_event(AppleEvent::BrowseScopeRetired {
                generation: 1,
                scope: 11
            })
            .is_empty()
    );
    assert!(refused(
        &play_now(&mut router, apple("601", "Browse one")),
        IpcError::NotAllowed
    ));
    // A new page record allows it again.
    router.relay_with_id(51, Inbound::AppleBrowse(request.clone()));
    router.take_apple_requests();
    router.apple_event(AppleEvent::BrowsePage {
        playlist_genre_key: None,
        id: 51,
        generation: 1,
        scope: 12,
        collection: browse_collection(1),
        request: request.clone(),
        items: vec![row(12)],
        next_cursor: None,
        total: None,
    });
    // An account generation change drops every browse-origin entry, even without a scope event.
    let state = browse_state(&mut router, 2, AppleBrowseEnabled::CONNECTED);
    assert_eq!(
        json_out(&state)[0]["payload"],
        serde_json::json!({
            "provider": "appleMusic",
            "generation": 2,
            "enabled": {
                "recommendations": true, "recent": true, "librarySongs": true,
                "libraryAlbums": true, "libraryArtists": true, "favorites": false,
                "libraryPlaylists": true, "playlistTracks": true, "albumTracks": true,
                "artistAlbums": true, "artistSingles": true, "search": true, "genres": true,
                "charts": true
            }
        })
    );
    assert!(refused(
        &play_now(&mut router, apple("601", "Browse one")),
        IpcError::NotAllowed
    ));
    // A page tagged with the retired generation is dropped without touching the allowlist.
    let stale = router.apple_event(AppleEvent::BrowsePage {
        playlist_genre_key: None,
        id: 52,
        generation: 1,
        scope: 13,
        collection: browse_collection(1),
        request: request.clone(),
        items: vec![row(13)],
        next_cursor: None,
        total: None,
    });
    assert!(stale.is_empty());
    assert!(refused(
        &play_now(&mut router, apple("601", "Browse one")),
        IpcError::NotAllowed
    ));
    // Rows from the new generation can play again.
    router.relay_with_id(53, Inbound::AppleBrowse(request.clone()));
    router.take_apple_requests();
    router.apple_event(AppleEvent::BrowsePage {
        playlist_genre_key: None,
        id: 53,
        generation: 2,
        scope: 14,
        collection: browse_collection(1),
        request,
        items: vec![row(14)],
        next_cursor: None,
        total: None,
    });
    let out = play_now(&mut router, apple("601", "Browse one"));
    assert!(!refused(&out, IpcError::NotAllowed));
}

#[test]
fn browse_refusals_are_closed_and_gated_off_and_existing_flows_are_unchanged() {
    // Gated off: the browse op is refused like any Apple op and local commands are untouched.
    let engine = Recorder::default();
    let mut gated = Router::with_local(Box::new(engine.clone()), library());
    let out = gated.relay_with_id(
        60,
        Inbound::AppleBrowse(browse_request(AppleBrowseView::LibrarySongs)),
    );
    assert!(refused(&out, IpcError::NotAllowed));
    let out = play_now(&mut gated, local(1));
    assert!(!refused(&out, IpcError::NotAllowed));

    let (mut router, _) = router();
    // Connected status but no browse state yet: the generation is 0 and nothing is enabled.
    let out = router.relay_with_id(
        61,
        Inbound::AppleBrowse(browse_request(AppleBrowseView::Recent)),
    );
    assert_eq!(
        json_out(&out),
        serde_json::json!([{
            "op": "appleBrowseFailed",
            "payload": {"id": 61, "provider": "appleMusic", "generation": 0, "view": "recent", "code": "notConnected"}
        }])
    );
    browse_state(&mut router, 1, AppleBrowseEnabled::CONNECTED);
    router.take_apple_requests();
    // Favorites has no verified read route: closed refusal, nothing queued.
    let out = router.relay_with_id(
        62,
        Inbound::AppleBrowse(browse_request(AppleBrowseView::Favorites)),
    );
    assert_eq!(
        json_out(&out),
        serde_json::json!([{
            "op": "appleBrowseFailed",
            "payload": {"id": 62, "provider": "appleMusic", "generation": 1, "view": "favorites", "code": "favoritesUnavailable"}
        }])
    );
    assert!(router.take_apple_requests().is_empty());
    // A detail view without a detail reference is a shape error even when relayed directly.
    let out = router.relay_with_id(
        63,
        Inbound::AppleBrowse(browse_request(AppleBrowseView::PlaylistTracks)),
    );
    assert!(refused(&out, IpcError::Schema));
    // Existing Apple search and queue snapshots still work beside browse.
    let out = router.relay_with_id(
        64,
        Inbound::AppleSearch {
            query: "song".into(),
        },
    );
    assert!(out.is_empty());
    let requests = router.take_apple_requests();
    assert_eq!(
        requests,
        [AppleRequest::Search {
            query_id: 64,
            query: "song".into()
        }]
    );
    found(&mut router, &[apple("1", "One")]);
    play_now(&mut router, apple("1", "One"));
    command(&mut router, Command::TogglePlay);
    assert_eq!(title(open(&router).0.as_ref().unwrap()), "One");
    // Signing out clears browse enablement and the generation's rows.
    router.relay(Inbound::AppleSignOut);
    let out = router.relay_with_id(
        65,
        Inbound::AppleBrowse(browse_request(AppleBrowseView::Recent)),
    );
    assert_eq!(
        json_out(&out),
        serde_json::json!([{
            "op": "appleBrowseFailed",
            "payload": {"id": 65, "provider": "appleMusic", "generation": 1, "view": "recent", "code": "notConnected"}
        }])
    );
    // Failed pages are forwarded with the inbound id and closed code.
    router.apple_event(AppleEvent::Status {
        state: AppleState::Connected,
        reason: None,
    });
    browse_state(&mut router, 2, AppleBrowseEnabled::CONNECTED);
    let out = router.apple_event(AppleEvent::BrowseFailed {
        id: 66,
        generation: 2,
        view: AppleBrowseView::LibraryPlaylists,
        detail: None,
        code: AppleBrowseFailure::Timeout,
    });
    assert_eq!(
        json_out(&out),
        serde_json::json!([{
            "op": "appleBrowseFailed",
            "payload": {"id": 66, "provider": "appleMusic", "generation": 2, "view": "libraryPlaylists", "code": "timeout"}
        }])
    );
}

#[test]
fn library_albums_artists_and_artist_albums_route_with_typed_refs_and_gating() {
    let (mut router, _) = router();
    browse_state(&mut router, 1, AppleBrowseEnabled::CONNECTED);
    let albums_request = browse_request(AppleBrowseView::LibraryAlbums);
    let artists_request = browse_request(AppleBrowseView::LibraryArtists);
    let artist_ref = apple_ref(ResourceNamespace::Library, ResourceKind::Artist, "d20");
    let artist_albums_request = AppleBrowseRequest {
        view: AppleBrowseView::ArtistAlbums,
        detail: Some(artist_ref.clone()),
        cursor: None,
        refresh: false,
        query: None,
    };
    assert!(
        router
            .relay_with_id(110, Inbound::AppleBrowse(albums_request.clone()))
            .is_empty()
    );
    assert!(
        router
            .relay_with_id(111, Inbound::AppleBrowse(artists_request.clone()))
            .is_empty()
    );
    assert!(
        router
            .relay_with_id(112, Inbound::AppleBrowse(artist_albums_request.clone()))
            .is_empty()
    );
    assert_eq!(
        router.take_apple_requests(),
        [
            AppleRequest::Browse {
                id: 110,
                request: albums_request.clone(),
            },
            AppleRequest::Browse {
                id: 111,
                request: artists_request.clone(),
            },
            AppleRequest::Browse {
                id: 112,
                request: artist_albums_request.clone(),
            },
        ]
    );

    // Library album cards forward with their library namespace and keep their cursor.
    let album_card = AppleBrowseItem::Card(AppleBrowseCard {
        reference: apple_ref(ResourceNamespace::Library, ResourceKind::Album, "d21"),
        title: "Library Album".into(),
        subtitle: Some("Artist".into()),
        track_count: Some(9),
        catalog_id: None,
        art_key: None,
        year: None,
        can_add: false,
        can_delete: false,
        mix_line: None,
    });
    let out = router.apple_event(AppleEvent::BrowsePage {
        playlist_genre_key: None,
        id: 110,
        generation: 1,
        scope: 50,
        collection: browse_collection(1),
        request: albums_request.clone(),
        items: vec![album_card.clone()],
        next_cursor: Some("k1".into()),
        total: None,
    });
    let [
        Outbound::AppleBrowsePage {
            id: echoed_id,
            view: AppleBrowseView::LibraryAlbums,
            detail: None,
            items,
            next_cursor,
            ..
        },
    ] = out.as_slice()
    else {
        panic!("{out:?}");
    };
    assert_eq!(*echoed_id, 110);
    assert_eq!(items, &[album_card]);
    assert_eq!(next_cursor.as_deref(), Some("k1"));

    // Library artist cards forward with an artist reference, and artist albums echo the exact detail scope.
    let artist_card = AppleBrowseItem::Card(AppleBrowseCard {
        reference: artist_ref.clone(),
        title: "Library Artist".into(),
        subtitle: None,
        track_count: None,
        catalog_id: None,
        art_key: None,
        year: None,
        can_add: false,
        can_delete: false,
        mix_line: None,
    });
    let out = router.apple_event(AppleEvent::BrowsePage {
        playlist_genre_key: None,
        id: 111,
        generation: 1,
        scope: 51,
        collection: browse_collection(1),
        request: artists_request.clone(),
        items: vec![artist_card.clone()],
        next_cursor: None,
        total: None,
    });
    assert_eq!(
        json_out(&out)[0]["payload"]["items"],
        serde_json::json!([artist_card])
    );
    assert_eq!(json_out(&out)[0]["payload"]["view"], "libraryArtists");
    let artist_album = AppleBrowseItem::Card(AppleBrowseCard {
        reference: apple_ref(ResourceNamespace::Library, ResourceKind::Album, "d22"),
        title: "Artist Album".into(),
        subtitle: Some("Library Artist".into()),
        track_count: None,
        catalog_id: None,
        art_key: None,
        year: None,
        can_add: false,
        can_delete: false,
        mix_line: None,
    });
    let out = router.apple_event(AppleEvent::BrowsePage {
        playlist_genre_key: None,
        id: 112,
        generation: 1,
        scope: 52,
        collection: browse_collection(1),
        request: artist_albums_request.clone(),
        items: vec![artist_album.clone()],
        next_cursor: None,
        total: None,
    });
    let [
        Outbound::AppleBrowsePage {
            view: AppleBrowseView::ArtistAlbums,
            detail: Some(echoed),
            items,
            ..
        },
    ] = out.as_slice()
    else {
        panic!("{out:?}");
    };
    assert_eq!(echoed, &artist_ref);
    assert_eq!(items, &[artist_album]);
    // Cards never enter the play allowlist.
    assert!(refused(
        &play_now(&mut router, apple("999", "Never returned")),
        IpcError::NotAllowed
    ));

    // Turning the new views off gives correlated Unavailable replies and queues nothing.
    let mut gated = AppleBrowseEnabled::CONNECTED;
    gated.library_albums = false;
    gated.library_artists = false;
    gated.artist_albums = false;
    browse_state(&mut router, 1, gated);
    for (id, request) in [
        (113, albums_request),
        (114, artists_request),
        (115, artist_albums_request),
    ] {
        let out = router.relay_with_id(id, Inbound::AppleBrowse(request));
        assert_eq!(
            json_out(&out)[0]["payload"]["code"],
            serde_json::json!("unavailable"),
            "{out:?}"
        );
    }
    assert!(router.take_apple_requests().is_empty());
    // Missing detail for artist albums is a shape refusal, and Favorites stays honestly unavailable.
    let out = router.relay_with_id(
        116,
        Inbound::AppleBrowse(browse_request(AppleBrowseView::ArtistAlbums)),
    );
    assert!(refused(&out, IpcError::Schema));
    let out = router.relay_with_id(
        117,
        Inbound::AppleBrowse(browse_request(AppleBrowseView::Favorites)),
    );
    assert_eq!(
        json_out(&out)[0]["payload"]["code"],
        serde_json::json!("favoritesUnavailable")
    );
    assert!(router.take_apple_requests().is_empty());
}
