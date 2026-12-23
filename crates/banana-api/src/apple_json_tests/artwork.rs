use super::*;

#[test]
fn unusable_artwork_costs_the_art_not_the_song() {
    let long = format!(
        "https://is1.mzstatic.com/{}",
        "a".repeat(MAX_ARTWORK_URL_BYTES)
    );
    for url in [
        json!("http://is1-ssl.mzstatic.com/a.jpg"),
        json!("https://mzstatic.com/a.jpg"),
        json!("https://evil.com/a.jpg"),
        json!("https://mzstatic.com.evil.com/a.jpg"),
        json!("https://evil.com/.mzstatic.com/a.jpg"),
        json!("https://user@is1.mzstatic.com/a.jpg"),
        json!("https://is1.mzstatic.com:8443/a.jpg"),
        json!("https://IS1.mzstatic.com/a.jpg"),
        json!("https://is1.mzstatic.com/a b.jpg"),
        json!("https://is1.mzstatic.com/a\u{0}.jpg"),
        json!("https://is1.mzstatic.com/{x}.jpg"),
        json!("https://is1.mzstatic.com/{w.jpg"),
        json!("https://is1.mzstatic.com/w}.jpg"),
        json!("https://is1.mzstatic.com/{"),
        json!("javascript:alert(1)"),
        json!("data:image/png;base64,AAAA"),
        json!("//is1.mzstatic.com/a.jpg"),
        json!(long),
        json!(5),
        json!(null),
    ] {
        let artwork = json!({"url": url});
        let list = only(vec![song_changed("artwork", Some(artwork))]);
        assert_eq!(list.songs.len(), 1, "the song stays for {url}");
        assert_eq!(list.songs[0].artwork, None, "accepted artwork {url}");
    }
    for shape in [
        json!("https://is1.mzstatic.com/a.jpg"),
        json!([]),
        json!({"width": 1}),
    ] {
        let list = only(vec![song_changed("artwork", Some(shape))]);
        assert_eq!(
            (list.songs.len(), list.songs[0].artwork.is_none()),
            (1, true)
        );
    }
}

#[test]
fn browse_artwork_fixtures_keep_valid_templates_and_drop_hostile_urls() {
    let hostile = "https://evil.example/a.jpg";
    let mut song_bad = song("2", "Bad Song");
    song_bad["attributes"]["artwork"] = json!({"url": hostile});
    let mut lib_song_bad = lib_song_item("i.bad", "Bad Library Song", None);
    lib_song_bad["attributes"]["artwork"] = json!({"url": hostile});
    let mut album_bad = catalog_album_item("al.bad", "Bad Album");
    album_bad["attributes"]["artwork"] = json!({"url": "http://a.mzstatic.com/{w}x{h}.jpg"});
    let mut lib_album_good = library_album_item("l.good", "Library Album Good");
    lib_album_good["attributes"]["artwork"] = json!({"url": ART});
    let mut lib_album_bad = library_album_item("l.bad", "Bad Library Album");
    lib_album_bad["attributes"]["artwork"] = json!({"url": hostile});
    let mut playlist_bad = catalog_playlist_item("pl.bad", "Bad Playlist");
    playlist_bad["attributes"]["artwork"] = json!({"url": hostile});
    let mut lib_playlist_bad = library_playlist_item("p.bad", "Bad Library Playlist", false);
    lib_playlist_bad["attributes"]["artwork"] = json!({"url": hostile});
    let fixture = json!({"data": [
        song("1", "Catalog Good"),
        song_bad,
        lib_song_item("i.good", "Library Good", Some("2002")),
        lib_song_bad,
        catalog_album_item("al.good", "Album Good"),
        album_bad,
        lib_album_good,
        lib_album_bad,
        catalog_playlist_item("pl.good", "Playlist Good"),
        playlist_bad,
        library_playlist_item("p.good", "Library Playlist Good", true),
        lib_playlist_bad,
    ]});
    let page =
        parse_recommendation_contents(&fixture, "rec.1", 10, 0, None).expect("mixed artwork page");
    assert_eq!(page.items.len(), 12);
    assert_eq!((page.unsupported, page.malformed), (0, 0));
    for (index, item) in page.items.iter().enumerate() {
        let artwork = match item {
            BrowseItem::Song(song) => song.artwork.as_ref(),
            BrowseItem::LibrarySong(song) => song.artwork.as_ref(),
            BrowseItem::Album(album) => album.artwork.as_ref(),
            BrowseItem::LibraryAlbum(album) => album.artwork.as_ref(),
            BrowseItem::Playlist(playlist) => playlist.artwork.as_ref(),
            BrowseItem::LibraryPlaylist(playlist) => playlist.artwork.as_ref(),
            BrowseItem::Station(station) => station.artwork.as_ref(),
        };
        if index % 2 == 0 {
            assert_eq!(
                artwork.map(|art| art.as_template()),
                Some(ART),
                "valid artwork at {index}"
            );
        } else {
            assert_eq!(
                artwork, None,
                "hostile artwork is dropped, not the item, at {index}"
            );
        }
    }
}
