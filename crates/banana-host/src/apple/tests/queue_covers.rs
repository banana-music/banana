use super::*;

#[test]
fn the_worker_hears_the_queue_on_every_change_whichever_way_a_song_got_there() {
    use crate::QueueArtPlace::{Current, Later, Next};
    let (mut router, _) = router();
    router.sync_queue_art();
    assert!(
        router.take_apple_requests().is_empty(),
        "an empty queue says nothing"
    );
    // A search pick, then songs of a mix, of an artist play and added by hand.
    let picked = apple("1", "Pick");
    found(&mut router, std::slice::from_ref(&picked));
    play_now(&mut router, picked);
    let (account, rows) = queue_request(&mut router).expect("told");
    assert_eq!(ids(&rows), ["1"]);
    assert_eq!(rows[0].2, Current);
    let mix: Vec<TrackMeta> = (2..=30).map(|n| apple(&n.to_string(), "Mix")).collect();
    for chunk in mix.chunks(MAX_APPLE_RESULTS) {
        search_results(&mut router, 2, chunk.to_vec());
    }
    for track in &mix {
        command(
            &mut router,
            Command::AddToEnd {
                track: track.clone(),
            },
        );
    }
    command(&mut router, Command::PlayNext { track: local(1) });
    let (_, rows) = queue_request(&mut router).expect("told");
    assert_eq!(rows.len(), 30, "a local song has no Apple cover");
    // The local song takes the first of the 25 places.
    assert_eq!(rows.iter().filter(|row| row.2 == Next).count(), 24);
    assert_eq!(rows.iter().filter(|row| row.2 == Later).count(), 5);
    assert!(
        queue_request(&mut router).is_none(),
        "an unchanged queue is not sent again"
    );
    // A duplicate is its own entry.
    command(
        &mut router,
        Command::PlayNext {
            track: mix[0].clone(),
        },
    );
    let (_, rows) = queue_request(&mut router).expect("told");
    assert_eq!(ids(&rows)[..3], ["1", "2", "2"]);
    assert_ne!(rows[1].0, rows[2].0);
    // Skip, Previous and a new order.
    command(&mut router, Command::Next);
    let (_, rows) = queue_request(&mut router).expect("told");
    assert_eq!((rows[0].1.as_str(), rows[0].2), ("2", Current));
    command(&mut router, Command::Previous);
    let (_, rows) = queue_request(&mut router).expect("told");
    assert_eq!((rows[0].1.as_str(), rows[0].2), ("1", Current));
    let (last, before) = (rows[rows.len() - 1].0, rows[rows.len() - 3].0);
    command(
        &mut router,
        Command::MoveTo {
            entry: last,
            before: Some(before),
        },
    );
    let (same, moved) = queue_request(&mut router).expect("told");
    assert_eq!(moved[moved.len() - 3].0, last);
    assert_eq!(same, account);
}

#[test]
fn a_queue_cover_outlives_the_page_it_came_from_and_only_changes_are_told() {
    use banana_ipc::ArtStatus::{Ready, Registered, Requested};
    const P: &str = "/art/0123456789abcdef0123456789abcdef.jpg";
    let (mut router, _) = router();
    router.apple_event(AppleEvent::BrowseState {
        generation: 1,
        enabled: AppleBrowseEnabled::CONNECTED,
    });
    let song = apple("1", "Page song");
    router.allow_apple_browse_tracks(4, [song.clone()]);
    play_now(&mut router, song);
    let (account, rows) = queue_request(&mut router).expect("told");
    let item = |art| banana_ipc::QueueArtBinding {
        entry: rows[0].0,
        art,
    };
    // The page it was queued from goes; the queue entry still gets its cover.
    router.apple_event(AppleEvent::BrowseScopeRetired {
        generation: 1,
        scope: 4,
    });
    let tell = |router: &mut Router, art| {
        router.apple_event(AppleEvent::QueueArt {
            account,
            items: vec![item(art)],
        })
    };
    let out = tell(&mut router, art(1, Ready, Some(P)));
    let [
        Outbound::AppleArtBindings {
            reset: false,
            items,
            ..
        },
    ] = &out[..]
    else {
        panic!("{out:?}");
    };
    assert_eq!(items[0].art.art_url.as_deref(), Some(P));
    assert!(tell(&mut router, art(1, Ready, Some(P))).is_empty());
    // Never an address, and no path without the picture.
    let out = tell(
        &mut router,
        art(
            1,
            Ready,
            Some("https://is1-ssl.mzstatic.com/a/300x300bb.jpg"),
        ),
    );
    assert!(
        matches!(&out[..], [Outbound::AppleArtBindings { items, .. }]
        if items[0].art.art_url.is_none() && items[0].art.state == Registered)
    );
    let out = router.apple_event(AppleEvent::ArtState {
        account,
        records: vec![art(1, Requested, Some(P))],
    });
    assert!(matches!(&out[..], [Outbound::AppleArtState { items, .. }]
        if items[0].art_url.is_none()));
    router.apple_event(AppleEvent::ArtState {
        account,
        records: vec![art(1, Ready, Some(P))],
    });
    // A page that starts or comes back is told everything as it stands now.
    for message in [Inbound::Activate, Inbound::RequestSettings] {
        let out = router.relay(message);
        assert!(
            out.iter().any(|message| matches!(message,
                Outbound::AppleArtBindings { reset: true, items, .. }
                    if items[0].art.art_url.as_deref() == Some(P))),
            "{out:?}"
        );
    }
    // An entry that is not in the queue gets nothing.
    let out = router.apple_event(AppleEvent::QueueArt {
        account,
        items: vec![banana_ipc::QueueArtBinding {
            entry: EntryId::from_raw(999),
            art: art(2, Ready, Some(P)),
        }],
    });
    assert!(out.is_empty());
}

/// The player's own picture can be missing or fail to download, while the page draws the one of the queue.
#[test]
fn the_card_shows_the_queue_s_cover_when_the_player_brought_none() {
    use banana_ipc::ArtStatus::{Ready, Requested};
    const QUEUE: &str = "/art/0123456789abcdef0123456789abcdef.jpg";
    const PLAYER: &str = "/art/fedcba9876543210fedcba9876543210.jpg";
    let (mut router, _) = router();
    let songs = [apple("1", "One"), apple("2", "Two")];
    found(&mut router, &songs);
    let [first, second] = songs;
    play_now(&mut router, first);
    command(&mut router, Command::AddToEnd { track: second });
    let (account, rows) = queue_request(&mut router).expect("told");
    let shown = |router: &Router| match router.current_with_art() {
        QueueSnapshot::Open {
            current: Some(view),
            ..
        } => view.art_url,
        other => panic!("{other:?}"),
    };
    let binding = |row: usize, art| banana_ipc::QueueArtBinding {
        entry: rows[row].0,
        art,
    };
    router.apple_event(AppleEvent::QueueArt {
        account,
        items: vec![
            binding(0, art(1, Requested, None)),
            binding(1, art(2, Ready, Some(PLAYER))),
        ],
    });
    assert_eq!(shown(&router), None, "never the cover of another song");
    router.apple_event(AppleEvent::ArtState {
        account,
        records: vec![art(1, Ready, Some(QUEUE))],
    });
    assert_eq!(shown(&router).as_deref(), Some(QUEUE));
    router.apple_event(AppleEvent::Art {
        entry: rows[0].0,
        path: PLAYER.into(),
    });
    assert_eq!(
        shown(&router).as_deref(),
        Some(PLAYER),
        "the player's first"
    );
}

#[test]
fn a_sign_out_drops_every_cover_answer_still_on_its_way() {
    use banana_ipc::ArtStatus::Ready;
    const P: &str = "/art/0123456789abcdef0123456789abcdef.jpg";
    let (mut router, _) = router();
    router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(None)));
    let song = apple("1", "Song");
    found(&mut router, std::slice::from_ref(&song));
    play_now(&mut router, song);
    let (account, rows) = queue_request(&mut router).expect("told");
    let late = || AppleEvent::QueueArt {
        account,
        items: vec![banana_ipc::QueueArtBinding {
            entry: rows[0].0,
            art: art(1, Ready, Some(P)),
        }],
    };
    assert_eq!(router.apple_event(late()).len(), 1);
    let out = router.relay(Inbound::AppleSignOut);
    assert!(
        out.iter().any(|message| matches!(message,
            Outbound::AppleArtBindings { generation, reset: true, items }
                if items.is_empty() && *generation != account)),
        "the page forgets its covers: {out:?}"
    );
    assert!(router.apple_event(late()).is_empty());
    let state = AppleEvent::ArtState {
        account,
        records: vec![art(1, Ready, Some(P))],
    };
    assert!(router.apple_event(state).is_empty());
    // The old page's demand and reports go nowhere either.
    let token = banana_ipc::ArtTokenText::from_bytes([1; 16]);
    for generation in [account, account + 1] {
        router.take_apple_requests();
        router.relay(Inbound::AppleArtMiss(banana_ipc::AppleArtMiss {
            generation,
            token: token.clone(),
            revision: 1,
            art_url: P.into(),
        }));
        router.relay(Inbound::AppleArtDemand(banana_ipc::AppleArtDemand {
            generation,
            subscription: 1,
            sequence: 1,
            add: Vec::new(),
            remove: vec![token.clone()],
        }));
        let passed = router.take_apple_requests().len();
        assert_eq!(passed, if generation == account { 0 } else { 2 });
    }
    // The next sign-in hears the queue again, with the new account number.
    router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(None)));
    let (next, rows) = queue_request(&mut router).expect("told");
    assert_eq!(next, account + 1);
    assert!(rows.is_empty());
}

#[test]
fn page_covers_go_only_to_items_of_a_page_the_host_still_holds() {
    use banana_ipc::ArtStatus::Ready;
    use banana_ipc::{ArtPage, ArtSlot, PageArtBinding};
    const P: &str = "/art/0123456789abcdef0123456789abcdef.jpg";
    let (mut router, _) = router();
    browse_state(&mut router, 1, AppleBrowseEnabled::CONNECTED);
    let request = browse_request(AppleBrowseView::LibrarySongs);
    router.relay_with_id(200, Inbound::AppleBrowse(request.clone()));
    router.take_apple_requests();
    let collection = CollectionScope {
        provider: ResourceProvider::AppleMusic,
        key: "c7".into(),
        revision: 2,
    };
    router.apple_event(AppleEvent::BrowsePage {
        playlist_genre_key: None,
        id: 200,
        generation: 1,
        scope: 60,
        collection: collection.clone(),
        request,
        items: vec![AppleBrowseItem::Song(AppleBrowseSongRow {
            popular: false,
            genre_names: Vec::new(),
            occurrence_key: "w1-60-0".into(),
            position: 0,
            track: apple("701", "Row"),
            availability: AppleRowAvailability::Playable,
            art_key: AppleBrowseArtKey::new("b3c-0"),
            year: None,
            lyric: None,
        })],
        next_cursor: None,
        total: None,
    });
    let item = |key: &str, id: &str| ArtSlot::Item {
        key: AppleBrowseArtKey::new(key).unwrap(),
        id: id.into(),
    };
    let tell = |router: &mut Router, account, scope, page: &ArtPage, slots: Vec<ArtSlot>| {
        let items = slots
            .into_iter()
            .map(|slot| PageArtBinding {
                slot,
                art: art(1, Ready, Some(P)),
            })
            .collect();
        router.apple_event(AppleEvent::PageArt {
            account,
            scope,
            page: page.clone(),
            items,
        })
    };
    let page = ArtPage::Browse {
        generation: 1,
        collection: collection.clone(),
    };
    let good = item("b3c-0", "w1-60-0");
    // Only the item the page named is passed on, and the same page may be told again.
    for _ in 0..2 {
        let out = tell(
            &mut router,
            1,
            Some(60),
            &page,
            vec![
                good.clone(),
                item("b3c-1", "w1-60-0"),
                item("b3c-0", "w1-60-1"),
            ],
        );
        assert!(
            matches!(&out[..], [Outbound::AppleArtPage { generation: 1, items, .. }]
                if items.len() == 1 && items[0].slot == good),
            "{out:?}"
        );
    }
    let old = ArtPage::Browse {
        generation: 1,
        collection: CollectionScope {
            revision: 1,
            ..collection
        },
    };
    for (account, scope, page) in [
        (2, Some(60), &page),
        (1, Some(61), &page),
        (1, None, &page),
        (1, Some(60), &old),
    ] {
        assert!(tell(&mut router, account, scope, page, vec![good.clone()]).is_empty());
    }
    // A search answer names its songs by id, and nothing else.
    search_results(&mut router, 9, vec![apple("10", "Found")]);
    let song = |role, id: &str| ArtSlot::Picture {
        role,
        id: CatalogId::new(id).unwrap(),
    };
    let search = ArtPage::Search { query: 9 };
    let slots = vec![
        song(ArtistArtKind::Song, "10"),
        song(ArtistArtKind::Song, "11"),
        song(ArtistArtKind::Album, "10"),
    ];
    let out = tell(&mut router, 1, None, &search, slots.clone());
    assert!(
        matches!(&out[..], [Outbound::AppleArtPage { items, .. }] if items.len() == 1),
        "{out:?}"
    );
    assert!(
        tell(
            &mut router,
            1,
            None,
            &ArtPage::Search { query: 8 },
            slots.clone()
        )
        .is_empty()
    );
    assert!(tell(&mut router, 1, None, &ArtPage::Artist { request: 9 }, slots).is_empty());
    // The page goes: so do its covers.
    router.apple_event(AppleEvent::BrowseScopeRetired {
        generation: 1,
        scope: 60,
    });
    assert!(tell(&mut router, 1, Some(60), &page, vec![good]).is_empty());
}

#[test]
fn many_queue_covers_go_out_in_bounded_messages() {
    use banana_ipc::ArtStatus::Registered;
    let (mut router, _) = router();
    let songs: Vec<TrackMeta> = (1..=150).map(|n| apple(&n.to_string(), "S")).collect();
    for (n, chunk) in songs.chunks(MAX_APPLE_RESULTS).enumerate() {
        search_results(&mut router, n as u32, chunk.to_vec());
    }
    for song in &songs {
        command(
            &mut router,
            Command::AddToEnd {
                track: song.clone(),
            },
        );
    }
    let (account, rows) = queue_request(&mut router).expect("told");
    assert_eq!(rows.len(), 150);
    let items = rows
        .iter()
        .enumerate()
        .map(|(n, row)| banana_ipc::QueueArtBinding {
            entry: row.0,
            art: art(n as u8, Registered, None),
        })
        .collect();
    let out = router.apple_event(AppleEvent::QueueArt { account, items });
    let sizes: Vec<usize> = out
        .iter()
        .map(|message| match message {
            Outbound::AppleArtBindings { items, .. } => items.len(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(sizes, [64, 64, 22]);
}
