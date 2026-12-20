use super::*;

#[test]
fn browse_ids_language_tags_and_limits_are_strict() {
    assert_eq!(RECOMMENDATIONS_LIMIT, 2);
    assert_eq!(RECOMMENDATION_CONTENTS_LIMIT, 10);
    assert_eq!(RECENT_PLAYED_LIMIT, 10);
    assert_eq!(
        (RECENT_TRACKS_DEFAULT_LIMIT, RECENT_TRACKS_MAX_LIMIT),
        (10, 30)
    );
    assert_eq!(HEAVY_ROTATION_LIMIT, 8);
    assert_eq!(RECENTLY_ADDED_LIMIT, 25);
    assert_eq!(LIBRARY_SONGS_LIMIT, 25);
    assert_eq!(LIBRARY_ALBUMS_LIMIT, 25);
    assert_eq!(LIBRARY_ARTISTS_LIMIT, 25);
    assert_eq!(LIBRARY_PLAYLISTS_LIMIT, 25);
    assert_eq!((TRACKS_DEFAULT_LIMIT, TRACKS_MAX_LIMIT), (25, 100));
    assert_eq!(GENRES_LIMIT, 20);
    assert_eq!((CHARTS_DEFAULT_LIMIT, CHARTS_MAX_LIMIT), (10, 200));
    assert_eq!(MAX_CHART_ITEMS, 200);
    assert!(is_apple_resource_id("i.AbC123"));
    assert!(is_apple_resource_id("pl.u-123_abc"));
    assert!(is_apple_resource_id(&"a".repeat(128)));
    for bad in [
        "", " ", ".", "..", "a..b", "a/b", "a?b", "a b", "a#b", "a\nb", "é", "._-", "---",
    ] {
        assert!(!is_apple_resource_id(bad), "{bad:?}");
    }
    assert!(!is_apple_resource_id(&"a".repeat(129)));
    for ok in ["en", "pt-BR", "zh-Hans-CN", "es-419"] {
        assert!(is_language_tag(ok), "{ok}");
    }
    for bad in [
        "EN",
        "e",
        "en_US",
        "en-",
        "pt-BR-",
        "en--US",
        "en-123456789",
        "en US",
        "en-US!",
        "",
    ] {
        assert!(!is_language_tag(bad), "{bad:?}");
    }
    assert!(!is_language_tag(&"a".repeat(36)));
    assert_eq!(MAX_BROWSE_OFFSET, 1_000_000_000);
}

#[test]
fn browse_pages_are_bounded_clean_text_and_drop_bad_optionals_per_item() {
    // 101 items is over the mix cap, 100 is accepted.
    let many = |n: usize| {
        (0..n)
            .map(|i| catalog_album_item(&format!("alb.{}", 1000 + i), "Album"))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        parse_recent_played(&browse_page(many(100), None), 10, 0, None)
            .expect("parses")
            .items
            .len(),
        100
    );
    assert_eq!(
        parse_recent_played(&browse_page(many(101), None), 10, 0, None),
        Err(AppleJsonError::TooManyItems)
    );
    // Hostile text in a title is cleaned; oversized text rejects only that item.
    let mut hostile_album = catalog_album_item("alb.hostile", "Ti\u{202e}tle\u{0}");
    hostile_album["attributes"]["artistName"] = json!("Ar\u{7}tist\u{2028}");
    let mut long_title = catalog_album_item("alb.long", "ok");
    long_title["attributes"]["name"] = json!("x".repeat(MAX_TEXT_INPUT_BYTES + 1));
    let mut bad_art = catalog_album_item("alb.badart", "Bad Art");
    bad_art["attributes"]["artwork"] = json!({"url": "https://evil.example/a.jpg"});
    let mut null_opt = catalog_album_item("alb.null", "Null Options");
    null_opt["attributes"]["artistName"] = Value::Null;
    null_opt["attributes"]["trackCount"] = Value::Null;
    null_opt["attributes"]["artwork"] = Value::Null;
    let mut wrong_opt = catalog_album_item("alb.badopt", "Bad Option");
    wrong_opt["attributes"]["trackCount"] = json!("12");
    let fixture = browse_page(
        vec![
            hostile_album,
            long_title,
            bad_art,
            null_opt,
            wrong_opt,
            json!({"id": "alb.badtype", "type": "albums", "attributes": []}),
            json!({"type": "albums", "attributes": {"name": "No Id"}}),
            json!({"id": "alb.extra", "type": "albums", "extra": 1, "attributes": {"name": "Extra", "unknown": {"a": [1, 2]}}}),
            json!(7),
            json!(null),
        ],
        None,
    );
    let page = parse_recent_played(&fixture, 10, 0, None).expect("parses");
    assert_eq!(page.items.len(), 4);
    assert_eq!(page.malformed, 6);
    assert_eq!(page.unsupported, 0);
    match &page.items[0] {
        BrowseItem::Album(a) => {
            assert_eq!(a.title.as_str(), "Title");
            assert_eq!(a.artist.as_ref().map(|t| t.as_str()), Some("Artist"));
        }
        other => panic!("{other:?}"),
    }
    match &page.items[1] {
        BrowseItem::Album(a) => assert_eq!(a.artwork, None, "invalid art is dropped, not the item"),
        other => panic!("{other:?}"),
    }
    match &page.items[2] {
        BrowseItem::Album(a) => assert_eq!(
            (a.artist.is_none(), a.track_count, a.artwork.is_none()),
            (true, None, true)
        ),
        other => panic!("{other:?}"),
    }
    assert!(matches!(&page.items[3], BrowseItem::Album(a) if a.title.as_str() == "Extra"));
    // Wrong roots are refused, not guessed.
    for value in [json!([]), json!("x"), json!(null), json!(3)] {
        assert_eq!(
            parse_recent_played(&value, 10, 0, None),
            Err(AppleJsonError::NotAnObject),
            "{value}"
        );
    }
    assert_eq!(
        parse_library_songs(&json!({}), 25, 0, None),
        Err(AppleJsonError::WrongShape)
    );
    assert_eq!(
        parse_library_playlists(&json!({"data": null}), 25, 0, None),
        Err(AppleJsonError::WrongShape)
    );
    assert_eq!(
        parse_recommendations(&json!({"data": {}}), 2, 0, None),
        Err(AppleJsonError::WrongShape)
    );
}

#[test]
fn browse_next_cursors_validate_echoed_filters_and_the_offset_boundary() {
    // Recently Played: the fixed types filter must match when echoed; omitted or re-encoded matching values are fine.
    let albums = || browse_page(vec![catalog_album_item("alb.1", "Album")], None);
    for (next, expected) in [
        (
            "/v1/me/recent/played?types=albums,library-albums,playlists,library-playlists&offset=10&limit=10",
            Some(10),
        ),
        (
            "/v1/me/recent/played?types=albums%2Clibrary-albums%2Cplaylists%2Clibrary-playlists&offset=10",
            Some(10),
        ),
        (
            "/v1/me/recent/played?types=playlists,albums,library-playlists,library-albums&offset=10",
            Some(10),
        ),
        ("/v1/me/recent/played?offset=10", Some(10)),
        ("/v1/me/recent/played?offset=10&limit=10", Some(10)),
        ("/v1/me/recent/played?offset=10&l=en-US", Some(10)),
        ("/v1/me/recent/played?types=stations&offset=10", None),
        (
            "/v1/me/recent/played?types=albums,library-albums,playlists,library-playlists,stations&offset=10",
            None,
        ),
        (
            "/v1/me/recent/played?types=albums,library-albums&offset=10",
            None,
        ),
        (
            "/v1/me/recent/played?types=songs,library-songs&offset=10",
            None,
        ),
        (
            "/v1/me/recent/played?types=albums,library-albums,playlists,library-playlists&offset=10&limit=25",
            None,
        ),
        (
            "/v1/me/recent/played?types=albums,library-albums,playlists,library-playlists&offset=10&l=not_a_tag",
            None,
        ),
    ] {
        let page = parse_recent_played(
            &browse_page(
                albums()["data"].as_array().expect("data").clone(),
                Some(next),
            ),
            10,
            0,
            None,
        )
        .expect("page survives");
        assert_eq!(page.next_offset, expected, "{next}");
        assert_eq!(page.items.len(), 1, "{next}");
    }

    // Recent tracks: its own fixed types filter and the requested limit.
    for (next, expected) in [
        (
            "/v1/me/recent/played/tracks?types=songs,library-songs&offset=10&limit=25",
            Some(10),
        ),
        (
            "/v1/me/recent/played/tracks?types=library-songs%2Csongs&offset=10",
            Some(10),
        ),
        ("/v1/me/recent/played/tracks?offset=10", Some(10)),
        ("/v1/me/recent/played/tracks?types=albums&offset=10", None),
        ("/v1/me/recent/played/tracks?types=songs&offset=10", None),
        (
            "/v1/me/recent/played/tracks?types=songs,library-songs&offset=10&limit=10",
            None,
        ),
    ] {
        let page = parse_recent_tracks(&browse_page(vec![song("1", "A")], Some(next)), 25, 0, None)
            .expect("page survives");
        assert_eq!(page.next_offset, expected, "{next}");
    }

    // Charts: fixed types and chart name plus the optional requested genre, and the limit.
    let chart_with = |next: &str| {
        json!({"results": {"songs": [{
            "chart": "most-played",
            "data": [song("1", "One")],
            "next": next
        }]}})
    };
    for (next, expected) in [
        (
            "/v1/catalog/us/charts?types=songs&chart=most-played&genre=14&limit=200&offset=200",
            Some(200),
        ),
        (
            "/v1/catalog/us/charts?types=songs&chart=most-played&genre=%31%34&limit=200&offset=200",
            Some(200),
        ),
        (
            "/v1/catalog/us/charts?types=songs&chart=most-played&limit=200&offset=200",
            Some(200),
        ),
        ("/v1/catalog/us/charts?offset=200", Some(200)),
        (
            "/v1/catalog/us/charts?types=songs&chart=most-played&genre=34&limit=200&offset=200",
            None,
        ),
        (
            "/v1/catalog/us/charts?types=songs&chart=top-releases&genre=14&limit=200&offset=200",
            None,
        ),
        (
            "/v1/catalog/us/charts?types=albums&chart=most-played&genre=14&limit=200&offset=200",
            None,
        ),
        (
            "/v1/catalog/us/charts?types=songs&chart=most-played&genre=14&limit=25&offset=200",
            None,
        ),
        (
            "/v1/catalog/us/charts?types=songs&chart=most-played&genre=14&offset=200",
            Some(200),
        ),
    ] {
        let page =
            parse_charts(&chart_with(next), "us", Some("14"), 200, 0, None).expect("page survives");
        assert_eq!(page.next_offset, expected, "{next}");
        assert_eq!(page.tracks.len(), 1, "{next}");
    }
    // No genre requested: a next link that adds one is a different collection; omitting it is fine.
    assert_eq!(
        parse_charts(
            &chart_with("/v1/catalog/us/charts?types=songs&chart=most-played&genre=14&offset=200"),
            "us",
            None,
            200,
            0,
            None
        )
        .expect("page survives")
        .next_offset,
        None
    );
    assert_eq!(
        parse_charts(
            &chart_with("/v1/catalog/us/charts?types=songs&chart=most-played&offset=200"),
            "us",
            None,
            200,
            0,
            None
        )
        .expect("page survives")
        .next_offset,
        Some(200)
    );

    // Requested language: an echoed language must match when present, and may be omitted; different case is fine.
    let mapped_song = || lib_song_item("i.abc", "Mapped", Some("2002"));
    for (language, next, expected) in [
        (
            Some("pt-BR"),
            "/v1/me/library/songs?l=pt-BR&limit=25&offset=25",
            Some(25),
        ),
        (
            Some("pt-BR"),
            "/v1/me/library/songs?l=pt-br&limit=25&offset=25",
            Some(25),
        ),
        (
            Some("pt-BR"),
            "/v1/me/library/songs?limit=25&offset=25",
            Some(25),
        ),
        (
            Some("pt-BR"),
            "/v1/me/library/songs?l=en-US&limit=25&offset=25",
            None,
        ),
        (
            None,
            "/v1/me/library/songs?l=en-US&limit=25&offset=25",
            Some(25),
        ),
        (
            None,
            "/v1/me/library/songs?l=not_a_tag&limit=25&offset=25",
            None,
        ),
        (None, "/v1/me/library/songs?limit=25&offset=25", Some(25)),
        (None, "/v1/me/library/songs?limit=50&offset=25", None),
        (
            None,
            "/v1/me/library/songs?limit=25&offset=25&limit=25",
            None,
        ),
    ] {
        let page = parse_library_songs(
            &browse_page(vec![mapped_song()], Some(next)),
            25,
            0,
            language,
        )
        .expect("page survives");
        assert_eq!(page.next_offset, expected, "{language:?} {next}");
        assert_eq!(page.songs.len(), 1, "{next}");
    }

    // The nested recommendation contents cursor gets the same language and sanity checks, with no host limit.
    let rec_group = |contents_next: &str| {
        json!({"data": [{
            "id": "rec.1",
            "type": "personal-recommendation",
            "attributes": {"title": {"stringForDisplay": "Made for You"}},
            "relationships": {"contents": {"next": contents_next, "data": [catalog_playlist_item("pl.1", "Mix")]}}
        }]})
    };
    for (language, contents_next, expected) in [
        (
            Some("pt-BR"),
            "/v1/me/recommendations/rec.1/contents?offset=10&limit=5&l=pt-br",
            Some(10),
        ),
        (
            Some("pt-BR"),
            "/v1/me/recommendations/rec.1/contents?offset=10&limit=5&l=en-US",
            None,
        ),
        (
            Some("pt-BR"),
            "/v1/me/recommendations/rec.1/contents?offset=10&limit=0",
            None,
        ),
    ] {
        let page = parse_recommendations(&rec_group(contents_next), 2, 0, language)
            .expect("page survives");
        assert_eq!(page.groups.len(), 1);
        assert_eq!(
            page.groups[0].contents_next_offset, expected,
            "{contents_next}"
        );
    }

    // Offset upper boundary: 1,000,000,000 is inclusive in both request and cursor; one more is dropped.
    for (next, current, expected) in [
        (
            "/v1/me/library/songs?offset=1000000000",
            0,
            Some(1_000_000_000),
        ),
        (
            "/v1/me/library/songs?offset=1000000000&limit=25",
            25,
            Some(1_000_000_000),
        ),
        (
            "/v1/me/library/songs?offset=999999999",
            0,
            Some(999_999_999),
        ),
        ("/v1/me/library/songs?offset=1000000001", 0, None),
        (
            "/v1/me/library/songs?offset=1000000000",
            1_000_000_000,
            None,
        ),
        ("/v1/me/library/songs?offset=99999999999999999999", 0, None),
    ] {
        let page = parse_library_songs(
            &browse_page(vec![mapped_song()], Some(next)),
            25,
            current,
            None,
        )
        .expect("page survives");
        assert_eq!(page.next_offset, expected, "{next} at {current}");
        assert_eq!(page.songs.len(), 1, "{next}");
    }
}
