use super::*;

#[test]
fn browse_art_forwards_only_matching_live_scope_keys_and_retires_with_the_scope() {
    let (mut router, _) = router();
    browse_state(&mut router, 1, AppleBrowseEnabled::CONNECTED);
    let request = browse_request(AppleBrowseView::LibrarySongs);
    router.relay_with_id(200, Inbound::AppleBrowse(request.clone()));
    router.take_apple_requests();
    let key = |text: &str| AppleBrowseArtKey::new(text).unwrap();
    let items = vec![
        AppleBrowseItem::Song(AppleBrowseSongRow {
            popular: false,
            genre_names: Vec::new(),
            occurrence_key: "w1-60-0".into(),
            position: 0,
            track: apple("701", "Row"),
            availability: AppleRowAvailability::Playable,
            art_key: Some(key("b3c-0")),
            year: None,
            lyric: None,
        }),
        AppleBrowseItem::Card(AppleBrowseCard {
            reference: apple_ref(ResourceNamespace::Library, ResourceKind::Playlist, "d7"),
            title: "List".into(),
            subtitle: None,
            track_count: None,
            catalog_id: None,
            art_key: Some(key("b3c-1")),
            year: None,
            can_add: false,
            can_delete: false,
            mix_line: None,
        }),
        AppleBrowseItem::Shelf(AppleBrowseShelf {
            reference: apple_ref(ResourceNamespace::Catalog, ResourceKind::Shelf, "d8"),
            title: "Shelf".into(),
            artist: Some(Box::new(AppleBrowseCard {
                reference: apple_ref(ResourceNamespace::Catalog, ResourceKind::Artist, "d10"),
                title: "Made Up".into(),
                subtitle: None,
                track_count: None,
                catalog_id: Some("5765".into()),
                art_key: Some(key("b3c-4")),
                year: None,
                can_add: false,
                can_delete: false,
                mix_line: None,
            })),
            items: vec![
                AppleBrowseItem::Card(AppleBrowseCard {
                    reference: apple_ref(ResourceNamespace::Catalog, ResourceKind::Album, "d9"),
                    title: "Album".into(),
                    subtitle: None,
                    track_count: None,
                    catalog_id: None,
                    art_key: Some(key("b3c-2")),
                    year: None,
                    can_add: false,
                    can_delete: false,
                    mix_line: None,
                }),
                AppleBrowseItem::Song(AppleBrowseSongRow {
                    popular: false,
                    genre_names: Vec::new(),
                    occurrence_key: "w1-60-1".into(),
                    position: 1,
                    track: apple("702", "Nested row"),
                    availability: AppleRowAvailability::Playable,
                    art_key: Some(key("b3c-3")),
                    year: None,
                    lyric: None,
                }),
            ],
        }),
    ];
    let collection = CollectionScope {
        provider: ResourceProvider::AppleMusic,
        key: "c7".into(),
        revision: 2,
    };
    let out = router.apple_event(AppleEvent::BrowsePage {
        playlist_genre_key: None,
        id: 200,
        generation: 1,
        scope: 60,
        collection: collection.clone(),
        request: request.clone(),
        items,
        next_cursor: Some("k1".into()),
        total: None,
    });
    let [Outbound::AppleBrowsePage { items: shown, .. }] = out.as_slice() else {
        panic!("{out:?}");
    };
    // Every page item keeps its typed art key, nested shelf items included.
    let AppleBrowseItem::Song(row) = &shown[0] else {
        panic!()
    };
    assert_eq!(
        row.art_key.as_ref().map(AppleBrowseArtKey::as_str),
        Some("b3c-0")
    );
    let AppleBrowseItem::Card(card) = &shown[1] else {
        panic!()
    };
    assert_eq!(
        card.art_key.as_ref().map(AppleBrowseArtKey::as_str),
        Some("b3c-1")
    );
    let AppleBrowseItem::Shelf(shelf) = &shown[2] else {
        panic!()
    };
    let AppleBrowseItem::Card(nested_card) = &shelf.items[0] else {
        panic!()
    };
    assert_eq!(
        nested_card.art_key.as_ref().map(AppleBrowseArtKey::as_str),
        Some("b3c-2")
    );
    let AppleBrowseItem::Song(nested_row) = &shelf.items[1] else {
        panic!()
    };
    assert_eq!(
        nested_row.art_key.as_ref().map(AppleBrowseArtKey::as_str),
        Some("b3c-3")
    );

    let art = |router: &mut Router,
               generation: u64,
               collection: CollectionScope,
               scope: u64,
               art_key: &str,
               resource_id: &str,
               path: &str| {
        tell_cover(
            router,
            Some(scope),
            banana_ipc::ArtPage::Browse {
                generation,
                collection,
            },
            banana_ipc::ArtSlot::Item {
                key: AppleBrowseArtKey::new(art_key).unwrap(),
                id: resource_id.to_owned(),
            },
            path,
        )
    };
    let path = "/art/0123456789abcdef0123456789abcdef.jpg";
    // Exact wire payload for a matching row cover.
    let out = art(
        &mut router,
        1,
        collection.clone(),
        60,
        "b3c-0",
        "w1-60-0",
        path,
    );
    assert_eq!(
        json_out(&out),
        serde_json::json!([{
            "op": "appleArtPage",
            "payload": {
                "generation": 1,
                "page": {
                    "kind": "browse",
                    "generation": 1,
                    "collection": {"provider": "appleMusic", "key": "c7", "revision": 2}
                },
                "items": [{
                    "slot": {"kind": "item", "key": "b3c-0", "id": "w1-60-0"},
                    "art": {"token": "01".repeat(16), "revision": 1, "state": "ready", "artUrl": path}
                }]
            }
        }])
    );
    // A card, a nested card, a nested row and a shelf's artist each forward for their own key and resource id.
    for (art_key, resource_id) in [
        ("b3c-1", "d7"),
        ("b3c-2", "d9"),
        ("b3c-3", "w1-60-1"),
        ("b3c-4", "d10"),
    ] {
        let out = art(
            &mut router,
            1,
            collection.clone(),
            60,
            art_key,
            resource_id,
            path,
        );
        assert_eq!(
            json_out(&out)[0]["payload"]["items"][0]["slot"],
            serde_json::json!({"kind": "item", "key": art_key, "id": resource_id}),
            "{out:?}"
        );
    }
    // Matching errors, another scope, wrong key or resource, a wrong provider and bad paths all drop.
    let wrong_collection = |change: &str| {
        let mut changed = collection.clone();
        match change {
            "key" => changed.key = "c8".into(),
            "revision" => changed.revision = 99,
            "provider" => changed.provider = ResourceProvider::Fixture,
            _ => unreachable!(),
        }
        changed
    };
    for (generation, changed, scope, art_key, resource_id, bad_path) in [
        (2, collection.clone(), 60, "b3c-0", "w1-60-0", path),
        (1, wrong_collection("key"), 60, "b3c-0", "w1-60-0", path),
        (
            1,
            wrong_collection("revision"),
            60,
            "b3c-0",
            "w1-60-0",
            path,
        ),
        (
            1,
            wrong_collection("provider"),
            60,
            "b3c-0",
            "w1-60-0",
            path,
        ),
        (1, collection.clone(), 61, "b3c-0", "w1-60-0", path),
        (1, collection.clone(), 60, "b3c-9", "w1-60-0", path),
        (1, collection.clone(), 60, "b3c-0", "d7", path),
        (1, collection.clone(), 60, "b3c-1", "d99", path),
        (
            1,
            collection.clone(),
            60,
            "b3c-0",
            "w1-60-0",
            "https://is1-ssl.mzstatic.com/image/a.jpg",
        ),
        (
            1,
            collection.clone(),
            60,
            "b3c-0",
            "w1-60-0",
            "banana://localhost/art/0123456789abcdef0123456789abcdef.jpg",
        ),
        (
            1,
            collection.clone(),
            60,
            "b3c-0",
            "w1-60-0",
            "/art/0123456789abcdef0123456789abcdef.gif",
        ),
    ] {
        assert!(
            art(
                &mut router,
                generation,
                changed,
                scope,
                art_key,
                resource_id,
                bad_path
            )
            .is_empty(),
            "{generation} {scope} {art_key} {resource_id} {bad_path}"
        );
    }
    // The binding stays live while the scope lives, so a cached page re-served after store eviction may use a new path.
    let other = "/art/ffffffffffffffffffffffffffffffff.png";
    let out = art(&mut router, 1, collection.clone(), 60, "b3c-2", "d9", other);
    assert_eq!(
        json_out(&out)[0]["payload"]["items"][0]["art"]["artUrl"],
        other
    );

    // Retiring the scope drops every binding it owned.
    assert!(
        router
            .apple_event(AppleEvent::BrowseScopeRetired {
                generation: 1,
                scope: 60
            })
            .is_empty()
    );
    assert!(
        art(
            &mut router,
            1,
            collection.clone(),
            60,
            "b3c-0",
            "w1-60-0",
            path
        )
        .is_empty()
    );
    assert!(art(&mut router, 1, collection.clone(), 60, "b3c-2", "d9", path).is_empty());

    // A refreshed page gets a new revision and scope; its binding works until an account generation change clears it.
    router.relay_with_id(201, Inbound::AppleBrowse(request.clone()));
    router.take_apple_requests();
    let refreshed = CollectionScope {
        revision: 3,
        ..collection.clone()
    };
    let refreshed_items = vec![AppleBrowseItem::Song(AppleBrowseSongRow {
        popular: false,
        genre_names: Vec::new(),
        occurrence_key: "w1-61-0".into(),
        position: 0,
        track: apple("703", "Refreshed"),
        availability: AppleRowAvailability::Playable,
        art_key: Some(key("b3d-0")),
        year: None,
        lyric: None,
    })];
    router.apple_event(AppleEvent::BrowsePage {
        playlist_genre_key: None,
        id: 201,
        generation: 1,
        scope: 61,
        collection: refreshed.clone(),
        request: request.clone(),
        items: refreshed_items,
        next_cursor: None,
        total: None,
    });
    assert_eq!(
        art(
            &mut router,
            1,
            refreshed.clone(),
            61,
            "b3d-0",
            "w1-61-0",
            path
        )
        .len(),
        1
    );
    browse_state(&mut router, 2, AppleBrowseEnabled::CONNECTED);
    assert!(
        art(
            &mut router,
            2,
            refreshed.clone(),
            61,
            "b3d-0",
            "w1-61-0",
            path
        )
        .is_empty(),
        "an account generation change drops every binding"
    );
}

#[test]
fn browse_art_binds_only_items_that_survive_frame_fitting() {
    let (mut router, _) = router();
    browse_state(&mut router, 1, AppleBrowseEnabled::CONNECTED);
    let request = browse_request(AppleBrowseView::Recommendations);
    router.relay_with_id(90, Inbound::AppleBrowse(request.clone()));
    router.take_apple_requests();
    let quotes = "\"".repeat(banana_ipc::MAX_APPLE_CARD_TEXT_BYTES);
    let mut expected = HashMap::new();
    let mut items = Vec::new();
    for shelf in 0..4u32 {
        let mut nested = Vec::new();
        for card in 0..9u32 {
            let key = AppleBrowseArtKey::new(format!("b15-{shelf}-{card}")).unwrap();
            let handle = format!("d{shelf}{card}");
            expected.insert(key.clone(), handle.clone());
            nested.push(AppleBrowseItem::Card(AppleBrowseCard {
                reference: apple_ref(ResourceNamespace::Catalog, ResourceKind::Album, &handle),
                title: quotes.clone(),
                subtitle: Some(quotes.clone()),
                track_count: Some(10),
                catalog_id: None,
                art_key: Some(key),
                year: None,
                can_add: false,
                can_delete: false,
                mix_line: None,
            }));
        }
        items.push(AppleBrowseItem::Shelf(AppleBrowseShelf {
            reference: apple_ref(
                ResourceNamespace::Catalog,
                ResourceKind::Shelf,
                &format!("ds{shelf}"),
            ),
            title: quotes.clone(),
            artist: None,
            items: nested,
        }));
    }
    let out = router.apple_event(AppleEvent::BrowsePage {
        playlist_genre_key: None,
        id: 90,
        generation: 1,
        scope: 15,
        collection: browse_collection(1),
        request,
        items,
        next_cursor: None,
        total: None,
    });
    let [Outbound::AppleBrowsePage { items: emitted, .. }] = out.as_slice() else {
        panic!("{out:?}");
    };
    let emitted_keys: Vec<AppleBrowseArtKey> = emitted
        .iter()
        .flat_map(|item| match item {
            AppleBrowseItem::Shelf(shelf) => shelf
                .items
                .iter()
                .filter_map(|nested| match nested {
                    AppleBrowseItem::Card(card) => card.art_key.clone(),
                    _ => None,
                })
                .collect::<Vec<_>>(),
            _ => Vec::new(),
        })
        .collect();
    let trimmed: Vec<AppleBrowseArtKey> = expected
        .keys()
        .filter(|key| !emitted_keys.contains(key))
        .cloned()
        .collect();
    assert!(
        !trimmed.is_empty(),
        "the quote-heavy page must be trimmed to prove the binding rule"
    );
    let bindings = &router.apple.browse_art[&15].keys;
    assert_eq!(bindings.len(), emitted_keys.len());
    for key in &emitted_keys {
        assert_eq!(bindings.get(key), expected.get(key));
    }
    for key in &trimmed {
        assert!(!bindings.contains_key(key));
    }
    let path = "/art/0123456789abcdef0123456789abcdef.jpg";
    let mut art = |key: AppleBrowseArtKey, resource_id: String| {
        let page = banana_ipc::ArtPage::Browse {
            generation: 1,
            collection: browse_collection(1),
        };
        let slot = banana_ipc::ArtSlot::Item {
            key,
            id: resource_id,
        };
        tell_cover(&mut router, Some(15), page, slot, path)
    };
    let kept = emitted_keys[0].clone();
    let routed = art(kept.clone(), expected.get(&kept).unwrap().clone());
    assert_eq!(
        json_out(&routed)[0]["payload"]["items"][0]["slot"]["key"],
        serde_json::json!(kept.as_str())
    );
    let dropped = trimmed[0].clone();
    assert!(art(dropped.clone(), expected.get(&dropped).unwrap().clone()).is_empty());
}
