use super::*;

#[test]
fn track_pages_preserve_order_duplicates_and_validate_each_route() {
    let items = vec![
        song("1001", "First"),
        song("1001", "First Again"),
        lib_song_item("i.abc", "Mapped", Some("2002")),
        json!({"id": "songs", "type": "songs", "attributes": {"name": "No Params", "artistName": "A"}}),
        json!({"id": "v", "type": "music-videos", "attributes": {"name": "Video"}}),
        json!("junk"),
    ];
    type Parser =
        fn(&Value, &str, &str, u8, u32, Option<&str>) -> Result<TrackPage, AppleJsonError>;
    let parsers: Vec<(&str, Parser, &str, &str, &str, &str)> = vec![
        (
            "library playlist",
            |v, _sf, id, limit, off, lang| parse_library_playlist_tracks(v, id, limit, off, lang),
            "/v1/me/library/playlists/p.1/tracks",
            "/v1/me/library/playlists/p.2/tracks",
            "",
            "p.1",
        ),
        (
            "library album",
            |v, _sf, id, limit, off, lang| parse_library_album_tracks(v, id, limit, off, lang),
            "/v1/me/library/albums/l.1/tracks",
            "/v1/me/library/albums/l.2/tracks",
            "",
            "l.1",
        ),
        (
            "catalog playlist",
            |v, sf, id, limit, off, lang| {
                parse_catalog_playlist_tracks(v, sf, id, limit, off, lang)
            },
            "/v1/catalog/us/playlists/pl.1/tracks",
            "/v1/catalog/gb/playlists/pl.1/tracks",
            "us",
            "pl.1",
        ),
        (
            "catalog album",
            |v, sf, id, limit, off, lang| parse_catalog_album_tracks(v, sf, id, limit, off, lang),
            "/v1/catalog/us/albums/alb.1/tracks",
            "/v1/catalog/gb/albums/alb.1/tracks",
            "us",
            "alb.1",
        ),
    ];
    for (name, parse, route, other_route, storefront, id) in parsers {
        let next = format!("{route}?offset=25&limit=25");
        let page = parse(
            &browse_page(items.clone(), Some(&next)),
            storefront,
            id,
            25,
            0,
            None,
        )
        .expect("parses");
        assert_eq!(page.tracks.len(), 3, "{name}");
        assert_eq!(
            (page.unplayable, page.unsupported, page.malformed),
            (1, 1, 1),
            "{name}"
        );
        assert_eq!(page.next_offset, Some(25), "{name}");
        assert!(
            matches!(&page.tracks[0], BrowseTrack::Catalog(s) if s.track.title.as_str() == "First"),
            "{name}"
        );
        assert!(
            matches!(&page.tracks[1], BrowseTrack::Catalog(s) if s.track.title.as_str() == "First Again"),
            "{name}: duplicate kept"
        );
        assert!(
            matches!(&page.tracks[2], BrowseTrack::Library(s) if s.is_playable()),
            "{name}"
        );
        let wrong = format!("{other_route}?offset=25");
        let wrong_page = parse(
            &browse_page(items.clone(), Some(&wrong)),
            storefront,
            id,
            25,
            0,
            None,
        )
        .expect("parses");
        assert_eq!(wrong_page.next_offset, None, "{name}: wrong route");
        assert_eq!(wrong_page.tracks.len(), 3, "{name}");
        let repeated = parse(
            &browse_page(items.clone(), Some(&next)),
            storefront,
            id,
            25,
            25,
            None,
        )
        .expect("parses");
        assert_eq!(repeated.next_offset, None, "{name}: repeated offset");
        let empty = parse(&browse_page(vec![], None), storefront, id, 25, 0, None).expect("parses");
        assert!(
            empty.tracks.is_empty() && empty.next_offset.is_none(),
            "{name}: empty"
        );
        let too_many: Vec<Value> = (0..=MAX_ITEMS).map(|_| song("1", "A")).collect();
        assert_eq!(
            parse(&browse_page(too_many, None), storefront, id, 25, 0, None),
            Err(AppleJsonError::TooManyItems),
            "{name}: bound"
        );
        assert_eq!(
            parse(&json!({"data": "x"}), storefront, id, 25, 0, None),
            Err(AppleJsonError::WrongShape),
            "{name}: malformed root"
        );
    }
}

#[test]
fn playlist_tracks_keep_genres_when_apple_supplies_them() {
    let mut catalog = song("1001", "Catalog song");
    catalog["attributes"]["genreNames"] = json!(["Electronic", "Music"]);
    let mut library = lib_song_item("i.abc", "Library song", Some("2002"));
    library["attributes"]["genreNames"] = json!([" Samba ", "SAMBA", "Brazilian", 2, null]);
    let no_genre = lib_song_item("i.def", "No genre", None);
    let page = parse_library_playlist_tracks(
        &browse_page(vec![catalog, library, no_genre], None),
        "p.1",
        25,
        0,
        None,
    )
    .expect("parses");
    assert!(matches!(&page.tracks[0], BrowseTrack::Catalog(song)
        if song.genre_names.iter().map(|genre| genre.as_str()).eq(["Electronic"])));
    assert!(matches!(&page.tracks[1], BrowseTrack::Library(song)
        if song.genre_names.iter().map(|genre| genre.as_str()).eq(["Samba", "Brazilian"])));
    assert!(matches!(&page.tracks[2], BrowseTrack::Library(song) if song.genre_names.is_empty()));
}
