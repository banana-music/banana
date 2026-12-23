use super::*;

#[test]
fn a_song_names_its_first_artist_when_the_response_has_the_relationship() {
    let list = only(vec![
        with_artist(
            "1",
            json!({"id": "5765", "type": "artists", "href": "/v1/catalog/us/artists/5765"}),
        ),
        song("2", "No relationship"),
        with_artist("3", json!({"id": "7", "type": "albums"})),
        with_artist("4", json!({"id": "../x", "type": "artists"})),
        with_artist("5", json!({"id": 7, "type": "artists"})),
    ]);
    let artists: Vec<_> = list
        .songs
        .iter()
        .map(|s| s.artist.as_ref().map(|a| a.as_str().to_owned()))
        .collect();
    assert_eq!(artists, [Some("5765".to_owned()), None, None, None, None]);
    assert_eq!(
        list.songs.len(),
        5,
        "a bad artist reference never costs the song"
    );
    // Search results carry no relationship at all.
    let found = parse_search_songs(&search(vec![song("9", "x")])).expect("parses");
    assert_eq!(found.songs[0].artist, None);
}

#[test]
fn a_song_keeps_every_credited_artist_in_order_with_its_own_id_and_name() {
    let credit =
        |id: &str, name: Value| json!({"id": id, "type": "artists", "attributes": {"name": name}});
    let mut duo = song("1", "Revenant");
    duo["relationships"] = json!({"artists": {"data": [
        credit("5765", json!("Loathe")),
        credit("6001", json!("NOWHERE2RUN")),
        credit("5765", json!("Loathe")),
        {"id": "7", "type": "albums", "attributes": {"name": "Album"}},
        {"id": "../x", "type": "artists", "attributes": {"name": "Bad id"}},
        {"id": "6002", "type": "artists"},
        credit("6003", json!(7)),
        credit("6004", json!("y".repeat(MAX_SONG_ARTIST_NAME_BYTES + 1))),
        credit("6005", json!("Tyler, The Creator\u{202E}")),
        credit("6006", json!("Sixth")),
        credit("6007", json!("Past the cap"))
    ]}});
    let list = only(vec![duo]);
    let s = &list.songs[0];
    let got: Vec<_> = s
        .artists
        .iter()
        .map(|a| (a.id.as_str(), a.name.as_ref().map(|n| n.as_str())))
        .collect();
    // The first stays first and the second keeps its own id; a repeat, another type and a bad id are skipped; an artist
    // without a usable name keeps its id with no name; spoofing marks are removed; at most six are kept.
    assert_eq!(
        got,
        [
            ("5765", Some("Loathe")),
            ("6001", Some("NOWHERE2RUN")),
            ("6002", None),
            ("6003", None),
            ("6004", None),
            ("6005", Some("Tyler, The Creator")),
        ]
    );
    assert_eq!(s.artists.len(), MAX_SONG_ARTISTS);
    assert_eq!(s.artist.as_ref().map(CatalogId::as_str), Some("5765"));
}

#[test]
fn an_artist_page_song_names_the_page_artist_and_keeps_its_other_credits() {
    let mut duo = song("1001", "Together");
    duo["relationships"] = json!({"artists": {"data": [
        {"id": "6001", "type": "artists", "attributes": {"name": "Guest"}},
        {"id": "5765", "type": "artists"}
    ]}});
    let page = parse_artist_page(&artist_page(json!([duo, song("1002", "Solo")]), json!([])))
        .expect("parses");
    let names = |n: usize| -> Vec<(String, Option<String>)> {
        page.songs[n]
            .artists
            .iter()
            .map(|a| {
                (
                    a.id.as_str().to_owned(),
                    a.name.as_ref().map(|t| t.as_str().to_owned()),
                )
            })
            .collect()
    };
    // The page's own artist gets the page's name; the guest keeps theirs and stays first, as Apple credits it.
    assert_eq!(
        names(0),
        [
            ("6001".to_owned(), Some("Guest".to_owned())),
            ("5765".to_owned(), Some("Test Artist".to_owned()))
        ]
    );
    // A top song without credits gets none: it may have a guest Apple only names when the song is asked for.
    assert!(names(1).is_empty());
    assert_eq!(page.songs[1].artist, None);
}

fn artist_page(top: Value, albums: Value) -> Value {
    json!({"data": [{
        "id": "5765", "type": "artists", "href": "/v1/catalog/us/artists/5765",
        "attributes": {"name": "Test Artist", "url": "https://music.apple.com/us/artist/x/5765",
            "artwork": {"url": ART, "width": 1500, "height": 1500, "bgColor": "000000"}},
        "views": {
            "top-songs": {"href": "x", "attributes": {"title": "Top Songs"}, "data": top},
            "full-albums": {"href": "y", "attributes": {"title": "Albums"}, "data": albums}
        }
    }]})
}

#[test]
fn an_artist_page_gives_the_name_art_top_songs_and_albums() {
    let page = parse_artist_page(&artist_page(
        json!([song("1001", "First"), song("1002", "Second")]),
        json!([
            album_item("2001", "Album One", "2019-05-03"),
            album_item("2002", "Album Two", "1999")
        ]),
    ))
    .expect("parses");
    assert_eq!(page.id.as_str(), "5765");
    assert_eq!(page.name.as_str(), "Test Artist");
    assert_eq!(page.artwork.expect("art").as_template(), ART);
    assert_eq!(page.songs.len(), 2);
    assert!(
        page.songs
            .iter()
            .all(|s| s.artists.is_empty() && s.artist.is_none()),
        "songs that named no artists are not credited to the page's artist alone"
    );
    let albums: Vec<_> = page
        .albums
        .iter()
        .map(|a| {
            (
                a.id.as_str().to_owned(),
                a.name.as_str().to_owned(),
                a.year,
                a.track_count,
            )
        })
        .collect();
    assert_eq!(
        albums,
        [
            (
                "2001".to_owned(),
                "Album One".to_owned(),
                Some(2019),
                Some(12)
            ),
            (
                "2002".to_owned(),
                "Album Two".to_owned(),
                Some(1999),
                Some(12)
            ),
        ]
    );
    assert!(page.albums[0].artwork.is_some());
}

#[test]
fn an_artist_song_keeps_the_artist_the_response_names() {
    let mut item = song("1001", "Guest");
    item["relationships"] = json!({"artists": {"data": [{"id": "999", "type": "artists"}]}});
    let page = parse_artist_page(&artist_page(json!([item]), json!([]))).expect("parses");
    assert_eq!(
        page.songs[0].artist.as_ref().map(CatalogId::as_str),
        Some("999")
    );
}

#[test]
fn missing_or_unusable_views_give_empty_lists_not_an_error() {
    let bare = json!({"data": [{"id": "5", "type": "artists", "attributes": {"name": "Solo"}}]});
    let page = parse_artist_page(&bare).expect("parses");
    assert!(page.songs.is_empty() && page.albums.is_empty() && page.artwork.is_none());
    for views in [
        json!({"top-songs": 7, "full-albums": "x"}),
        json!({"top-songs": {"data": "no"}, "full-albums": {"data": {"a": 1}}}),
        json!([]),
        json!(null),
    ] {
        let mut value = bare.clone();
        value["data"][0]["views"] = views;
        let page = parse_artist_page(&value).expect("parses");
        assert!(page.songs.is_empty() && page.albums.is_empty());
    }
    // One bad item costs only itself.
    let page = parse_artist_page(&artist_page(
        json!([song("1", "Good"), {"id": "2", "type": "songs"}, 7]),
        json!([album_item("3", "Good", "2020-01-01"), {"id": "4", "type": "songs"}, album_item("../5", "Bad id", "2020"), json!(null)]),
    ))
    .expect("parses");
    assert_eq!((page.songs.len(), page.albums.len()), (1, 1));
}

#[test]
fn an_artist_page_for_something_else_is_refused() {
    for value in [
        json!(7),
        json!([]),
        json!({}),
        json!({"data": []}),
        json!({"data": "x"}),
        json!({"data": [7]}),
        json!({"data": [{"id": "1", "type": "albums", "attributes": {"name": "x"}}]}),
        json!({"data": [{"id": "../1", "type": "artists", "attributes": {"name": "x"}}]}),
        json!({"data": [{"id": "1", "type": "artists"}]}),
        json!({"data": [{"id": "1", "type": "artists", "attributes": {}}]}),
        json!({"data": [{"id": "1", "type": "artists", "attributes": {"name": ""}}]}),
        json!({"data": [{"id": "1", "type": "artists", "attributes": {"name": 7}}]}),
        json!({"data": [{"id": "1", "type": "artists", "attributes": {"name": "x".repeat(MAX_TEXT_INPUT_BYTES + 1)}}]}),
    ] {
        assert!(parse_artist_page(&value).is_err(), "{value}");
    }
}

#[test]
fn an_artist_page_is_capped_and_its_text_is_cleaned() {
    let many_songs: Vec<Value> = (0..40)
        .map(|n| song(&format!("{}", 100 + n), "S"))
        .collect();
    let many_albums: Vec<Value> = (0..60)
        .map(|n| album_item(&format!("{}", 500 + n), "A", "2020-01-01"))
        .collect();
    let page =
        parse_artist_page(&artist_page(json!(many_songs), json!(many_albums))).expect("parses");
    assert_eq!(page.songs.len(), MAX_ARTIST_SONGS);
    assert_eq!(page.albums.len(), MAX_ARTIST_ALBUMS);
    assert_eq!(page.songs[0].track.title.as_str(), "S");
    // Hostile text: spoofing marks and control characters are removed, remote art is dropped.
    let mut value = artist_page(
        json!([]),
        json!([album_item("9", "Evil\u{202E}name\u{0007}", "20x0")]),
    );
    value["data"][0]["attributes"]["name"] = json!("Ar\u{202E}tist\u{0000}");
    value["data"][0]["attributes"]["artwork"] = json!({"url": "https://evil.example/a.jpg"});
    let page = parse_artist_page(&value).expect("parses");
    assert_eq!(page.name.as_str(), "Artist");
    assert!(page.artwork.is_none());
    assert_eq!(page.albums[0].name.as_str(), "Evilname");
    assert_eq!(
        page.albums[0].year, None,
        "a date that is not a year gives no year"
    );
}

#[test]
fn an_artist_page_round_trips_through_the_str_entry_point_and_obeys_the_size_limit() {
    let text = artist_page(json!([song("1", "x")]), json!([])).to_string();
    assert_eq!(parse_artist_page_str(&text).expect("parses").songs.len(), 1);
    assert_eq!(
        parse_artist_page_str(&format!("{text}{}", " ".repeat(MAX_RESPONSE_BYTES))),
        Err(AppleJsonError::TooLarge)
    );
    assert_eq!(parse_artist_page_str("{"), Err(AppleJsonError::Json));
}

fn page_with_views(extra: Value) -> Value {
    let mut value = artist_page(json!([]), json!([]));
    for (key, view) in extra.as_object().expect("views").clone() {
        value["data"][0]["views"][key] = view;
    }
    value
}

#[test]
fn an_album_keeps_its_year_and_its_whole_date_only_when_the_date_is_complete() {
    let page = parse_artist_page(&artist_page(
        json!([]),
        json!([
            album_item("1", "Full", "2018-08-17"),
            album_item("2", "Year only", "1999"),
            album_item("3", "Odd month", "2018-13-17"),
            album_item("4", "Short day", "2018-08-7"),
            album_item("5", "Timestamp", "2018-08-17T00:00:00Z"),
            album_item("6", "Not a date", "soon"),
            album_item("7", "Year zero", "0000-01-01")
        ]),
    ))
    .expect("parses");
    let got: Vec<_> = page
        .albums
        .iter()
        .map(|a| (a.year, a.released.map(|d| d.iso())))
        .collect();
    assert_eq!(
        got,
        [
            (Some(2018), Some("2018-08-17".to_owned())),
            (Some(1999), None),
            (Some(2018), None),
            (Some(2018), None),
            (Some(2018), None),
            (None, None),
            (None, None),
        ]
    );
}

#[test]
fn a_song_keeps_the_release_year_apple_sent() {
    let mut dated = song("1", "Dated");
    dated["attributes"]["releaseDate"] = json!("2018-08-17");
    let mut year_only = song("2", "Year only");
    year_only["attributes"]["releaseDate"] = json!("1997");
    let mut bad = song("3", "Bad");
    bad["attributes"]["releaseDate"] = json!(2018);
    let mut undated = song("4", "None");
    undated["attributes"]
        .as_object_mut()
        .expect("attributes")
        .remove("releaseDate");
    let list = only(vec![dated, year_only, bad, undated]);
    let years: Vec<_> = list.songs.iter().map(|s| s.year).collect();
    assert_eq!(years, [Some(2018), Some(1997), None, None]);
    assert_eq!(list.songs.len(), 4, "a bad date never costs the song");
}

#[test]
fn the_latest_release_is_the_view_when_apple_lists_one() {
    let page = parse_artist_page(&page_with_views(json!({
        "full-albums": {"data": [album_item("1", "Old", "2001-01-01"), album_item("2", "Newer", "2019-05-03")]},
        "latest-release": {"data": [album_item("9", "Brand new", "2026-03-04")]}
    })))
    .expect("parses");
    let latest = page.latest.expect("a latest release");
    assert_eq!(latest.id.as_str(), "9");
    assert_eq!(
        latest.released.map(|d| d.iso()).as_deref(),
        Some("2026-03-04")
    );
    assert!(latest.artwork.is_some());
}

#[test]
fn without_a_latest_release_view_the_newest_dated_album_stands_in() {
    let page = parse_artist_page(&page_with_views(json!({
        "full-albums": {"data": [
            album_item("1", "Old", "2001-01-01"),
            album_item("2", "Newest", "2019-05-03"),
            album_item("3", "Year only", "2024"),
            album_item("4", "Middle", "2010-06-01")
        ]}
    })))
    .expect("parses");
    assert_eq!(page.latest.expect("stand in").id.as_str(), "2");
    // An empty or unusable view counts as no view.
    for view in [json!({"data": []}), json!({"data": "x"}), json!(7)] {
        let page = parse_artist_page(&page_with_views(json!({
            "full-albums": {"data": [album_item("2", "Newest", "2019-05-03")]},
            "latest-release": view
        })))
        .expect("parses");
        assert_eq!(page.latest.expect("stand in").id.as_str(), "2");
    }
    // No dated album and no view: no latest release is made up.
    let page = parse_artist_page(&page_with_views(json!({
        "full-albums": {"data": [album_item("5", "Year only", "2024")]}
    })))
    .expect("parses");
    assert!(page.latest.is_none());
    assert!(
        parse_artist_page(&artist_page(json!([]), json!([])))
            .expect("parses")
            .latest
            .is_none()
    );
}

#[test]
fn similar_artists_are_clean_capped_and_never_the_artist_itself() {
    let mut items = vec![
        artist_item("5765", "Test Artist"),
        artist_item("11", "One"),
        artist_item("11", "One again"),
        json!({"id": "12", "type": "albums", "attributes": {"name": "Not an artist"}}),
        artist_item("../13", "Bad id"),
        artist_item("14", ""),
        json!({"id": "15", "type": "artists"}),
        json!({"id": "16", "type": "artists", "attributes": {"name": "No art"}}),
        json!(7),
    ];
    items.extend((0..30).map(|n| artist_item(&format!("{}", 100 + n), &format!("Other {n}"))));
    let page = parse_artist_page(&page_with_views(
        json!({"similar-artists": {"data": items}}),
    ))
    .expect("parses");
    assert_eq!(page.similar.len(), MAX_ARTIST_SIMILAR);
    let ids: Vec<_> = page.similar.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(&ids[..3], ["11", "16", "100"]);
    assert!(!ids.contains(&"5765") && !ids.contains(&"12"));
    assert_eq!(page.similar[0].name.as_str(), "One");
    assert!(page.similar[0].artwork.is_some());
    assert!(page.similar[1].artwork.is_none(), "art is cosmetic");
    // A missing or unusable view gives none, never an error.
    for view in [json!(7), json!({"data": "x"}), json!({"data": {"a": 1}})] {
        let page =
            parse_artist_page(&page_with_views(json!({"similar-artists": view}))).expect("parses");
        assert!(page.similar.is_empty());
    }
}

#[test]
fn only_a_day_on_the_calendar_is_a_release_date_and_an_impossible_one_never_wins_the_fallback() {
    let page = parse_artist_page(&artist_page(
        json!([]),
        json!([
            album_item("1", "Feb 31", "2030-02-31"),
            album_item("2", "Not leap", "2019-02-29"),
            album_item("3", "April 31", "2031-04-31"),
            album_item("4", "Day zero", "2032-05-00"),
            album_item("5", "Century", "1900-02-29"),
            album_item("6", "Leap", "2000-02-29"),
            album_item("7", "Leap day", "2020-02-29"),
            album_item("8", "Real", "2019-05-03")
        ]),
    ))
    .expect("parses");
    let dates: Vec<_> = page
        .albums
        .iter()
        .map(|a| a.released.map(|d| d.iso()))
        .collect();
    assert_eq!(
        dates,
        [
            None,
            None,
            None,
            None,
            None,
            Some("2000-02-29".to_owned()),
            Some("2020-02-29".to_owned()),
            Some("2019-05-03".to_owned())
        ]
    );
    // The year of an impossible date is still the year Apple named.
    assert_eq!(page.albums[0].year, Some(2030));
    // The stand-in is the newest real date, not the newest looking one.
    assert_eq!(page.latest.expect("stand in").id.as_str(), "7");
    // With only impossible dates there is nothing to stand in.
    let page = parse_artist_page(&artist_page(
        json!([]),
        json!([album_item("1", "Feb 31", "2030-02-31")]),
    ))
    .expect("parses");
    assert!(page.latest.is_none());
}

#[test]
fn a_latest_release_with_no_artwork_takes_the_cover_of_the_album_with_the_same_id() {
    let mut bare = album_item("2001", "Same", "2019-05-03");
    bare["attributes"]
        .as_object_mut()
        .expect("attributes")
        .remove("artwork");
    let page = parse_artist_page(&page_with_views(json!({
        "full-albums": {"data": [album_item("2001", "Same", "2019-05-03")]},
        "latest-release": {"data": [bare.clone()]}
    })))
    .expect("parses");
    let latest = page.latest.expect("latest");
    assert_eq!(latest.artwork.as_ref().map(|a| a.as_template()), Some(ART));
    // Another album's cover is never borrowed, and a latest release with its own cover keeps it.
    let page = parse_artist_page(&page_with_views(json!({
        "full-albums": {"data": [album_item("2002", "Other", "2019-05-03")]},
        "latest-release": {"data": [bare]}
    })))
    .expect("parses");
    assert!(page.latest.expect("latest").artwork.is_none());
    let mut own = album_item("2001", "Same", "2019-05-03");
    own["attributes"]["artwork"] =
        json!({"url": "https://is1-ssl.mzstatic.com/image/thumb/own/{w}x{h}bb.{f}"});
    let page = parse_artist_page(&page_with_views(json!({
        "full-albums": {"data": [album_item("2001", "Same", "2019-05-03")]},
        "latest-release": {"data": [own]}
    })))
    .expect("parses");
    assert!(
        page.latest
            .expect("latest")
            .artwork
            .expect("art")
            .as_template()
            .contains("/own/")
    );
}

#[test]
fn artist_singles_pages_keep_catalog_albums_and_follow_only_their_own_next() {
    let single = |id: &str, released: &str| json!({"id": id, "type": "albums", "attributes": {"name": "A single", "artistName": "Band", "releaseDate": released, "trackCount": 1}});
    let mut body = json!({
        "data": [single("123", "2024-02-01"), single("124", "1999"), {"type": "music-videos", "id": "125"},
            {"type": "playlists", "id": "pl.1", "attributes": {"name": "A playlist"}}, single("../bad", "2020")],
        "next": "/v1/catalog/us/artists/10/view/singles?offset=25"
    });
    let page = parse_artist_singles(&body, "us", "10", 25, 0).unwrap();
    let found: Vec<_> = page
        .items
        .iter()
        .map(|item| match item {
            BrowseItem::Album(album) => (album.id.as_str(), album.year),
            other => panic!("only albums: {other:?}"),
        })
        .collect();
    assert_eq!(found, [("123", Some(2024)), ("124", Some(1999))]);
    assert_eq!((page.unsupported, page.malformed), (2, 1));
    assert_eq!(page.next_offset, Some(25));
    for next in [
        "/v1/catalog/us/artists/11/view/singles?offset=25",
        "/v1/catalog/us/artists/10/view/full-albums?offset=25",
        "/v1/catalog/us/artists/10/view/singles?offset=0",
        "https://example.test/v1/catalog/us/artists/10/view/singles?offset=25",
    ] {
        body["next"] = json!(next);
        let page = parse_artist_singles(&body, "us", "10", 25, 0).unwrap();
        assert_eq!(page.next_offset, None, "{next}");
    }
    assert!(parse_artist_singles(&json!({"data": "bad"}), "us", "10", 25, 0).is_err());
}

#[test]
fn appears_on_pages_read_their_own_view_and_follow_only_their_own_next() {
    let mut body = json!({
        "data": [{"id": "123", "type": "albums", "attributes": {"name": "Guests", "artistName": "Other", "releaseDate": "2024-02-01", "trackCount": 9}}],
        "next": "/v1/catalog/us/artists/10/view/appears-on-albums?offset=25"
    });
    let page = parse_artist_appears_on(&body, "us", "10", 25, 0).unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.next_offset, Some(25));
    body["next"] = json!("/v1/catalog/us/artists/10/view/singles?offset=25");
    let page = parse_artist_appears_on(&body, "us", "10", 25, 0).unwrap();
    assert_eq!(page.next_offset, None);
}

#[test]
fn artist_album_pages_skip_other_resources_and_compilations_and_validate_next() {
    let album = |id: &str, compilation: bool| {
        json!({
            "id": id, "type": "albums",
            "attributes": {"name": "An album", "releaseDate": "2024-02-01", "isCompilation": compilation, "isSingle": false}
        })
    };
    let mut body = json!({
        "data": [album("123", false), album("124", true), {"type": "songs", "id": "125"}, album("../bad", false)],
        "next": "/v1/catalog/us/artists/10/albums?offset=100"
    });
    let page = parse_artist_albums(&body, "us", "10", 100, 0, None).unwrap();
    assert_eq!(page.albums.len(), 1);
    assert_eq!(page.albums[0].id.as_str(), "123");
    assert_eq!(page.albums[0].released.unwrap().iso(), "2024-02-01");
    assert_eq!(page.next_offset, Some(100));
    for next in [
        "/v1/catalog/us/artists/11/albums?offset=100",
        "/v1/catalog/us/artists/10/albums?offset=0",
        "/v1/catalog/us/artists/10/albums?offset=100&limit=25",
    ] {
        body["next"] = json!(next);
        assert_eq!(
            parse_artist_albums(&body, "us", "10", 100, 0, None)
                .unwrap()
                .next_offset,
            None
        );
    }
    assert!(parse_artist_albums(&json!({"data": "bad"}), "us", "10", 100, 0, None).is_err());
}

#[test]
fn the_motion_header_takes_the_fullscreen_cut_then_the_wide_one_and_only_from_apples_video_host() {
    const VIDEO: &str =
        "https://mvod.itunes.apple.com/itunes-assets/HLSMusic116/v4/a7/P1_default.m3u8";
    const WIDE: &str =
        "https://mvod.itunes.apple.com/itunes-assets/HLSMusic126/v4/38/P2_default.m3u8";
    const STILL: &str = "https://is1-ssl.mzstatic.com/image/thumb/Video116/v4/P.png/{w}x{h}{c}.{f}";
    let motion = |videos: Value| {
        parse_artist_page(&json!({"data": [{
            "id": "464296584", "type": "artists",
            "attributes": {"name": "Lana Del Rey", "editorialVideo": videos}
        }]}))
        .expect("parses artist")
        .motion
        .map(|motion| motion.playlist.as_str().to_owned())
    };
    let entry =
        |video: &str| json!({"video": video, "previewFrame": {"url": STILL, "width": 3840}});
    assert_eq!(
        motion(
            json!({"motionArtistWide16x9": entry(WIDE), "motionArtistFullscreen16x9": entry(VIDEO)})
        )
        .as_deref(),
        Some(VIDEO)
    );
    assert_eq!(
        motion(json!({"motionArtistWide16x9": entry(WIDE)})).as_deref(),
        Some(WIDE)
    );
    // The square cut alone, another host, a clip that is not a playlist or one without a still give no header.
    for videos in [
        json!({"motionArtistSquare1x1": entry(VIDEO)}),
        json!({"motionArtistFullscreen16x9": entry("https://evil.example/a.m3u8")}),
        json!({"motionArtistFullscreen16x9": entry("https://mvod.itunes.apple.com/a.mp4")}),
        json!({"motionArtistFullscreen16x9": {"video": VIDEO}}),
        json!("bad"),
    ] {
        assert_eq!(motion(videos.clone()), None, "{videos}");
    }
}
