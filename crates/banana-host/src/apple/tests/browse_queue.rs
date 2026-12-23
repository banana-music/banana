use super::*;

#[test]
fn browse_rows_queue_and_play_in_a_mixed_queue_with_local_and_soundcloud() {
    let (mut router, engine) = router();
    router.enable_soundcloud();
    browse_state(&mut router, 1, AppleBrowseEnabled::CONNECTED);
    let request = browse_request(AppleBrowseView::LibrarySongs);
    router.relay_with_id(80, Inbound::AppleBrowse(request.clone()));
    router.take_apple_requests();
    router.apple_event(AppleEvent::BrowsePage {
        playlist_genre_key: None,
        id: 80,
        generation: 1,
        scope: 30,
        collection: browse_collection(1),
        request,
        items: vec![
            browse_song_row(
                "w1-30-0",
                apple("801", "Browse one"),
                AppleRowAvailability::Playable,
            ),
            browse_song_row(
                "w1-30-1",
                apple("802", "Browse two"),
                AppleRowAvailability::Playable,
            ),
        ],
        next_cursor: None,
        total: None,
    });
    // A SoundCloud link item is playing; a local row and two browse rows queue behind it.
    router.apply(Input::Command(Command::QueueSoundCloud {
        track: TrackMeta {
            identity: TrackIdentity::SoundCloud(
                Permalink::parse("https://soundcloud.com/a/b").unwrap(),
            ),
            library_id: None,
            title: PlainText::sanitize("Widget track"),
            artist: PlainText::sanitize("Uploader"),
            album: None,
            duration_ms: None,
        },
        thumbnail_url: None,
        placement: Default::default(),
    }));
    command(&mut router, Command::TogglePlay);
    let page_meta = |id: &str| TrackMeta {
        title: PlainText::sanitize("page title"),
        ..apple(id, "page")
    };
    // Play Next inserts right after the current item, so queue the intended order in reverse.
    command(
        &mut router,
        Command::PlayNext {
            track: page_meta("802"),
        },
    );
    command(
        &mut router,
        Command::PlayNext {
            track: page_meta("801"),
        },
    );
    command(&mut router, Command::PlayNext { track: local(1) });
    let (current, _, picks) = open(&router);
    let sc = current.expect("SoundCloud item plays");
    assert!(matches!(
        sc.entry.track.identity,
        TrackIdentity::SoundCloud(_)
    ));
    assert_eq!(picks.len(), 3);
    assert!(matches!(
        picks[0].entry.track.identity,
        TrackIdentity::Local(_)
    ));
    assert_eq!(picks[1].entry.track.title.as_str(), "Browse one");
    assert_eq!(picks[2].entry.track.title.as_str(), "Browse two");
    // The Apple engine is given the coming Apple rows, nothing current while SoundCloud owns the window.
    let window = apple_window(&mut router);
    assert!(window.current.is_none());
    // The base window's two next slots hold the local row and the first Apple row; the Apple lookahead keeps the Apple one.
    assert_eq!(
        window
            .next
            .iter()
            .flatten()
            .map(|slot| slot.track.title.as_str())
            .collect::<Vec<_>>(),
        ["Browse one"]
    );
    assert!(engine.take().iter().all(|c| match c {
        PlayerCommand::LoadWindow(window) => window.current.is_none(),
        _ => true,
    }));
    router.take_soundcloud_commands();

    // SoundCloud ends: the local row is next and goes to the local engine, then the first Apple row, then the second.
    router.report_soundcloud(PlayerReport::Ended { entry: sc.entry.id });
    router.tick(1_000);
    let (current, _, _) = open(&router);
    assert_eq!(title(current.as_ref().unwrap()), "Local 1");
    assert_eq!(
        engine.take().into_iter().rev().find_map(|c| match c {
            PlayerCommand::LoadWindow(window) => Some(
                window
                    .current
                    .map(|slot| slot.track.title.as_str().to_owned())
            ),
            _ => None,
        }),
        Some(Some("Local 1".into()))
    );
    assert!(apple_players(&mut router).iter().all(|c| match c {
        PlayerCommand::LoadWindow(window) => window.current.is_none(),
        _ => true,
    }));
    let local_entry = current.unwrap().entry.id;
    engine.push(PlayerReport::Ended { entry: local_entry });
    router.tick(2_000);
    router.tick(3_000);
    let (current, _, _) = open(&router);
    assert_eq!(title(current.as_ref().unwrap()), "Browse one");
    let first_apple = apple_window(&mut router)
        .current
        .expect("first Apple row plays")
        .entry;
    assert!(engine.take().iter().all(|c| match c {
        PlayerCommand::LoadWindow(window) => window.current.is_none(),
        _ => true,
    }));
    // The Apple engine owns transport and plays the browse row; the second browse row is still coming up.
    router.apple_event(AppleEvent::Report(PlayerReport::Ended {
        entry: first_apple,
    }));
    router.tick(1_000);
    let (current, _, _) = open(&router);
    assert_eq!(title(current.as_ref().unwrap()), "Browse two");
    let second = apple_window(&mut router)
        .current
        .expect("second Apple row plays")
        .entry;
    assert_ne!(first_apple, second);
    // The rows never came from search or lookup: without the browse page they could not have entered the queue.
    let (mut bare, _) = self::router();
    browse_state(&mut bare, 1, AppleBrowseEnabled::CONNECTED);
    assert!(refused(
        &play_now(&mut bare, apple("801", "Browse one")),
        IpcError::NotAllowed
    ));
}

#[test]
fn duplicate_browse_occurrences_keep_their_positions_and_both_queue_in_order() {
    let (mut router, _) = router();
    browse_state(&mut router, 1, AppleBrowseEnabled::CONNECTED);
    let request = AppleBrowseRequest {
        view: AppleBrowseView::PlaylistTracks,
        detail: Some(apple_ref(
            ResourceNamespace::Library,
            ResourceKind::Playlist,
            "d7",
        )),
        cursor: None,
        refresh: false,
        query: None,
    };
    router.relay_with_id(90, Inbound::AppleBrowse(request.clone()));
    assert_eq!(
        router.take_apple_requests(),
        [AppleRequest::Browse {
            id: 90,
            request: request.clone()
        }]
    );
    // One playlist with the same recording at positions 0 and 2: one playback identity, two occurrences.
    let row = |occurrence: &str, position: u32| {
        AppleBrowseItem::Song(AppleBrowseSongRow {
            popular: false,
            genre_names: Vec::new(),
            occurrence_key: occurrence.into(),
            position,
            track: apple("201", "Same recording"),
            availability: AppleRowAvailability::Playable,
            art_key: None,
            year: None,
            lyric: None,
        })
    };
    let items = vec![
        row("o-1", 0),
        browse_song_row(
            "o-upload",
            upload_only("i.up"),
            AppleRowAvailability::UploadOnly,
        ),
        row("o-2", 2),
    ];
    let out = router.apple_event(AppleEvent::BrowsePage {
        playlist_genre_key: None,
        id: 90,
        generation: 1,
        scope: 40,
        collection: CollectionScope {
            provider: ResourceProvider::AppleMusic,
            key: "c7".into(),
            revision: 1,
        },
        request,
        items: items.clone(),
        next_cursor: None,
        total: None,
    });
    let [
        Outbound::AppleBrowsePage {
            collection,
            items: shown,
            ..
        },
    ] = out.as_slice()
    else {
        panic!("{out:?}");
    };
    assert_eq!(collection.key, "c7");
    assert_eq!(collection.revision, 1);
    assert_eq!(
        serde_json::to_value(shown).unwrap(),
        serde_json::to_value(&items).unwrap()
    );
    // The occurrences have distinct occurrence keys and positions while sharing one playback identity.
    let AppleBrowseItem::Song(first) = &shown[0] else {
        panic!()
    };
    let AppleBrowseItem::Song(second) = &shown[2] else {
        panic!()
    };
    assert_ne!(first.occurrence_key, second.occurrence_key);
    assert_eq!((first.position, second.position), (0, 2));
    assert_eq!(first.track.identity, second.track.identity);
    // Acting on the second occurrence queues the same recording as its own occurrence, after the first.
    play_now(&mut router, first.track.clone());
    command(
        &mut router,
        Command::PlayNext {
            track: second.track.clone(),
        },
    );
    let (current, _, picks) = open(&router);
    let current = current.expect("first occurrence plays");
    assert_eq!(picks.len(), 1, "the second occurrence queued separately");
    assert_eq!(picks[0].entry.track.identity, second.track.identity);
    assert_ne!(
        current.entry.id, picks[0].entry.id,
        "distinct queue occurrences"
    );
    // Upload-only row was in the page but stays out of the allowlist.
    assert!(refused(
        &play_now(&mut router, upload_only("i.up")),
        IpcError::NotAllowed
    ));
}

#[test]
fn cross_provider_and_cross_namespace_references_are_refused_by_the_apple_adapter() {
    let (mut router, _) = router();
    browse_state(&mut router, 1, AppleBrowseEnabled::CONNECTED);
    for detail in [
        ResourceRef {
            provider: ResourceProvider::Fixture,
            namespace: ResourceNamespace::Catalog,
            kind: ResourceKind::Playlist,
            id: "d1".into(),
        },
        ResourceRef {
            provider: ResourceProvider::OnThisPc,
            namespace: ResourceNamespace::Library,
            kind: ResourceKind::Playlist,
            id: "d1".into(),
        },
    ] {
        let out = router.relay_with_id(
            91,
            Inbound::AppleBrowse(AppleBrowseRequest {
                view: AppleBrowseView::PlaylistTracks,
                detail: Some(detail),
                cursor: None,
                refresh: false,
                query: None,
            }),
        );
        assert_eq!(
            json_out(&out)[0]["payload"]["code"],
            serde_json::json!("invalidRequest"),
            "{out:?}"
        );
    }
    assert!(router.take_apple_requests().is_empty());
    // A shape-valid Apple reference reaches the worker, which owns handle scope checks.
    let apple_detail = apple_ref(ResourceNamespace::Library, ResourceKind::Playlist, "d7");
    let out = router.relay_with_id(
        92,
        Inbound::AppleBrowse(AppleBrowseRequest {
            view: AppleBrowseView::PlaylistTracks,
            detail: Some(apple_detail.clone()),
            cursor: None,
            refresh: false,
            query: None,
        }),
    );
    assert!(out.is_empty());
    assert_eq!(
        router.take_apple_requests(),
        [AppleRequest::Browse {
            id: 92,
            request: AppleBrowseRequest {
                view: AppleBrowseView::PlaylistTracks,
                detail: Some(apple_detail),
                cursor: None,
                refresh: false,
                query: None,
            },
        }]
    );
}

#[test]
fn a_track_from_two_browse_pages_stays_playable_until_every_scope_retires() {
    let request = browse_request(AppleBrowseView::LibrarySongs);
    let page_for_track =
        |scope: u64, request: &AppleBrowseRequest, track: TrackMeta| AppleEvent::BrowsePage {
            playlist_genre_key: None,
            id: 700 + scope as u32,
            generation: 1,
            scope,
            collection: CollectionScope {
                provider: ResourceProvider::AppleMusic,
                key: "c1".into(),
                revision: 1,
            },
            request: request.clone(),
            items: vec![browse_song_row(
                &format!("w1-{scope}-0"),
                track,
                AppleRowAvailability::Playable,
            )],
            next_cursor: None,
            total: None,
        };

    // The same track is admitted by two pages: retiring the latest page keeps it playable through the first.
    let (mut router, _) = router();
    browse_state(&mut router, 1, AppleBrowseEnabled::CONNECTED);
    router.relay_with_id(700, Inbound::AppleBrowse(request.clone()));
    router.take_apple_requests();
    router.apple_event(page_for_track(80, &request, apple("501", "Shared")));
    router.apple_event(page_for_track(81, &request, apple("501", "Shared")));
    assert!(
        router
            .apple_event(AppleEvent::BrowseScopeRetired {
                generation: 1,
                scope: 81,
            })
            .is_empty()
    );
    assert!(!refused(
        &play_now(&mut router, apple("501", "page meta")),
        IpcError::NotAllowed
    ));
    // Retiring the other scope removes it once no live origin remains.
    assert!(
        router
            .apple_event(AppleEvent::BrowseScopeRetired {
                generation: 1,
                scope: 80,
            })
            .is_empty()
    );
    assert!(refused(
        &play_now(&mut router, apple("501", "page meta")),
        IpcError::NotAllowed
    ));

    // A search admission keeps the track playable after its browse scope retires and across a generation change.
    let (mut router, _) = self::router();
    browse_state(&mut router, 1, AppleBrowseEnabled::CONNECTED);
    router.relay_with_id(701, Inbound::AppleBrowse(request.clone()));
    router.take_apple_requests();
    router.apple_event(page_for_track(82, &request, apple("502", "Search trusted")));
    found(&mut router, &[apple("502", "Search trusted")]);
    router.apple_event(AppleEvent::BrowseScopeRetired {
        generation: 1,
        scope: 82,
    });
    assert!(!refused(
        &play_now(&mut router, apple("502", "page meta")),
        IpcError::NotAllowed
    ));
    browse_state(&mut router, 2, AppleBrowseEnabled::CONNECTED);
    assert!(!refused(
        &play_now(&mut router, apple("502", "page meta")),
        IpcError::NotAllowed
    ));

    // A lookup admission keeps the track playable after its browse scope retires.
    let (mut router, _) = self::router();
    browse_state(&mut router, 1, AppleBrowseEnabled::CONNECTED);
    router.relay_with_id(702, Inbound::AppleBrowse(request.clone()));
    router.take_apple_requests();
    router.apple_event(page_for_track(83, &request, apple("503", "Lookup trusted")));
    router.apple_event(AppleEvent::Tracks(vec![apple("503", "Lookup trusted")]));
    router.apple_event(AppleEvent::BrowseScopeRetired {
        generation: 1,
        scope: 83,
    });
    assert!(!refused(
        &play_now(&mut router, apple("503", "page meta")),
        IpcError::NotAllowed
    ));
}
