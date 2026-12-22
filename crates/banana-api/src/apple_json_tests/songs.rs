use super::*;

// ---------- good shapes ----------

#[test]
fn search_response_becomes_catalog_tracks() {
    let list = parse_search_songs(&search(vec![song("1001", "First"), song("1002", "Second")]))
        .expect("parses");
    assert_eq!(list.songs.len(), 2);
    assert_eq!((list.unplayable, list.malformed), (0, 0));
    let first = &list.songs[0].track;
    assert_eq!(
        first.identity,
        TrackIdentity::Catalog(CatalogId::new("1001").expect("id"))
    );
    assert_eq!(first.library_id, None);
    assert_eq!(first.title.as_str(), "First");
    assert_eq!(first.artist.as_str(), "Test Artist");
    assert_eq!(first.album.as_ref().map(|a| a.as_str()), Some("Test Album"));
    assert_eq!(first.duration_ms, Some(215_000));
    assert_eq!(list.songs[1].track.title.as_str(), "Second");
    assert_eq!(list.next_offset, Some(25));
}

#[test]
fn songs_by_id_response_parses_one_and_many() {
    assert_eq!(only(vec![song("77", "Solo")]).songs.len(), 1);
    assert_eq!(
        only(vec![song("1", "A"), song("2", "B"), song("3", "C")])
            .songs
            .len(),
        3
    );
    assert!(
        only(vec![]).songs.is_empty(),
        "a song missing from the storefront is an empty list"
    );
}

#[test]
fn a_search_without_songs_is_an_empty_list() {
    let list = parse_search_songs(&json!({"results": {}})).expect("parses");
    assert!(list.songs.is_empty() && list.next_offset.is_none());
}

#[test]
fn storefront_response_yields_the_two_letter_code() {
    let ok = json!({"data": [{"id": "gb", "type": "storefronts", "href": "/v1/storefronts/gb",
        "attributes": {"defaultLanguageTag": "en-GB", "name": "United Kingdom", "supportedLanguageTags": ["en-GB"]}}]});
    assert_eq!(parse_storefront(&ok).expect("parses").as_str(), "gb");
}

#[test]
fn optional_attributes_may_be_absent_or_null() {
    let no_album = only(vec![song_changed("albumName", None)]);
    assert_eq!(no_album.songs[0].track.album, None);
    let null_duration = only(vec![song_changed("durationInMillis", Some(Value::Null))]);
    assert_eq!(null_duration.songs[0].track.duration_ms, None);
    let no_art = only(vec![song_changed("artwork", None)]);
    assert_eq!(no_art.songs.len(), 1);
    assert_eq!(no_art.songs[0].artwork, None);
    let blank_album = only(vec![song_changed("albumName", Some(json!("   ")))]);
    assert_eq!(
        blank_album.songs[0].track.album, None,
        "an album that sanitises to nothing is no album"
    );
}

#[test]
fn unknown_fields_are_ignored() {
    let mut item = song("5", "Plain");
    item["extra"] = json!({"anything": [1, 2, 3]});
    item["attributes"]["somethingNew"] = json!(true);
    assert_eq!(only(vec![item]).songs.len(), 1);
}

#[test]
fn the_identity_is_always_the_catalog_id_that_plays() {
    let list = only(vec![song("12345", "X")]);
    match &list.songs[0].track.identity {
        TrackIdentity::Catalog(id) => assert_eq!(id.as_str(), "12345"),
        other => panic!("not a catalog identity: {other:?}"),
    }
}

// ---------- playParams ----------

#[test]
fn an_item_without_play_params_is_unplayable_and_never_a_track() {
    for missing in [None, Some(Value::Null)] {
        let list = only(vec![
            song_changed("playParams", missing),
            song("2", "Playable"),
        ]);
        assert_eq!(list.songs.len(), 1);
        assert_eq!(list.songs[0].track.title.as_str(), "Playable");
        assert_eq!((list.unplayable, list.malformed), (1, 0));
        assert_eq!(list.unplayable_ids, ["100"]);
    }
}

#[test]
fn bad_play_params_make_the_item_malformed() {
    let bad = [
        json!("100"),
        json!(["100"]),
        json!(7),
        json!({}),
        json!({"kind": "song"}),
        json!({"id": 100, "kind": "song"}),
        json!({"id": "999", "kind": "song"}),
        json!({"id": "100", "kind": "musicVideo"}),
        json!({"id": "100", "kind": 3}),
        json!({"id": "100", "kind": "song", "isLibrary": true}),
        json!({"id": "100", "kind": "song", "isLibrary": "no"}),
    ];
    for params in bad {
        let list = only(vec![song_changed("playParams", Some(params.clone()))]);
        assert!(list.songs.is_empty(), "accepted {params}");
        assert_eq!((list.unplayable, list.malformed), (0, 1), "{params}");
    }
}

#[test]
fn play_params_with_extra_apple_fields_are_fine() {
    let params = json!({"id": "100", "kind": "song", "isLibrary": false, "reporting": true, "catalogId": "100"});
    assert_eq!(
        only(vec![song_changed("playParams", Some(params))])
            .songs
            .len(),
        1
    );
}

// ---------- bad shapes ----------

#[test]
fn a_response_that_is_not_an_object_is_refused() {
    for root in [json!([]), json!("x"), json!(null), json!(3), json!(true)] {
        assert_eq!(
            parse_search_songs(&root),
            Err(AppleJsonError::NotAnObject),
            "{root}"
        );
        assert_eq!(
            parse_songs(&root),
            Err(AppleJsonError::NotAnObject),
            "{root}"
        );
        assert_eq!(
            parse_storefront(&root),
            Err(AppleJsonError::NotAnObject),
            "{root}"
        );
    }
}

// ---------- the album of a song ----------

#[test]
fn a_song_names_its_catalog_album_only_when_apple_does() {
    let song = |relationships: serde_json::Value| {
        let list = parse_songs(&json!({"data": [{
            "type": "songs", "id": "100",
            "attributes": {"name": "Song", "artistName": "Artist", "durationInMillis": 1000,
                "playParams": {"id": "100", "kind": "song"}},
            "relationships": relationships
        }]}))
        .unwrap();
        list.songs[0]
            .album_id
            .as_ref()
            .map(|id| id.as_str().to_owned())
    };
    let named = json!({"albums": {"data": [{"id": "1613600183", "type": "albums"}]}});
    assert_eq!(song(named).as_deref(), Some("1613600183"));
    for none in [
        json!({}),
        json!({"albums": {"data": []}}),
        json!({"albums": {"data": [{"id": "l.abc", "type": "library-albums"}]}}),
        json!({"albums": {"data": [{"id": "not a number", "type": "albums"}]}}),
    ] {
        assert_eq!(song(none.clone()), None, "{none}");
    }
}
