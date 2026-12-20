use super::*;

#[test]
fn a_catalog_search_reads_songs_artists_albums_and_playlists() {
    let value = json!({
        "results": {
            "songs": {"href": "/v1/catalog/us/search?types=songs", "data": [song("901", "His World")]},
            "artists": {"data": [artist_item("4466387", "Crush 40"), {"id": "x", "type": "artists"}]},
            "albums": {"data": [
                album_item("1105573547", "Gotta Go Fast", "2016-05-20"),
                album_item("1105573548", "Undated", "soon"),
                {"id": "1105573549", "type": "albums", "attributes": {}},
                {"id": "1105573550", "type": "playlists", "attributes": {"name": "Wrong bucket"}}
            ]},
            "playlists": {"data": [playlist_item("pl.2b0e6e332fdf4b7a91164da3162127b5", "Sonic Essentials")]},
            "music-videos": {"data": [{"id": "1", "type": "music-videos"}]}
        },
        "meta": {"results": {"order": ["songs", "artists", "albums", "playlists", "music-videos"]}}
    });
    let page = parse_search_all(&value).expect("parses");
    assert_eq!(page.songs.len(), 1);
    assert_eq!(page.songs[0].track.title.as_str(), "His World");
    assert_eq!(
        page.artists
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>(),
        ["Crush 40"]
    );
    assert!(page.artists[0].artwork.is_some());
    assert_eq!(
        page.albums
            .iter()
            .map(|a| (a.title.as_str(), a.year, a.track_count))
            .collect::<Vec<_>>(),
        [
            ("Gotta Go Fast", Some(2016), Some(12)),
            ("Undated", None, Some(12))
        ]
    );
    assert_eq!(page.playlists.len(), 1);
    assert_eq!(page.playlists[0].title.as_str(), "Sonic Essentials");
    assert_eq!(
        page.playlists[0].curator.as_ref().map(|c| c.as_str()),
        Some("Apple Music Gaming")
    );
    // The broken artist, the nameless album and the playlist in the album bucket are counted, not shown.
    assert_eq!(page.malformed, 3);
    // The text form parses the same way.
    assert_eq!(parse_search_all_str(&value.to_string()), Ok(page));
}

#[test]
fn a_catalog_search_with_missing_buckets_is_empty_and_a_wrong_shape_is_refused() {
    for empty in [
        json!({"results": {}}),
        json!({"results": {"songs": null, "albums": null}}),
    ] {
        assert_eq!(
            parse_search_all(&empty),
            Ok(SearchPage::default()),
            "{empty}"
        );
    }
    for bad in [
        json!({}),
        json!({"results": []}),
        json!({"results": {"artists": []}}),
        json!({"results": {"albums": {"data": {}}}}),
        json!({"results": {"playlists": {"href": "x"}}}),
    ] {
        assert!(parse_search_all(&bad).is_err(), "{bad}");
    }
    let many: Vec<Value> = (0..=MAX_ITEMS)
        .map(|i| artist_item(&format!("{}", 1000 + i), "A"))
        .collect();
    assert_eq!(
        parse_search_all(&json!({"results": {"artists": {"data": many}}})),
        Err(AppleJsonError::TooManyItems)
    );
}
