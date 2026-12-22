use super::*;

fn library(items: &[Value]) -> Value {
    json!({"data": items, "meta": {"total": items.len()}})
}

fn library_song(id: &str) -> Value {
    json!({"id": id, "type": "library-songs", "attributes": {"name": "Mine"}})
}

#[test]
fn the_library_fingerprint_follows_the_first_library_ids_in_order() {
    let ab =
        parse_library_fingerprint(&library(&[library_song("i.a1"), library_song("i.b2")])).unwrap();
    assert_eq!(ab, crate::library_fingerprint_of(["i.a1", "i.b2"]));
    assert!(
        ab.as_deref()
            .is_some_and(|f| f.len() == 16 && f.bytes().all(|b| b.is_ascii_hexdigit()))
    );
    let ba =
        parse_library_fingerprint(&library(&[library_song("i.b2"), library_song("i.a1")])).unwrap();
    assert_ne!(ab, ba, "API order counts");
    assert_eq!(parse_library_fingerprint(&library(&[])).unwrap(), None);
    // Only the first songs count.
    let many: Vec<Value> = (0..40).map(|n| library_song(&format!("i.{n}"))).collect();
    let first: Vec<Value> = many[..crate::FINGERPRINT_SONGS].to_vec();
    assert_eq!(
        parse_library_fingerprint(&library(&many)).unwrap(),
        parse_library_fingerprint(&library(&first)).unwrap()
    );
}

#[test]
fn a_library_answer_with_anything_but_plain_library_songs_is_refused() {
    for bad in [
        json!({"id": "i.a1", "type": "songs"}),
        json!({"id": "i/../a", "type": "library-songs"}),
        json!({"id": 7, "type": "library-songs"}),
        json!("i.a1"),
    ] {
        assert!(
            parse_library_fingerprint(&library(&[library_song("i.ok"), bad.clone()])).is_err(),
            "{bad}"
        );
    }
    assert!(parse_library_fingerprint(&json!({"results": {}})).is_err());
    let too_many: Vec<Value> = (0..=MAX_ITEMS)
        .map(|n| library_song(&format!("i.{n}")))
        .collect();
    assert!(parse_library_fingerprint(&library(&too_many)).is_err());
}

#[test]
fn library_songs_preserve_catalog_mappings_and_upload_only_rows() {
    let mapped = lib_song_item("i.abc", "Mapped", Some("12345"));
    let upload = lib_song_item("i.upload", "Upload Only", None);
    let mut unliked = lib_song_item("i.false", "Not Favorite", None);
    unliked["attributes"]["inFavorites"] = json!(false);
    let mut minimal = lib_song_item("i.min", "Minimal", None);
    let attrs = minimal["attributes"].as_object_mut().expect("attrs");
    for key in ["albumName", "durationInMillis", "inFavorites", "artwork"] {
        attrs.remove(key);
    }
    let mut bad_mapping = lib_song_item("i.badmap", "Bad Mapping", None);
    bad_mapping["attributes"]["playParams"]["catalogId"] = json!("a/b");
    let mut bad_library_flag = lib_song_item("i.badflag", "Bad Flag", None);
    bad_library_flag["attributes"]["playParams"]["isLibrary"] = json!(false);
    let mut wrong_play_id = lib_song_item("i.wrongid", "Wrong Play Id", None);
    wrong_play_id["attributes"]["playParams"]["id"] = json!("i.other");
    let mut hostile = lib_song_item("i.hostile", "Ti\u{202e}tle\u{0}", None);
    hostile["attributes"]["artistName"] = json!("Ar\u{7}tist");
    let fixture = browse_page(
        vec![
            mapped.clone(),
            upload.clone(),
            unliked,
            minimal,
            wrong_play_id,
            bad_mapping,
            bad_library_flag,
            json!({"id": "p.1", "type": "library-playlists", "attributes": {"name": "Other Type"}}),
            json!({"id": "i.notype", "attributes": {"name": "No Type"}}),
            json!("junk"),
            hostile,
        ],
        Some("/v1/me/library/songs?offset=25&limit=25"),
    );
    let page = parse_library_songs(&fixture, 25, 0, None).expect("parses");
    assert_eq!(page.songs.len(), 5);
    assert_eq!((page.unsupported, page.malformed), (1, 5));
    assert_eq!(page.next_offset, Some(25));
    let s = &page.songs[0];
    assert!(s.is_playable());
    assert_eq!(
        s.track.identity,
        TrackIdentity::Catalog(CatalogId::new("12345").expect("id"))
    );
    assert_eq!(
        s.track.library_id.as_ref().map(|l| l.as_str()),
        Some("i.abc")
    );
    assert_eq!(s.in_favorites, Some(true));
    assert_eq!(s.track.title.as_str(), "Mapped");
    assert_eq!(s.track.artist.as_str(), "Library Artist");
    assert_eq!(
        s.track.album.as_ref().map(|a| a.as_str()),
        Some("Library Album")
    );
    assert_eq!(s.track.duration_ms, Some(180_000));
    assert!(s.artwork.is_some());
    let u = &page.songs[1];
    assert!(!u.is_playable());
    assert!(matches!(u.track.identity, TrackIdentity::LibraryUpload(_)));
    assert_eq!(
        u.track.library_id.as_ref().map(|l| l.as_str()),
        Some("i.upload")
    );
    assert_eq!(page.songs[2].in_favorites, Some(false));
    let m = &page.songs[3];
    assert_eq!(m.in_favorites, None);
    assert_eq!(m.track.album, None);
    assert_eq!(m.track.duration_ms, None);
    assert_eq!(m.artwork, None);
    let h = &page.songs[4];
    assert_eq!(h.track.title.as_str(), "Title");
    assert_eq!(h.track.artist.as_str(), "Artist");
    // The mapping is never inferred from text or other fields: only playParams.catalogId maps.
    assert!(!page.songs[1].is_playable());
    // Same-route next with an older or repeated offset is dropped.
    for (offset, next) in [
        (25, "/v1/me/library/songs?offset=25"),
        (25, "/v1/me/library/songs?offset=10"),
        (0, "/v1/me/library/songs?offset=0"),
        (0, "/v1/me/library/albums?offset=25"),
        (0, "/v1/me/library/songs?offset=25&offset=30"),
        (0, "/v1/me/library/songs?offset=25&include=songs"),
        (0, "/v1/me/library/songs?limit=25"),
        (0, "/v1/me/library/songs?offset=25#x"),
        (0, "/v1/me/library/songs?offset=1000000001"),
        (
            0,
            "https://api.music.apple.com/v1/me/library/songs?offset=25",
        ),
        (0, "/v1/catalog/us/library/songs?offset=25"),
    ] {
        let page = parse_library_songs(
            &browse_page(vec![mapped.clone()], Some(next)),
            25,
            offset,
            None,
        )
        .expect("page survives");
        assert_eq!(page.next_offset, None, "{next} at {offset}");
        assert_eq!(page.songs.len(), 1);
    }
    let later = parse_library_songs(
        &browse_page(
            vec![mapped.clone()],
            Some("/v1/me/library/songs?l=en-US&limit=25&offset=30"),
        ),
        25,
        25,
        None,
    )
    .expect("parses");
    assert_eq!(later.next_offset, Some(30));
}

#[test]
fn playlist_details_keep_the_text_as_it_is_and_refuse_what_they_cannot_read() {
    let of = |attributes: Value| json!({"data": [{"id": "p.1", "type": "library-playlists", "attributes": attributes}]});
    let read = |attributes: Value| parse_library_playlist_details(&of(attributes), "p.1");
    let full = read(json!({
        "name": "Mine", "canEdit": true, "isPublic": true,
        "description": {"standard": " Two\nlines <b> "}
    }))
    .expect("parses");
    assert!(!format!("{full:?}").contains("Two"));
    assert_eq!((full.can_edit, full.is_public), (Some(true), Some(true)));
    assert_eq!(full.description.as_deref(), Some(" Two\nlines <b> "));
    let bare = read(json!({"name": "Mine"})).expect("parses");
    assert!(bare.can_edit.is_none() && bare.is_public.is_none() && bare.description.is_none());
    for bad in [
        json!({"description": "text"}),
        json!({"description": {"short": "text"}}),
        json!({"description": {"standard": 5}}),
        json!({"isPublic": "yes"}),
        json!({"canEdit": 1}),
    ] {
        assert!(read(bad.clone()).is_err(), "{bad}");
    }
    assert!(parse_library_playlist_details(&of(json!({})), "p.2").is_err());
    assert!(parse_library_playlist_details(&json!({"data": []}), "p.1").is_err());
}

/// What is read here goes back to Apple as the whole playlist, so nothing may be missing without an error.
#[test]
fn a_playlist_order_is_whole_or_an_error() {
    let song = |id: &str| json!({"id": id, "type": "library-songs", "attributes": {"playParams": {"catalogId": "9001"}}});
    let video = json!({"id": "i.v", "type": "library-music-videos"});
    let read = |value: Value| parse_library_playlist_order(&value, "p.1", 2, 0);
    let next = |offset: u32| format!("/v1/me/library/playlists/p.1/tracks?offset={offset}&limit=2");
    let page = read(json!({"data": [song("i.1"), video]  , "next": next(2), "meta": {"total": 5}}))
        .expect("parses");
    assert!(page.more);
    assert_eq!(page.total, Some(5));
    let kept: Vec<_> = page
        .entries
        .iter()
        .map(|e| (e.library_id.as_str(), e.video, e.catalog.is_some()))
        .collect();
    assert_eq!(kept, [("i.1", false, true), ("i.v", true, false)]);
    assert!(!read(json!({"data": [song("i.1")]})).expect("the end").more);
    let two = [song("i.1"), song("i.2")];
    assert!(
        !read(json!({"data": two, "meta": {"total": 2}}))
            .expect("the end")
            .more
    );
    assert!(read(json!({"data": []})).expect("empty").entries.is_empty());
    for bad in [
        json!({"data": two}),
        json!({"data": [song("i.1")], "meta": {"total": 2}}),
        json!({"data": two, "next": next(3)}),
        json!({"data": two, "next": next(1)}),
        json!({"data": two, "next": "/v1/me/library/playlists/p.2/tracks?offset=2&limit=2"}),
        json!({"data": two, "next": 7}),
        json!({"data": [], "next": next(0)}),
        json!({"data": [song("i.1"), {"id": "i.2", "type": "library-episodes"}]}),
        json!({"data": [song("i.1"), {"type": "library-songs"}]}),
        json!({"data": [song("i/1")]}),
        json!({"data": [5]}),
        json!({}),
    ] {
        assert!(read(bad.clone()).is_err(), "{bad}");
    }
}

#[test]
fn can_delete_is_known_only_from_a_boolean() {
    let of = |flag: Value| {
        let mut item = library_playlist_item("p.1", "Mine", true);
        item["attributes"]["canDelete"] = flag;
        let page = parse_library_playlists(&browse_page(vec![item], None), 25, 0, None);
        page.expect("parses").playlists[0].can_delete
    };
    assert_eq!(of(json!(true)), Some(true));
    assert_eq!(of(json!(false)), Some(false));
    assert_eq!(of(json!("true")), None);
    assert_eq!(of(Value::Null), None);
}

#[test]
fn library_playlists_parse_optional_flags_and_missing_fields() {
    let full = library_playlist_item("p.full", "Full Playlist", true);
    let minimal = library_playlist_item("p.min", "Minimal", false);
    let mut bad_flag = library_playlist_item("p.bad", "Bad Flag", false);
    bad_flag["attributes"]["canEdit"] = json!("yes");
    let mut bad_count = library_playlist_item("p.count", "Bad Count", false);
    bad_count["attributes"]["trackCount"] = json!(-1);
    let fixture = browse_page(
        vec![
            full,
            minimal,
            bad_flag,
            bad_count,
            json!({"id": "p.other", "type": "playlists", "attributes": {"name": "Catalog"}}),
            json!({"id": "p.notype"}),
            json!("junk"),
        ],
        Some("/v1/me/library/playlists?offset=25"),
    );
    let page = parse_library_playlists(&fixture, 25, 0, None).expect("parses");
    assert_eq!(page.playlists.len(), 2);
    assert_eq!((page.unsupported, page.malformed), (1, 4));
    assert_eq!(page.next_offset, Some(25));
    let p = &page.playlists[0];
    assert_eq!(p.library_id.as_str(), "p.full");
    assert_eq!(p.title.as_str(), "Full Playlist");
    assert_eq!(p.curator.as_ref().map(|c| c.as_str()), Some("Curator"));
    assert_eq!(p.can_edit, Some(true));
    assert_eq!(p.has_catalog, Some(false));
    assert_eq!(p.is_public, Some(true));
    assert_eq!(p.track_count, Some(42));
    assert_eq!(
        p.date_added.as_ref().map(|d| d.as_str()),
        Some("2026-12-01T10:00:00Z")
    );
    assert!(p.artwork.is_some());
    let m = &page.playlists[1];
    assert_eq!(m.title.as_str(), "Minimal");
    assert_eq!(
        (m.curator.is_none(), m.can_edit, m.has_catalog, m.is_public),
        (true, None, None, None)
    );
    assert_eq!(
        (m.date_added.is_none(), m.artwork.is_none(), m.track_count),
        (true, true, None)
    );
    let empty = parse_library_playlists(&browse_page(vec![], None), 25, 0, None).expect("parses");
    assert!(empty.playlists.is_empty() && empty.next_offset.is_none());
    assert_eq!(
        parse_library_playlists(&browse_page(vec![], None), 25, 0, None)
            .expect("parses")
            .malformed,
        0
    );
    let too_many: Vec<Value> = (0..=MAX_ITEMS)
        .map(|i| library_playlist_item(&format!("p.{i}"), "P", false))
        .collect();
    assert_eq!(
        parse_library_playlists(&browse_page(too_many, None), 25, 0, None),
        Err(AppleJsonError::TooManyItems)
    );
}

#[test]
fn library_albums_parse_cards_and_validate_their_next_route() {
    let mut full = library_album_item("l.full", "Full Album");
    full["attributes"]["artwork"] = json!({"url": ART});
    let mut minimal = json!({
        "id": "l.min", "type": "library-albums", "attributes": {"name": "Minimal Album"}
    });
    minimal["attributes"]["name"] = json!("Minimal Album");
    let mut bad_count = library_album_item("l.badcount", "Bad Count");
    bad_count["attributes"]["trackCount"] = json!("many");
    let fixture = browse_page(
        vec![
            full,
            minimal,
            library_album_item("l.two", "Second Album"),
            bad_count,
            json!({"id": "l.notid", "type": "library-albums", "attributes": {"artistName": "No Name"}}),
            json!({"id": "i.song", "type": "library-songs", "attributes": {"name": "Song"}}),
            json!({"id": "l.notype", "attributes": {"name": "No Type"}}),
            json!("junk"),
        ],
        Some("/v1/me/library/albums?offset=25&limit=25"),
    );
    let page = parse_library_albums(&fixture, 25, 0, None).expect("parses");
    assert_eq!(
        page.albums.len(),
        4,
        "a malformed optional count never discards a named album"
    );
    assert_eq!((page.unsupported, page.malformed), (1, 3));
    assert_eq!(page.albums[3].library_id.as_str(), "l.badcount");
    assert_eq!(page.albums[3].track_count, None);
    assert_eq!(page.next_offset, Some(25));
    let full = &page.albums[0];
    assert_eq!(full.library_id.as_str(), "l.full");
    assert_eq!(full.title.as_str(), "Full Album");
    assert_eq!(
        full.artist.as_ref().map(|artist| artist.as_str()),
        Some("Library Album Artist")
    );
    assert_eq!(full.track_count, Some(9));
    assert!(full.artwork.is_some());
    let minimal = &page.albums[1];
    assert_eq!(minimal.title.as_str(), "Minimal Album");
    assert_eq!(
        (minimal.artist.is_none(), minimal.track_count),
        (true, None)
    );
    assert_eq!(
        parse_library_albums(&browse_page(vec![], None), 25, 0, None)
            .expect("empty")
            .albums
            .len(),
        0
    );
    for next in [
        "/v1/me/library/albums?offset=25",
        "/v1/me/library/artists?offset=25",
        "/v1/me/library/albums?offset=10",
        "/v1/me/library/albums?offset=25#x",
    ] {
        let dropped = parse_library_albums(
            &browse_page(vec![library_album_item("l.one", "One")], Some(next)),
            25,
            25,
            None,
        )
        .expect("page survives");
        assert_eq!(dropped.next_offset, None, "{next}");
        assert_eq!(dropped.albums.len(), 1);
    }
    let later = parse_library_albums(
        &browse_page(
            vec![library_album_item("l.one", "One")],
            Some("/v1/me/library/albums?limit=25&offset=50&l=en-US"),
        ),
        25,
        25,
        None,
    )
    .expect("parses");
    assert_eq!(later.next_offset, Some(50));
    let too_many: Vec<Value> = (0..=MAX_ITEMS)
        .map(|i| library_album_item(&format!("l.{i}"), "Album"))
        .collect();
    assert_eq!(
        parse_library_albums(&browse_page(too_many, None), 25, 0, None),
        Err(AppleJsonError::TooManyItems)
    );
}

#[test]
fn library_artists_and_artist_albums_parse_typed_cards_and_clean_text() {
    let favorites = library_artist_item("r.one", "First Artist", Some(true));
    let unfavorited = library_artist_item("r.two", "Second Artist", Some(false));
    let minimal = library_artist_item("r.three", "Third Artist", None);
    let mut bad_flag = library_artist_item("r.bad", "Bad Flag", None);
    bad_flag["attributes"]["inFavorites"] = json!("yes");
    let mut no_name = library_artist_item("r.noname", "x", None);
    no_name["attributes"]
        .as_object_mut()
        .expect("attrs")
        .remove("name");
    let mut hostile = library_artist_item("r.hostile", "Ti\u{202e}tle\u{0}", None);
    hostile["attributes"]["inFavorites"] = json!(true);
    let fixture = browse_page(
        vec![
            favorites,
            unfavorited,
            minimal,
            hostile,
            bad_flag,
            no_name,
            json!({"id": "r.bad/id", "type": "library-artists", "attributes": {"name": "Bad Id"}}),
            json!({"id": "l.album", "type": "library-albums", "attributes": {"name": "Album"}}),
            json!({"id": "r.notype", "attributes": {"name": "No Type"}}),
            json!("junk"),
        ],
        Some("/v1/me/library/artists?offset=25"),
    );
    let page = parse_library_artists(&fixture, 25, 0, None).expect("parses");
    assert_eq!(
        page.artists.len(),
        5,
        "a malformed optional favorite flag keeps the named artist"
    );
    assert_eq!((page.unsupported, page.malformed), (1, 4));
    assert_eq!(page.artists[4].library_id.as_str(), "r.bad");
    assert_eq!(page.artists[4].in_favorites, None);
    assert_eq!(page.next_offset, Some(25));
    assert_eq!(page.artists[0].library_id.as_str(), "r.one");
    assert_eq!(page.artists[0].name.as_str(), "First Artist");
    assert_eq!(page.artists[0].in_favorites, Some(true));
    assert_eq!(page.artists[1].in_favorites, Some(false));
    assert_eq!(page.artists[2].in_favorites, None);
    assert_eq!(page.artists[3].name.as_str(), "Title");
    assert_eq!(
        parse_library_artists(&browse_page(vec![], None), 25, 0, None)
            .expect("empty")
            .artists
            .len(),
        0
    );
    for next in [
        "/v1/me/library/artists?offset=25",
        "/v1/me/library/albums?offset=25",
        "/v1/me/library/artists?offset=10",
    ] {
        let dropped = parse_library_artists(
            &browse_page(vec![library_artist_item("r.one", "One", None)], Some(next)),
            25,
            25,
            None,
        )
        .expect("page survives");
        assert_eq!(dropped.next_offset, None, "{next}");
        assert_eq!(dropped.artists.len(), 1);
    }
    let too_many: Vec<Value> = (0..=MAX_ITEMS)
        .map(|i| library_artist_item(&format!("r.{i}"), "Artist", None))
        .collect();
    // Library artists echo include=catalog in their next link: the link still pages when the echoed fixed filter
    // agrees, and a wrong or foreign include still drops only the cursor.
    for next in [
        "/v1/me/library/artists?include=catalog&offset=25&limit=25",
        "/v1/me/library/artists?offset=25&limit=25&include=catalog",
        "/v1/me/library/artists?include=%63atalog&offset=25&limit=25",
    ] {
        let page = parse_library_artists(
            &browse_page(vec![library_artist_item("r.one", "One", None)], Some(next)),
            25,
            0,
            None,
        )
        .expect("page survives");
        assert_eq!(page.next_offset, Some(25), "{next}");
    }
    for next in [
        "/v1/me/library/artists?include=editorialArtwork&offset=25&limit=25",
        "/v1/me/library/artists?include=catalog,catalog&offset=25&limit=25",
        "/v1/me/library/artists?include=catalog&limit=10&offset=25",
        "/v1/me/library/artists?include=catalog&include=catalog&offset=25",
    ] {
        let page = parse_library_artists(
            &browse_page(vec![library_artist_item("r.one", "One", None)], Some(next)),
            25,
            0,
            None,
        )
        .expect("page survives");
        assert_eq!(page.next_offset, None, "{next}");
    }
    // No other library read sends include=catalog, so an echoed include is not a valid next link for them.
    let songs = parse_library_songs(
        &browse_page(
            vec![],
            Some("/v1/me/library/songs?include=catalog&offset=25&limit=25"),
        ),
        25,
        0,
        None,
    )
    .expect("page survives");
    assert_eq!(songs.next_offset, None);
    assert_eq!(
        parse_library_artists(&browse_page(too_many, None), 25, 0, None),
        Err(AppleJsonError::TooManyItems)
    );

    // The artist albums relationship returns library album cards and only follows a next link for the same artist.
    let albums = parse_library_artist_albums(
        &browse_page(
            vec![
                library_album_item("l.one", "Artist Album"),
                json!({"id": "p.other", "type": "library-playlists", "attributes": {"name": "Other"}}),
                json!({"id": "l.bad", "type": "library-albums", "attributes": {"name": ""}}),
            ],
            Some("/v1/me/library/artists/r.one/albums?offset=25&limit=25"),
        ),
        "r.one",
        25,
        0,
        None,
    )
    .expect("parses");
    assert_eq!(albums.albums.len(), 1);
    assert_eq!(albums.albums[0].library_id.as_str(), "l.one");
    assert_eq!((albums.unsupported, albums.malformed), (1, 1));
    assert_eq!(albums.next_offset, Some(25));
    for next in [
        "/v1/me/library/artists/r.two/albums?offset=25",
        "/v1/me/library/artists/r.one/albums?offset=10",
        "/v1/me/library/artists/r.one/albums?offset=25&include=tracks",
    ] {
        let dropped = parse_library_artist_albums(
            &browse_page(vec![library_album_item("l.one", "Album")], Some(next)),
            "r.one",
            25,
            25,
            None,
        )
        .expect("page survives");
        assert_eq!(dropped.next_offset, None, "{next}");
    }
}

#[test]
fn real_library_album_shapes_with_optional_fields_and_meta_total_parse() {
    // Apple's documented response includes releaseDate, genreNames, artwork, playParams and meta.total, and may omit
    // trackCount or send it as a numeric string. None of those discard the album.
    let fixture = json!({
        "meta": {"total": 1245},
        "data": [
            {
                "id": "l.sticiFl", "type": "library-albums", "href": "/v1/me/library/albums/l.sticiFl",
                "attributes": {
                    "name": "Bronco", "artistName": "Orville Peck", "releaseDate": "2022-02-11",
                    "genreNames": ["Country"], "artwork": {"url": ART, "width": 1200, "height": 1200},
                    "playParams": {"id": "l.sticiFl", "kind": "album", "isLibrary": true},
                    "dateAdded": "2022-08-06T02:18:57Z"
                }
            },
            {
                "id": "l.strcount", "type": "library-albums",
                "attributes": {"name": "String Count", "artistName": "Artist", "trackCount": "10"}
            },
            {
                "id": "l.floatcount", "type": "library-albums",
                "attributes": {"name": "Float Count", "trackCount": 10.0, "releaseDate": null}
            }
        ]
    });
    let page = parse_library_albums(&fixture, 25, 0, None).expect("parses");
    assert_eq!(page.total, Some(1245));
    assert_eq!(page.albums.len(), 3);
    assert_eq!((page.unsupported, page.malformed), (0, 0));
    assert_eq!(page.albums[0].title.as_str(), "Bronco");
    assert_eq!(
        page.albums[0].artist.as_ref().map(|a| a.as_str()),
        Some("Orville Peck")
    );
    assert_eq!(page.albums[0].track_count, None);
    assert!(page.albums[0].artwork.is_some());
    assert_eq!(page.albums[1].track_count, Some(10));
    assert_eq!(page.albums[2].track_count, Some(10));
}

#[test]
fn library_artist_catalog_relationship_artwork_and_editorial_artwork_parse() {
    let artist = json!({
        "id": "r.one", "type": "library-artists",
        "attributes": {"name": "Orville Peck", "inFavorites": false},
        "relationships": {"catalog": {"data": [{"id": "cat", "type": "artists",
            "attributes": {"name": "Orville Peck", "artwork": {"url": ART}}}]}}
    });
    let page = parse_library_artists(
        &json!({"meta": {"total": 10}, "data": [artist]}),
        25,
        0,
        None,
    )
    .expect("parses");
    assert_eq!(page.total, Some(10));
    assert_eq!(
        page.artists[0].artwork.as_ref().map(|a| a.as_template()),
        Some(ART)
    );

    let page = parse_artist_page(&json!({"data": [{
        "id": "412778295", "type": "artists",
        "attributes": {
            "name": "Ariana Grande",
            "artwork": {"url": ART},
            "editorialArtwork": {
                "centeredFullscreenBackground": {"url": ART},
                "musicContentColorLogoTrimmed": {"dictionary": {"url": ART}}
            }
        }
    }]}))
    .expect("parses artist");
    assert_eq!(page.banner.as_ref().map(|a| a.as_template()), Some(ART));
    assert_eq!(page.logo.as_ref().map(|a| a.as_template()), Some(ART));
    // A hostile URL in the optional editorial fields is ignored; ordinary artwork and the name survive.
    let hostile = parse_artist_page(&json!({"data": [{
        "id": "412778295", "type": "artists",
        "attributes": {
            "name": "Ariana Grande", "artwork": {"url": ART},
            "editorialArtwork": {
                "centeredFullscreenBackground": {"url": "https://evil.example/x.jpg"},
                "bannerUber": {"url": "https://is1-ssl.mzstatic.com/a.jpg"},
                "musicContentColorLogoTrimmed": "bad"
            }
        }
    }]}))
    .expect("parses artist");
    assert!(
        hostile.banner.is_some(),
        "falls through to bannerUber when the first entry is unusable"
    );
    assert_eq!(hostile.logo, None);
}

#[test]
fn an_apple_wordmark_template_that_ends_in_jpg_resolves_to_the_transparent_png() {
    // Apple sends the artist wordmark as a plain `{w}x{h}bb.jpg` template. The same rendition with a `.png` ending is the
    // transparent logo, so the page must ask for that and not drop the wordmark.
    const LOGO: &str =
        "https://is1-ssl.mzstatic.com/image/thumb/lPXHgVOK2LRp_AkQZj_K8A/{w}x{h}bb.jpg";
    const BANNER: &str = "https://is1-ssl.mzstatic.com/image/thumb/aBannerId/{w}x{h}{c}.{f}";
    let page = parse_artist_page(&json!({"data": [{
        "id": "159260351", "type": "artists",
        "attributes": {
            "name": "Taylor Swift", "artwork": {"url": ART},
            "editorialArtwork": {
                "centeredFullscreenBackground": {"url": BANNER},
                "musicContentColorLogoTrimmed": {"url": LOGO}
            }
        }
    }]}))
    .expect("parses artist");
    let logo = page.logo.expect("the wordmark is kept");
    assert_eq!(
        logo.resolve_editorial(800, 240, true).as_deref(),
        Some("https://is1-ssl.mzstatic.com/image/thumb/lPXHgVOK2LRp_AkQZj_K8A/800x240bb.png")
    );
    // The banner stays a JPEG and the plain jpg request for the same template is unchanged.
    assert_eq!(
        logo.resolve_editorial(1200, 420, false).as_deref(),
        Some("https://is1-ssl.mzstatic.com/image/thumb/lPXHgVOK2LRp_AkQZj_K8A/1200x420bb.jpg")
    );
    let banner = page.banner.expect("the banner is kept");
    assert_eq!(
        banner.resolve_editorial(1200, 420, false).as_deref(),
        Some("https://is1-ssl.mzstatic.com/image/thumb/aBannerId/1200x420bb.jpg")
    );
}

#[test]
fn favorite_tracks_follow_the_next_route_of_whichever_playlist_the_helper_found() {
    let song = |next: &str| json!({"data": [], "next": next});
    let next = |next: &str| {
        parse_favorite_tracks(&song(next), 25, 0, None)
            .expect("parses")
            .next_offset
    };
    assert_eq!(
        next("/v1/me/library/playlists/p.fav/tracks?offset=25"),
        Some(25)
    );
    // Without entries nothing says that the list goes on, whatever the link looks like.
    for bad in [
        "/v1/me/library/playlists/../tracks?offset=25",
        "/v1/me/library/songs?offset=25",
        "https://example.com/v1/me/library/playlists/p.fav/tracks?offset=25",
    ] {
        assert_eq!(next(bad), None, "{bad}");
    }
}

#[test]
fn favorite_tracks_go_on_behind_the_last_entry_until_apples_total_or_an_empty_page() {
    let page = |entries: usize, offset: u32, next: Value, total: Value| {
        let mut data = vec![lib_song_item("i.one", "Loved", None); entries];
        // An entry that is not shown still takes up a place in Apple's list.
        if let Some(last) = data.last_mut() {
            last["type"] = json!("library-music-videos");
        }
        let body = json!({"data": data, "next": next, "meta": {"total": total}});
        let page = parse_favorite_tracks(&body, 25, offset, None).expect("parses");
        (page.next_offset, page.total)
    };
    let odd = json!("/v1/me/library/playlists/p.fav/tracks?offset=50&unknown=1");
    assert_eq!(page(25, 25, Value::Null, json!(812)), (Some(50), Some(812)));
    assert_eq!(page(25, 25, odd, json!(812)), (Some(50), Some(812)));
    assert_eq!(page(24, 25, Value::Null, Value::Null), (Some(49), None));
    assert_eq!(page(12, 800, Value::Null, json!(812)), (None, Some(812)));
    assert_eq!(page(0, 812, Value::Null, Value::Null), (None, None));
}

#[test]
fn an_upload_without_an_artist_is_listed_with_an_empty_one() {
    let mut missing = lib_song_item("i.missing", "No Artist Field", None);
    missing["attributes"]
        .as_object_mut()
        .expect("attrs")
        .remove("artistName");
    let mut empty = lib_song_item("i.empty", "Empty Artist", None);
    empty["attributes"]["artistName"] = json!("");
    let mut null = lib_song_item("i.null", "Null Artist", None);
    null["attributes"]["artistName"] = Value::Null;
    let mut broken = lib_song_item("i.broken", "Broken Artist", None);
    broken["attributes"]["artistName"] = json!(7);
    let page = parse_library_songs(
        &browse_page(vec![missing, empty, null, broken], None),
        0,
        0,
        None,
    )
    .expect("parses");
    assert_eq!((page.songs.len(), page.malformed), (3, 1));
    assert!(
        page.songs
            .iter()
            .all(|s| s.track.artist.as_str().is_empty())
    );
}
