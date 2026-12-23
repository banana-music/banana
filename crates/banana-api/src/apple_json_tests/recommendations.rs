use super::*;

#[test]
fn recommendations_parse_mixed_groups_and_nested_contents() {
    let fixture = json!({
        "next": "/v1/me/recommendations?offset=2&limit=2",
        "data": [
            {
                "id": "rec.group1",
                "type": "personal-recommendation",
                "attributes": {
                    "title": {"stringForDisplay": "Made for You"},
                    "resourceTypes": ["playlists", "albums"],
                    "isGroupRecommendation": false
                },
                "relationships": {
                    "contents": {
                        "next": "/v1/me/recommendations/rec.group1/contents?offset=10&limit=10",
                        "data": [
                            catalog_playlist_item("pl.1", "Road Trip"),
                            catalog_album_item("alb.1", "Album One"),
                            song("1001", "Song One"),
                            lib_song_item("i.abc", "Mapped", Some("2002")),
                            lib_song_item("i.upload", "Only Upload", None),
                            {"id": "st.1", "type": "stations", "attributes": {"name": "Radio"}},
                            {"id": "songs", "type": "songs", "attributes": {"name": "No Params", "artistName": "A"}},
                            {"id": "bad", "type": "albums", "attributes": {"name": 5}}
                        ]
                    }
                }
            },
            {
                "id": "rec.group2",
                "type": "personal-recommendation",
                "attributes": {"title": {"stringForDisplay": "New Music"}, "resourceTypes": ["albums"]}
            },
            {"id": "other", "type": "something-else"},
            {"id": "bad group", "type": "personal-recommendation", "attributes": {}}
        ]
    });
    let page = parse_recommendations(&fixture, 2, 0, None).expect("parses");
    assert_eq!(page.groups.len(), 2);
    assert_eq!(
        (page.unplayable, page.unsupported, page.malformed),
        (1, 2, 2)
    );
    assert_eq!(page.next_offset, Some(2));
    let first = &page.groups[0];
    assert_eq!(first.id.as_str(), "rec.group1");
    assert_eq!(first.title.as_str(), "Made for You");
    assert_eq!(first.resource_types, ["playlists", "albums"]);
    assert_eq!(first.is_group_recommendation, Some(false));
    assert_eq!(first.contents_next_offset, Some(10));
    assert_eq!(first.items.len(), 5);
    assert!(matches!(&first.items[0], BrowseItem::Playlist(p) if p.title.as_str() == "Road Trip"));
    assert!(matches!(&first.items[1], BrowseItem::Album(a) if a.title.as_str() == "Album One"));
    assert!(matches!(&first.items[2], BrowseItem::Song(s) if s.track.title.as_str() == "Song One"));
    match &first.items[3] {
        BrowseItem::LibrarySong(s) => {
            assert!(s.is_playable());
            assert_eq!(
                s.track.library_id.as_ref().map(|l| l.as_str()),
                Some("i.abc")
            );
            assert_eq!(
                s.track.identity,
                TrackIdentity::Catalog(CatalogId::new("2002").expect("id"))
            );
        }
        other => panic!("not a mapped library song: {other:?}"),
    }
    match &first.items[4] {
        BrowseItem::LibrarySong(s) => {
            assert!(!s.is_playable());
            assert_eq!(
                s.track.identity,
                TrackIdentity::LibraryUpload(
                    banana_core::ids::LibraryId::new("i.upload").expect("id")
                )
            );
        }
        other => panic!("not an upload: {other:?}"),
    }
    let second = &page.groups[1];
    assert!(second.items.is_empty());
    assert_eq!(second.is_group_recommendation, None);
    assert_eq!(second.contents_next_offset, None);
    // A repeated cursor is dropped, the page stays.
    let again = parse_recommendations(&fixture, 2, 2, None).expect("parses");
    assert_eq!(again.next_offset, None);
    assert_eq!(again.groups.len(), 2);
}

#[test]
fn stations_made_of_songs_are_items_and_live_ones_are_not() {
    let station = |id: &str, name: Value, live: bool, params: Value| {
        json!({"id": id, "type": "stations", "attributes": {
            "name": name, "isLive": live, "mediaKind": "audio", "playParams": params,
            "artwork": {"url": ART, "width": 4320, "height": 1080}}})
    };
    let tracks =
        json!({"id": "ra.q-Made_1", "kind": "radioStation", "format": "tracks", "hasDrm": false});
    let stream = json!({"id": "ra.978194965", "kind": "radioStation", "format": "stream"});
    let items = vec![
        station(
            "ra.q-Made_1",
            json!("Made up station"),
            false,
            tracks.clone(),
        ),
        station("ra.978194965", json!("Live one"), true, stream.clone()),
        station("ra.978194966", json!("Stream"), false, stream),
        station(
            "ra.978194967",
            json!("Says it is live"),
            true,
            tracks.clone(),
        ),
        station("ra.978194968", json!("No params"), false, Value::Null),
        station(
            "978194969",
            json!("Not a station id"),
            false,
            tracks.clone(),
        ),
        station("ra.978194970", json!(""), false, tracks),
    ];
    let page = parse_recommendation_contents(&browse_page(items, None), "rec.1", 10, 0, None)
        .expect("parses");
    assert_eq!((page.unsupported, page.malformed), (4, 2));
    let [BrowseItem::Station(only)] = page.items.as_slice() else {
        panic!("{:?}", page.items);
    };
    assert_eq!(only.id.as_str(), "ra.q-Made_1");
    assert_eq!(only.title.as_str(), "Made up station");
    assert!(only.artwork.is_some());
}

#[test]
fn a_group_keeps_the_one_thing_its_title_names() {
    let group = |ids: Value| {
        json!({"id": "rec.g", "type": "personal-recommendation", "attributes": {
            "title": {"stringForDisplay": "More from Made Up", "contentIds": ids}, "resourceTypes": ["albums"]}})
    };
    let page = parse_recommendations(
        &json!({"data": [
            group(json!(["1234567890"])),
            group(json!(["1", "2"])),
            group(json!([])),
            group(json!([7])),
            group(json!(["../x"])),
            group(json!("1")),
        ]}),
        2,
        0,
        None,
    )
    .expect("parses");
    let named: Vec<Option<&str>> = page
        .groups
        .iter()
        .map(|group| group.title_content.as_ref().map(|id| id.as_str()))
        .collect();
    assert_eq!(named, [Some("1234567890"), None, None, None, None, None]);
}

#[test]
fn artists_by_id_keep_only_artists() {
    let artists = parse_artists(&json!({"data": [
        {"id": "9001", "type": "artists", "attributes": {"name": "Made Up", "artwork": {"url": ART}}},
        {"id": "9002", "type": "albums", "attributes": {"name": "An album"}},
        {"id": "9003", "type": "artists", "attributes": {}},
        "junk"
    ]}))
    .expect("parses");
    assert_eq!(artists.len(), 1);
    assert_eq!(artists[0].id.as_str(), "9001");
    assert_eq!(artists[0].name.as_str(), "Made Up");
    assert!(artists[0].artwork.is_some());
    assert_eq!(
        parse_artists(&json!({"data": {}})),
        Err(AppleJsonError::WrongShape)
    );
}

#[test]
fn recommendation_contents_parse_mixed_items_and_validate_the_next_route() {
    let items = vec![
        catalog_playlist_item("pl.1", "Mix"),
        catalog_album_item("alb.1", "Album"),
        lib_song_item("i.abc", "Mapped", Some("2002")),
        song("1001", "Song"),
        json!("junk"),
        json!({"id": "v", "type": "music-videos"}),
    ];
    let next = "/v1/me/recommendations/rec.group1/contents?offset=10&limit=10";
    let page = parse_recommendation_contents(
        &browse_page(items.clone(), Some(next)),
        "rec.group1",
        10,
        0,
        None,
    )
    .expect("parses");
    assert_eq!(page.items.len(), 4);
    assert_eq!(
        (page.unplayable, page.unsupported, page.malformed),
        (0, 1, 1)
    );
    assert_eq!(page.next_offset, Some(10));
    // Another group's route and a repeated offset are both dropped.
    assert_eq!(
        parse_recommendation_contents(
            &browse_page(items.clone(), Some(next)),
            "rec.other",
            10,
            0,
            None
        )
        .expect("parses")
        .next_offset,
        None
    );
    assert_eq!(
        parse_recommendation_contents(
            &browse_page(items.clone(), Some(next)),
            "rec.group1",
            10,
            10,
            None
        )
        .expect("parses")
        .next_offset,
        None
    );
    assert_eq!(
        parse_recommendation_contents(
            &browse_page(
                vec![json!({"id": "p", "type": "playlists", "attributes": {"name": "P"}})],
                None
            ),
            "rec.group1",
            10,
            0,
            None
        )
        .expect("parses")
        .items
        .len(),
        1
    );
    assert_eq!(
        parse_recommendation_contents(&json!({"data": "x"}), "rec.group1", 10, 0, None),
        Err(AppleJsonError::WrongShape)
    );
    let too_many: Vec<Value> = (0..=MAX_ITEMS).map(|_| song("1", "A")).collect();
    assert_eq!(
        parse_recommendation_contents(&browse_page(too_many, None), "rec.group1", 10, 0, None),
        Err(AppleJsonError::TooManyItems)
    );
}

#[test]
fn recent_played_containers_parse_mixed_resources_and_reject_other_routes() {
    let items = vec![
        catalog_album_item("alb.1", "Album"),
        library_album_item("l.alb", "Library Album"),
        catalog_playlist_item("pl.1", "Playlist"),
        library_playlist_item("p.lib", "Library Playlist", true),
        catalog_playlist_item("pl.2", "Duplicate Title"),
        json!({"id": "st.1", "type": "stations", "attributes": {"name": "Radio"}}),
        json!({"id": "bad", "type": "albums", "attributes": {"name": 7}}),
        json!("junk"),
    ];
    let next = "/v1/me/recent/played?types=albums,library-albums,playlists,library-playlists&offset=10&limit=10";
    let page =
        parse_recent_played(&browse_page(items.clone(), Some(next)), 10, 0, None).expect("parses");
    assert_eq!(page.items.len(), 5, "mixed order is preserved");
    assert_eq!((page.unsupported, page.malformed), (1, 2));
    assert_eq!(page.next_offset, Some(10));
    match &page.items[0] {
        BrowseItem::Album(a) => {
            assert_eq!(a.id.as_str(), "alb.1");
            assert_eq!(a.title.as_str(), "Album");
            assert_eq!(a.artist.as_ref().map(|t| t.as_str()), Some("Album Artist"));
            assert_eq!(a.track_count, Some(12));
            assert_eq!(a.artwork.as_ref().map(|a| a.as_template()), Some(ART));
        }
        other => panic!("not an album: {other:?}"),
    }
    match &page.items[1] {
        BrowseItem::LibraryAlbum(a) => {
            assert_eq!(a.library_id.as_str(), "l.alb");
            assert_eq!(a.track_count, Some(9));
            assert_eq!(a.artwork, None);
        }
        other => panic!("not a library album: {other:?}"),
    }
    match &page.items[3] {
        BrowseItem::LibraryPlaylist(p) => {
            assert_eq!(p.library_id.as_str(), "p.lib");
            assert_eq!(p.can_edit, Some(true));
            assert_eq!(p.has_catalog, Some(false));
            assert_eq!(p.is_public, Some(true));
            assert_eq!(
                p.date_added.as_ref().map(|d| d.as_str()),
                Some("2026-12-01T10:00:00Z")
            );
        }
        other => panic!("not a library playlist: {other:?}"),
    }
    for bad_next in [
        "/v1/me/recent/played/tracks?offset=10",
        "/v1/me/recent/played?offset=10&include=songs",
        "/v1/me/recent/played?offset=0",
        "/v1/me/recent/played?limit=10",
        "/v1/recent/played?offset=10",
    ] {
        assert_eq!(
            parse_recent_played(&browse_page(items.clone(), Some(bad_next)), 10, 0, None)
                .expect("page survives")
                .next_offset,
            None,
            "{bad_next}"
        );
    }
    // A repeated cursor for the same request is dropped.
    assert_eq!(
        parse_recent_played(&browse_page(items.clone(), Some(next)), 10, 10, None)
            .expect("parses")
            .next_offset,
        None
    );
    // Empty array is success.
    let empty = parse_recent_played(&json!({"data": []}), 10, 0, None).expect("parses");
    assert!(empty.items.is_empty() && empty.next_offset.is_none());
    assert_eq!(
        parse_recent_played(&json!({"data": {}}), 10, 0, None),
        Err(AppleJsonError::WrongShape)
    );
}

#[test]
fn recent_tracks_parse_catalog_and_library_rows() {
    let items = vec![
        song("1001", "Catalog One"),
        lib_song_item("i.abc", "Mapped Library", Some("2002")),
        lib_song_item("i.upload", "Upload Only", None),
        json!({"id": "songs", "type": "songs", "attributes": {"name": "No Params", "artistName": "A"}}),
        json!({"id": "v", "type": "music-videos", "attributes": {"name": "Video"}}),
        json!({"id": "bad", "type": "library-songs", "attributes": {"name": "Broken", "artistName": 7}}),
    ];
    let next = "/v1/me/recent/played/tracks?types=songs,library-songs&offset=10&limit=10";
    let page = parse_recent_tracks(&browse_page(items, Some(next)), 10, 0, None).expect("parses");
    assert_eq!(page.tracks.len(), 3);
    assert_eq!(
        (page.unplayable, page.unsupported, page.malformed),
        (1, 1, 1)
    );
    assert_eq!(page.next_offset, Some(10));
    assert!(
        matches!(&page.tracks[0], BrowseTrack::Catalog(s) if s.track.title.as_str() == "Catalog One")
    );
    match &page.tracks[1] {
        BrowseTrack::Library(s) => {
            assert!(s.is_playable());
            assert_eq!(
                s.track.identity,
                TrackIdentity::Catalog(CatalogId::new("2002").expect("id"))
            );
            assert_eq!(
                s.track.library_id.as_ref().map(|l| l.as_str()),
                Some("i.abc")
            );
            assert_eq!(s.in_favorites, Some(true));
        }
        other => panic!("not a mapped row: {other:?}"),
    }
    match &page.tracks[2] {
        BrowseTrack::Library(s) => {
            assert!(!s.is_playable());
            assert!(matches!(s.track.identity, TrackIdentity::LibraryUpload(_)));
            assert_eq!(
                s.track.library_id.as_ref().map(|l| l.as_str()),
                Some("i.upload")
            );
        }
        other => panic!("not an upload: {other:?}"),
    }
    assert_eq!(
        parse_recent_tracks(
            &browse_page(vec![song("1", "A")], Some("/v1/me/recent/played?offset=10")),
            10,
            0,
            None
        )
        .expect("parses")
        .next_offset,
        None
    );
    let empty = parse_recent_tracks(&json!({"data": []}), 10, 0, None).expect("parses");
    assert!(empty.tracks.is_empty());
}

#[test]
fn heavy_rotation_and_recently_added_parse_mixed_pages() {
    let items = vec![
        catalog_album_item("alb.1", "Heavy Album"),
        song("1001", "Heavy Song"),
        lib_song_item("i.upload", "Recent Upload", None),
        lib_song_item("i.mapped", "Recent Mapped", Some("2002")),
        catalog_playlist_item("pl.1", "Recent Playlist"),
        library_playlist_item("p.1", "Library Playlist", false),
    ];
    for (name, parse, route) in [
        (
            "heavy rotation",
            parse_heavy_rotation
                as fn(&Value, u8, u32, Option<&str>) -> Result<BrowsePage, AppleJsonError>,
            "/v1/me/history/heavy-rotation",
        ),
        (
            "recently added",
            parse_recently_added
                as fn(&Value, u8, u32, Option<&str>) -> Result<BrowsePage, AppleJsonError>,
            "/v1/me/library/recently-added",
        ),
    ] {
        let next = format!("{route}?offset=25");
        let page = parse(&browse_page(items.clone(), Some(&next)), 25, 0, None).expect("parses");
        assert_eq!(page.items.len(), 6, "{name}");
        assert_eq!(page.next_offset, Some(25), "{name}");
        assert!(matches!(&page.items[2], BrowseItem::LibrarySong(s) if !s.is_playable()));
        assert_eq!(
            parse(&browse_page(items.clone(), Some(&next)), 25, 25, None)
                .expect("parses")
                .next_offset,
            None,
            "{name}: repeated"
        );
        assert_eq!(
            parse(
                &browse_page(items.clone(), Some("/v1/me/library/songs?offset=25")),
                25,
                0,
                None
            )
            .expect("parses")
            .next_offset,
            None,
            "{name}: other route"
        );
        let empty = parse(&json!({"data": []}), 25, 0, None).expect("parses");
        assert!(
            empty.items.is_empty() && empty.next_offset.is_none(),
            "{name}: empty"
        );
    }
    // Unsupported item types never become items.
    let unknown = parse_heavy_rotation(
        &browse_page(
            vec![json!({"id": "x", "type": "stations", "attributes": {"name": "Radio"}})],
            None,
        ),
        8,
        0,
        None,
    )
    .expect("parses");
    assert!(unknown.items.is_empty());
    assert_eq!(unknown.unsupported, 1);
}

#[test]
fn only_a_personal_mix_keeps_its_description_as_plain_text() {
    let mix = |id: &str, kind: &str, description: Value| {
        json!({"id": id, "type": "playlists", "attributes": {
            "name": "Mix", "playlistType": kind, "description": description}})
    };
    let page = browse_page(
        vec![
            mix(
                "pl.1",
                "personal-mix",
                json!({"short": "A, <b>B</b>\nand C &amp; D&#39;s", "standard": "long"}),
            ),
            mix(
                "pl.2",
                "personal-mix",
                json!({"standard": "Only <a href=\"x\">this</a>\u{202E}"}),
            ),
            mix(
                "pl.3",
                "editorial",
                json!({"standard": "An editor wrote this"}),
            ),
            mix("pl.4", "personal-mix", json!("not an object")),
            mix("pl.5", "personal-mix", json!({"short": "<br>"})),
        ],
        None,
    );
    let parsed = parse_heavy_rotation(&page, 8, 0, None).expect("parses");
    let lines: Vec<Option<&str>> = parsed
        .items
        .iter()
        .map(|item| match item {
            BrowseItem::Playlist(p) => p.mix_line.as_ref().map(|line| line.as_str()),
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    assert_eq!(
        lines,
        [
            Some("A, B and C & D's"),
            Some("Only this"),
            None,
            None,
            None
        ]
    );
    assert_eq!(parsed.malformed, 0);
}
