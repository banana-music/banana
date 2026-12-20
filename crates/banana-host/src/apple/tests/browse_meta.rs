use super::*;

#[test]
fn browse_meta_forwards_only_live_library_playlist_cards_and_matching_collections() {
    let (mut router, _) = router();
    browse_state(&mut router, 1, AppleBrowseEnabled::CONNECTED);
    let request = browse_request(AppleBrowseView::LibraryPlaylists);
    let collection = CollectionScope {
        provider: ResourceProvider::AppleMusic,
        key: "c8".into(),
        revision: 3,
    };
    let items = vec![
        AppleBrowseItem::Card(AppleBrowseCard {
            reference: apple_ref(ResourceNamespace::Library, ResourceKind::Playlist, "d7"),
            title: "List".into(),
            subtitle: None,
            track_count: None,
            catalog_id: None,
            art_key: None,
            year: None,
        }),
        AppleBrowseItem::Card(AppleBrowseCard {
            reference: apple_ref(ResourceNamespace::Library, ResourceKind::Album, "d8"),
            title: "Album".into(),
            subtitle: None,
            track_count: None,
            catalog_id: None,
            art_key: None,
            year: None,
        }),
        AppleBrowseItem::Card(AppleBrowseCard {
            reference: apple_ref(ResourceNamespace::Catalog, ResourceKind::Playlist, "d9"),
            title: "Catalog List".into(),
            subtitle: None,
            track_count: None,
            catalog_id: None,
            art_key: None,
            year: None,
        }),
    ];
    let page = router.apple_event(AppleEvent::BrowsePage {
        id: 201,
        generation: 1,
        scope: 61,
        collection: collection.clone(),
        request,
        items,
        next_cursor: None,
        total: Some(1245),
    });
    let [Outbound::AppleBrowsePage { total, .. }] = page.as_slice() else {
        panic!("{page:?}");
    };
    assert_eq!(*total, Some(1245));
    let meta = |resource: &str, scope: u64| AppleEvent::BrowseMeta {
        generation: 1,
        scope,
        collection: collection.clone(),
        resource_id: resource.into(),
        track_count: 12,
    };
    let out = router.apple_event(meta("d7", 61));
    assert_eq!(
        json_out(&out),
        serde_json::json!([{
            "op": "appleBrowseMeta",
            "payload": {
                "provider": "appleMusic",
                "generation": 1,
                "collection": {"provider": "appleMusic", "key": "c8", "revision": 3},
                "resource_id": "d7",
                "track_count": 12
            }
        }])
    );
    let mut foreign = meta("d7", 61);
    if let AppleEvent::BrowseMeta { collection, .. } = &mut foreign {
        collection.revision = 4;
    }
    assert!(
        router.apple_event(foreign).is_empty(),
        "another collection revision"
    );
    assert!(router.apple_event(meta("d8", 61)).is_empty(), "album card");
    assert!(
        router.apple_event(meta("d9", 61)).is_empty(),
        "catalog playlist card"
    );
    assert!(
        router.apple_event(meta("d7", 62)).is_empty(),
        "unknown scope"
    );
    router.apple_event(AppleEvent::BrowseScopeRetired {
        generation: 1,
        scope: 61,
    });
    assert!(
        router.apple_event(meta("d7", 61)).is_empty(),
        "retired scope"
    );
}
