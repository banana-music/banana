use super::*;
use banana_apple::protocol::FavoriteKind;

/// A catalog search answer with every kind: three songs, two artists (the second without artwork), two albums (the
/// second without a usable release date), one playlist and one album without a name, which is malformed. At most
/// `limit` of each kind, as Apple answers.
fn search_all_data(limit: u8) -> Value {
    let take =
        |items: Vec<Value>| -> Vec<Value> { items.into_iter().take(limit as usize).collect() };
    let art = |name: &str| json!({"url": template(name, Art::Own), "width": 1000, "height": 1000});
    let songs = take(
        ["s1", "s2", "s3"]
            .iter()
            .map(|id| {
                let mut item = song(&id.replace('s', "90"));
                item["attributes"]["artwork"] = art(&format!("search-{id}"));
                // One dated song: the page shows its year, and none for the others.
                if *id == "s1" {
                    item["attributes"]["releaseDate"] = json!("2012-03-04");
                }
                item
            })
            .collect(),
    );
    let artists = take(vec![
        json!({"id": "4466387", "type": "artists", "attributes": {"name": "Crush 40", "artwork": art("search-a1")}}),
        json!({"id": "4466388", "type": "artists", "attributes": {"name": "Crushed"}}),
    ]);
    let albums = take(vec![
        json!({"id": "1105573547", "type": "albums", "attributes": {"name": "Gotta Go Fast",
            "artistName": "NateWantsToBattle", "releaseDate": "2016-05-20", "trackCount": 12, "artwork": art("search-al1")}}),
        json!({"id": "1105573548", "type": "albums", "attributes": {"name": "Undated", "artistName": "Someone",
            "releaseDate": "soon", "artwork": art("search-al2")}}),
        json!({"id": "1105573549", "type": "albums", "attributes": {"artistName": "Nameless"}}),
    ]);
    let playlists = take(vec![
        json!({"id": "pl.2b0e6e332fdf4b7a91164da3162127b5", "type": "playlists", "attributes": {"name": "Sonic Essentials",
            "curatorName": "Apple Music Gaming", "artwork": art("search-pl1")}}),
    ]);
    json!({"results": {
        "songs": {"data": songs},
        "artists": {"data": artists},
        "albums": {"data": albums},
        "playlists": {"data": playlists},
        "music-videos": {"data": [{"id": "1", "type": "music-videos"}]}
    }})
}

const FAKE_ALBUM_ART: &str = "https://example.invalid/{w}x{h}bb.jpg";

fn lib_song(id: &str, name: &str, catalog_id: Option<&str>) -> Value {
    let mut play = json!({"kind": "song", "id": id, "isLibrary": true});
    if let Some(catalog) = catalog_id {
        play["catalogId"] = json!(catalog);
    }
    json!({
        "id": id,
        "type": "library-songs",
        "attributes": {
            "name": name,
            "artistName": "Library Artist",
            "albumName": "Library Album",
            "durationInMillis": 180_000,
            "playParams": play
        }
    })
}

/// One page of the `p.mine` playlist. An empty id stands for a song that is only in the library.
fn mine_page(ids: &[String], library: &[String], limit: u8, offset: u32) -> Value {
    let end = offset as usize + usize::from(limit);
    let data: Vec<_> = ids
        .iter()
        .enumerate()
        .skip(offset as usize)
        .take(usize::from(limit))
        .map(|(at, id)| {
            let catalog = (!id.is_empty()).then_some(id.as_str());
            let id = library
                .get(at)
                .cloned()
                .unwrap_or_else(|| format!("i.m{at}"));
            if id.starts_with("i.v") {
                return json!({"id": id, "type": "library-music-videos", "attributes": {"name": "Video"}});
            }
            lib_song(&id, "Mine", catalog)
        })
        .collect();
    let mut page = json!({"data": data});
    if end < ids.len() {
        page["next"] = json!(format!(
            "/v1/me/library/playlists/p.mine/tracks?offset={end}&limit={limit}"
        ));
    }
    page
}

/// The kind label, page limit and offset of a fake browse command.
fn browse_kind(request: &BrowseRequest) -> (&'static str, u8, u32) {
    let page = match request {
        BrowseRequest::Recommendations(page) => ("recommendations", page),
        BrowseRequest::RecommendationContents { page, .. } => ("recommendationContents", page),
        BrowseRequest::RecentPlayed(page) => ("recentPlayed", page),
        BrowseRequest::RecentTracks(page) => ("recentTracks", page),
        BrowseRequest::HeavyRotation(page) => ("heavyRotation", page),
        BrowseRequest::RecentlyAdded(page) => ("recentlyAdded", page),
        BrowseRequest::LibrarySongs(page) => ("librarySongs", page),
        BrowseRequest::LibraryAlbums(page) => ("libraryAlbums", page),
        BrowseRequest::LibraryArtists(page) => ("libraryArtists", page),
        BrowseRequest::LibraryPlaylists(page) => ("libraryPlaylists", page),
        BrowseRequest::FavoriteTracks(page) => ("favoriteTracks", page),
        BrowseRequest::LibraryPlaylistTracks { page, .. } => ("libraryPlaylistTracks", page),
        BrowseRequest::LibraryAlbumTracks { page, .. } => ("libraryAlbumTracks", page),
        BrowseRequest::LibraryArtistAlbums { page, .. } => ("libraryArtistAlbums", page),
        BrowseRequest::CatalogArtistAlbums { page, .. } => ("catalogArtistAlbums", page),
        BrowseRequest::CatalogAlbumTracks { page, .. } => ("catalogAlbumTracks", page),
        BrowseRequest::CatalogPlaylistTracks { page, .. } => ("catalogPlaylistTracks", page),
        BrowseRequest::Genres { page, .. } => ("genres", page),
        BrowseRequest::Charts { page, .. } => ("charts", page),
    };
    (page.0, page.1.limit, page.1.offset)
}

/// Adds a valid mzstatic artwork template to a synthetic browse item when the test asked for browse art.
fn with_browse_art(mut item: Value, name: &str, art: Art) -> Value {
    if let Some(url) = template(name, art) {
        item["attributes"]["artwork"] = json!({"url": url});
    }
    item
}

fn browse_album_value(id: &str, name: &str, artist: &str, count: Option<u32>, art: Art) -> Value {
    let mut attributes = json!({"name": name, "artistName": artist});
    if let Some(count) = count {
        attributes["trackCount"] = json!(count);
    }
    with_browse_art(
        json!({"id": id, "type": "library-albums", "attributes": attributes}),
        &format!("browse-{id}"),
        art,
    )
}

/// Synthetic typed page data for one fake browse read.
fn browse_data(request: &BrowseRequest, art: Art, artist_art: Art, shelves: usize) -> Value {
    match request {
        BrowseRequest::Recommendations(page) if page.offset == 0 && shelves > 0 => {
            let data: Vec<Value> = (0..shelves)
                .map(|shelf| {
                    let items: Vec<Value> = (0..MAX_APPLE_SHELF_ITEMS)
                        .map(|item| {
                            with_browse_art(
                                json!({
                                    "id": format!("pl.{shelf}.{item}"),
                                    "type": "playlists",
                                    "attributes": {"name": format!("Playlist {shelf}-{item}"), "trackCount": item + 1}
                                }),
                                &format!("browse-pl.{shelf}.{item}"),
                                art,
                            )
                        })
                        .collect();
                    json!({
                        "id": format!("rec.s{shelf}"),
                        "type": "personal-recommendation",
                        "attributes": {"title": {"stringForDisplay": format!("Shelf {shelf}")}},
                        "relationships": {"contents": {"data": items}}
                    })
                })
                .collect();
            json!({"data": data})
        }
        BrowseRequest::LibrarySongs(page) if page.offset == 0 => json!({
            "next": "/v1/me/library/songs?offset=25&limit=25",
            "data": [
                with_browse_art(lib_song("i.one", "Mapped One", Some("101")), "browse-i.one", art),
                with_browse_art(lib_song("i.upload", "Upload Only", None), "browse-i.upload", art)
            ]
        }),
        BrowseRequest::LibrarySongs(page) if page.offset < 2000 => {
            let next = page.offset + 25;
            json!({
                "next": format!("/v1/me/library/songs?offset={next}&limit=25"),
                "data": [with_browse_art(lib_song(&format!("i.s{}", page.offset), "Mapped Two", Some("102")), &format!("browse-i.s{}", page.offset), art)]
            })
        }
        BrowseRequest::LibrarySongs(_) => json!({
            "data": [lib_song("i.two", "Mapped Two", Some("102"))]
        }),
        BrowseRequest::RecentPlayed(_) => {
            let album_art =
                template("recent-album", art).unwrap_or_else(|| FAKE_ALBUM_ART.to_owned());
            json!({
                "data": [
                    {
                        "id": "al.100",
                        "type": "albums",
                        "attributes": {"name": "Recent Album", "artistName": "Album Artist", "trackCount": 12, "artwork": {"url": album_art}}
                    },
                    {
                        "id": "p.recent",
                        "type": "library-playlists",
                        "attributes": {"name": "Recent List", "curatorName": "Library"}
                    }
                ]
            })
        }
        BrowseRequest::LibraryAlbums(page) if page.offset == 0 => json!({
            "next": "/v1/me/library/albums?offset=25&limit=25",
            "data": [
                browse_album_value("l.one", "Library Album One", "Album Artist", Some(10), art),
                browse_album_value("l.two", "Library Album Two", "Second Artist", Some(4), art)
            ]
        }),
        BrowseRequest::LibraryAlbums(_) => json!({
            "data": [
                browse_album_value("l.three", "Library Album Three", "Third Artist", None, art)
            ]
        }),
        BrowseRequest::LibraryArtists(page) if page.offset == 0 => {
            let mut one = json!({"id": "r.one", "type": "library-artists", "attributes": {"name": "Library Artist One", "inFavorites": true}});
            if let Some(url) = template("browse-artist-one", artist_art) {
                one["relationships"] = json!({"catalog": {"data": [{"id": "9000", "type": "artists", "attributes": {"name": "Library Artist One", "artwork": {"url": url}}}]}});
            }
            json!({
                "next": "/v1/me/library/artists?offset=25&limit=25",
                "data": [
                    one,
                    {"id": "r.two", "type": "library-artists", "attributes": {"name": "Library Artist Two"}}
                ]
            })
        }
        BrowseRequest::LibraryArtists(_) => json!({
            "data": [
                {"id": "r.three", "type": "library-artists", "attributes": {"name": "Library Artist Three"}}
            ]
        }),
        BrowseRequest::LibraryArtistAlbums { id, page } if page.offset == 0 => json!({
            "next": format!("/v1/me/library/artists/{id}/albums?offset=25&limit=25"),
            "data": [
                browse_album_value("l.one", "Library Album One", "Album Artist", Some(10), art),
                browse_album_value("l.two", "Library Album Two", "Album Artist", Some(4), art)
            ]
        }),
        BrowseRequest::LibraryArtistAlbums { .. } => json!({
            "data": [
                browse_album_value("l.three", "Library Album Three", "Album Artist", None, art)
            ]
        }),
        BrowseRequest::LibraryAlbumTracks { id, .. } if id == "l.one" => json!({
            "data": [
                with_browse_art(lib_song("i.a1", "Mapped Album Track", Some("401")), "browse-i.a1", art),
                with_browse_art(lib_song("i.aup", "Upload Album Track", None), "browse-i.aup", art)
            ]
        }),
        BrowseRequest::LibraryAlbumTracks { .. } => json!({
            "data": [lib_song("i.a2", "Other Album Track", Some("402"))]
        }),
        BrowseRequest::LibraryPlaylists(page) => {
            let data = json!([
                with_browse_art(
                    json!({"id": "p.lib1", "type": "library-playlists", "attributes": {"name": "Road trip", "curatorName": "Me"}}),
                    "browse-p.lib1",
                    art
                ),
                with_browse_art(
                    json!({"id": "p.lib2", "type": "library-playlists", "attributes": {"name": "Focus", "trackCount": 3}}),
                    "browse-p.lib2",
                    art
                )
            ]);
            if page.offset == 0 {
                json!({"next": "/v1/me/library/playlists?offset=25&limit=25", "data": data})
            } else {
                json!({"data": data})
            }
        }
        BrowseRequest::FavoriteTracks(page) if page.offset == 0 => json!({
            "next": "/v1/me/library/playlists/p.fav/tracks?offset=25",
            "data": [lib_song("i.f1", "Loved track", Some("401"))]
        }),
        // Apple's largest page, without a link to the rest: only the total says that more follows.
        BrowseRequest::FavoriteTracks(page) => {
            let from = page.offset;
            let songs: Vec<Value> = (from..130.min(from + u32::from(page.limit)))
                .map(|n| {
                    lib_song(
                        &format!("i.f{n}"),
                        "Older loved track",
                        Some(&format!("5{n:03}")),
                    )
                })
                .collect();
            json!({"data": songs, "meta": {"total": 130}})
        }
        BrowseRequest::LibraryPlaylistTracks { id, .. } if id == "p.lib1" => json!({
            "data": [
                with_browse_art(lib_song("i.t1", "First track", Some("201")), "browse-i.t1", art),
                lib_song("i.up2", "Upload track", None),
                lib_song("i.t3", "First again", Some("201"))
            ]
        }),
        BrowseRequest::LibraryPlaylistTracks { id, .. } => json!({
            "data": [lib_song(&format!("i.{id}"), "Other playlist track", Some("203"))]
        }),
        BrowseRequest::CatalogArtistAlbums { .. } => json!({"data": []}),
        BrowseRequest::CatalogPlaylistTracks { .. } | BrowseRequest::CatalogAlbumTracks { .. } => {
            json!({
                "data": [
                    with_browse_art(json!({"id": "301", "type": "songs", "attributes": {"name": "Catalog Track", "artistName": "Catalog Artist", "durationInMillis": 180_000, "playParams": {"id": "301", "kind": "song"}}}), "browse-301", art)
                ]
            })
        }
        BrowseRequest::Recommendations(page) if page.offset == 0 => json!({
            "next": "/v1/me/recommendations?offset=2&limit=2",
            "data": [{
                "id": "rec.one",
                "type": "personal-recommendation",
                "attributes": {"title": {"stringForDisplay": "Top Picks"}, "resourceTypes": ["playlists", "albums"]},
                "relationships": {"contents": {"data": [
                    with_browse_art(json!({"id": "pl.1", "type": "playlists", "attributes": {"name": "Road Trip", "trackCount": 30}}), "browse-pl.1", art),
                    with_browse_art(json!({"id": "al.1", "type": "albums", "attributes": {"name": "Album One", "artistName": "Artist"}}), "browse-al.1", art),
                    with_browse_art(json!({"id": "1001", "type": "songs", "attributes": {"name": "Song One", "artistName": "Artist", "playParams": {"id": "1001", "kind": "song"}}}), "browse-1001", art)
                ]}}
            }]
        }),
        BrowseRequest::Recommendations(_) => json!({
            "data": [{
                "id": "rec.two",
                "type": "personal-recommendation",
                "attributes": {"title": {"stringForDisplay": "More for You"}}
            }]
        }),
        BrowseRequest::RecommendationContents { id, .. } if id == "rec.one" => json!({
            "data": [
                with_browse_art(json!({"id": "1002", "type": "songs", "attributes": {"name": "Shelf Song", "artistName": "Artist", "playParams": {"id": "1002", "kind": "song"}}}), "browse-1002", art),
                with_browse_art(json!({"id": "pl.2", "type": "playlists", "attributes": {"name": "Second", "trackCount": 4}}), "browse-pl.2", art)
            ]
        }),
        BrowseRequest::RecommendationContents { id, .. } => json!({
            "data": [
                {"id": "1003", "type": "songs", "attributes": {"name": format!("Shelf {id}"), "artistName": "Artist", "playParams": {"id": "1003", "kind": "song"}}}
            ]
        }),
        BrowseRequest::Genres { .. } => json!({
            "data": [
                {"id": "14", "type": "genres", "attributes": {"name": "Pop"}},
                {"id": "21", "type": "genres", "attributes": {"name": "Rock"}}
            ]
        }),
        BrowseRequest::Charts { genre, .. } => {
            let (id, title) = match genre.as_deref() {
                Some("14") => ("501", "Pop Chart Song"),
                Some("21") => ("502", "Rock Chart Song"),
                _ => ("503", "Global Chart Song"),
            };
            let item = with_browse_art(
                json!({"id": id, "type": "songs", "attributes": {
                    "name": title, "artistName": "Chart Artist", "albumName": "Chart Album",
                    "durationInMillis": 180_000, "playParams": {"id": id, "kind": "song"}
                }}),
                &format!("browse-{id}"),
                art,
            );
            json!({"results": {"songs": [{"chart": "most-played", "data": [item]}]}})
        }
        other => {
            let (kind, _, _) = browse_kind(other);
            panic!("the fake helper has no answer for {kind}");
        }
    }
}

fn song(id: &str) -> Value {
    json!({"id": id, "type": "songs", "attributes": {
        "name": format!("Song {id}"), "artistName": "Artist", "playParams": {"id": id, "kind": "song"}}})
}

/// The relationship that names the artist of song `id`: artist `a<id>`.
fn artist_of(id: &str) -> Value {
    json!({"artists": {"data": [{"id": format!("a{id}"), "type": "artists"}]}})
}

/// The relationship of an answer that names the artist of song `id` in full.
fn named_artist_of(id: &str) -> Value {
    json!({"artists": {"data": [{"id": format!("a{id}"), "type": "artists", "attributes": {"name": "Loathe"}}]}})
}

/// The relationship of a song credited to two artists, as `include=artists` returns it: each artist with its name, in
/// credit order, plus entries the parser must skip (the first artist again, and a resource of another type).
fn duo_of(id: &str) -> Value {
    json!({"artists": {"data": [
        {"id": format!("a{id}"), "type": "artists", "attributes": {"name": "Loathe"}},
        {"id": format!("b{id}"), "type": "artists", "attributes": {"name": "NOWHERE2RUN"}},
        {"id": format!("a{id}"), "type": "artists", "attributes": {"name": "Loathe"}},
        {"id": "x1", "type": "albums", "attributes": {"name": "Not an artist"}}
    ]}})
}

fn answer(id: u32, status: Option<u16>, data: Value) -> Notice {
    // Status 0 stands for what MusicKit really reports for an HTTP 400: a failed read with no status at all, only the
    // `api-failed` code (its error carries the 400 in its message, not in a `status` field).
    if status == Some(0) {
        return Notice::Event(Received {
            event: Event::ApiResult(ApiResult {
                ok: false,
                status: None,
                data: None,
                code: Some(ErrorCode::ApiFailed),
            }),
            reply_to: Some(id),
        });
    }
    let ok = status.is_none();
    Notice::Event(Received {
        event: Event::ApiResult(ApiResult {
            ok,
            status: Some(status.unwrap_or(200)),
            data: ok.then_some(data),
            code: None,
        }),
        reply_to: Some(id),
    })
}

impl HelperLink for Link {
    fn send(&self, command: &Command) -> Result<u32, CommandError> {
        let mut a = self.0.lock().unwrap();
        a.next_id += 1;
        let id = a.next_id;
        match command {
            Command::BrowseRequest { request } => {
                let (kind, limit, offset) = browse_kind(request);
                a.browse_sent.push((kind.to_owned(), limit, offset));
                let reply = a.browse_replies.pop_front().unwrap_or(BrowseReply::Ok);
                let notice = match reply {
                    BrowseReply::Ok => {
                        let scripted = a.browse_script.and_then(|script| script(request));
                        let mut data = scripted.unwrap_or_else(|| {
                            browse_data(
                                request,
                                a.browse_art,
                                a.browse_artist_art,
                                a.browse_shelves,
                            )
                        });
                        if let Some(groups) = &a.groups
                            && matches!(request, BrowseRequest::Recommendations(page) if page.offset == 0)
                        {
                            data = json!({"data": groups});
                        }
                        if let BrowseRequest::LibraryPlaylistTracks { id, page } = request
                            && id == "p.mine"
                        {
                            let mut library = a.mine_ids.clone();
                            if let Some((reads, old)) = &mut a.mine_lag
                                && *reads > 0
                            {
                                *reads -= 1;
                                library = old.clone();
                            }
                            data = mine_page(&a.mine, &library, page.limit, page.offset);
                        }
                        if !a.mine.is_empty()
                            && matches!(request, BrowseRequest::LibraryPlaylists(page) if page.offset == 0)
                            && let Some(items) = data.get_mut("data").and_then(Value::as_array_mut)
                        {
                            for (id, name, edit) in [
                                ("p.mine", "Mine", json!(true)),
                                ("p.shared", "Shared", json!(false)),
                            ] {
                                items.push(json!({"id": id, "type": "library-playlists", "attributes": {"name": name, "trackCount": 5, "canEdit": edit, "canDelete": edit}}));
                            }
                        }
                        if a.browse_twins
                            && matches!(request, BrowseRequest::LibraryPlaylists(page) if page.offset == 0)
                            && let Some(items) = data.get_mut("data").and_then(Value::as_array_mut)
                        {
                            for id in ["p.twin1", "p.twin2"] {
                                items.push(json!({"id": id, "type": "library-playlists", "attributes": {"name": "Twin", "trackCount": 1}}));
                            }
                        }
                        if let Some(total) = a.browse_total {
                            data["meta"] = json!({"total": total});
                        }
                        if a.browse_playlist_videos
                            && matches!(request, BrowseRequest::LibraryPlaylistTracks { id, .. } if id == "p.lib1")
                            && let Some(items) = data.get_mut("data").and_then(Value::as_array_mut)
                        {
                            items.push(json!({"id": "i.v1", "type": "library-music-videos", "attributes": {"name": "Video one"}}));
                            items.push(json!({"id": "i.v2", "type": "library-music-videos", "attributes": {"name": "Video two"}}));
                        }
                        answer(id, None, data)
                    }
                    BrowseReply::EmptySearch => unreachable!("only catalog search uses this reply"),
                    BrowseReply::Status(status) => answer(id, Some(status), Value::Null),
                    BrowseReply::Malformed => answer(id, None, json!({"data": "not a page"})),
                    BrowseReply::TooLarge => Notice::Event(Received {
                        event: Event::Error(HelperError {
                            code: ErrorCode::ResponseTooLarge,
                            message: "the answer is too large".into(),
                        }),
                        reply_to: Some(id),
                    }),
                };
                if a.browse_hold {
                    a.browse_held.push_back(notice);
                } else {
                    a.inbox.push_back(notice);
                }
                return Ok(id);
            }
            Command::SongLyrics {
                storefront,
                id: song,
            } => {
                a.lyrics_sent.push(format!("{storefront}/{song}"));
                if !a.lyrics_silent {
                    let reply = a.lyrics_replies.pop_front().expect("a scripted answer");
                    a.inbox.push_back(match reply {
                        Ok(data) => answer(id, None, data),
                        Err(status) => answer(id, Some(status), Value::Null),
                    });
                }
                return Ok(id);
            }
            Command::StationTracks { id: station } => {
                a.stations_sent.push(station.clone());
                if !a.station_silent {
                    let reply = a.station_replies.pop_front().expect("a scripted answer");
                    a.inbox.push_back(match reply {
                        Ok(ids) => {
                            let songs: Vec<Value> = ids.into_iter().map(song).collect();
                            answer(id, None, json!({"data": songs}))
                        }
                        Err(status) => answer(id, Some(status), Value::Null),
                    });
                }
                return Ok(id);
            }
            Command::FavoriteAdd {
                kind: FavoriteKind::Song,
                id: song,
            } => {
                a.favorites_sent.push(song.clone());
                let status = a.favorite_replies.pop_front().flatten();
                if !a.favorite_silent {
                    let notice = answer(id, status, json!({}));
                    if std::mem::take(&mut a.hold_next_favorite) {
                        a.held_favorite = Some(notice);
                    } else {
                        a.inbox.push_back(notice);
                    }
                }
                return Ok(id);
            }
            Command::FavoriteAdd { .. }
            | Command::FavoriteRemove { .. }
            | Command::PlaylistAdd { .. }
            | Command::PlaylistCreate { .. }
            | Command::PlaylistRemoveSong { .. }
            | Command::PlaylistRename { .. }
            | Command::PlaylistDelete { .. }
            | Command::PlaylistReorder { .. }
            | Command::LibraryAdd { .. } => {
                let line = match command {
                    Command::FavoriteAdd { kind, id } => {
                        ("favorite", format!("{kind:?}"), vec![id.clone()])
                    }
                    Command::FavoriteRemove { kind, id } => {
                        ("unfavorite", format!("{kind:?}"), vec![id.clone()])
                    }
                    Command::PlaylistAdd { id, songs } => ("add", id.clone(), songs.clone()),
                    Command::PlaylistCreate { name, songs } => {
                        ("create", name.clone(), songs.clone())
                    }
                    Command::PlaylistRemoveSong { id, song } => {
                        ("remove", id.clone(), vec![song.clone()])
                    }
                    Command::PlaylistRename {
                        id,
                        name,
                        description,
                        is_public,
                    } => (
                        "rename",
                        id.clone(),
                        vec![name.clone(), format!("{description:?} {is_public:?}")],
                    ),
                    Command::PlaylistDelete { id } => ("delete", id.clone(), Vec::new()),
                    Command::PlaylistReorder {
                        id,
                        entries,
                        videos,
                    } => {
                        a.mine_ids = entries.clone();
                        let mut line = entries.clone();
                        line.push(format!("videos {videos:?}"));
                        ("order", id.clone(), line)
                    }
                    Command::LibraryAdd { kind, ids } => ("save", format!("{kind:?}"), ids.clone()),
                    _ => unreachable!(),
                };
                a.writes_sent.push(line);
                let status = a.write_replies.pop_front().flatten();
                if !a.write_silent {
                    a.inbox.push_back(answer(id, status, json!({})));
                }
                return Ok(id);
            }
            Command::ApiRequest { .. } => {}
            other => panic!("unexpected command through the link: {}", other.op()),
        }
        let Command::ApiRequest { path, params } = command else {
            unreachable!();
        };
        a.sent.push(path.clone());
        if matches!(params.get("extend"), Some(ParamValue::Text(extend)) if extend == "inFavorites")
        {
            a.favorite_checks += 1;
            let Some(ParamValue::Text(song_id)) = params.get("ids") else {
                panic!("a check names its song");
            };
            let mut item = song(song_id);
            if let Some(kept) = a.in_favorites {
                item["attributes"]["inFavorites"] = json!(kept);
            }
            a.inbox.push_back(answer(id, None, json!({"data": [item]})));
            return Ok(id);
        }
        if path == "/v1/catalog/us/artists" {
            let Some(ParamValue::Text(ids)) = params.get("ids") else {
                panic!("the read names its artists");
            };
            a.shelf_artists_sent.push(ids.clone());
            if !a.shelf_artists_silent {
                let data = json!({"data": a.shelf_artists});
                let status = a.shelf_artists_status;
                a.inbox.push_back(answer(id, status, data));
            }
            return Ok(id);
        }
        if let Some(playlist) = path.strip_prefix("/v1/me/library/playlists/") {
            let (status, attributes) = a.details.clone();
            let data = json!({"data": [{"id": playlist, "type": "library-playlists", "attributes": attributes}]});
            if status != Some(1) {
                a.inbox.push_back(answer(id, status, data));
            }
            return Ok(id);
        }
        let notice = if path == "/v1/me/storefront" {
            let status = if a.storefront_limited > 0 {
                a.storefront_limited -= 1;
                Some(429)
            } else {
                a.storefront_status
            };
            let storefront = a.storefront.unwrap_or(FAKE_STOREFRONT);
            answer(
                id,
                status,
                json!({"data": [{"id": storefront, "type": "storefronts"}]}),
            )
        } else if path == "/v1/me/library/songs" {
            let items: Vec<Value> = a
                .library
                .iter()
                .map(|id| json!({"id": id, "type": "library-songs"}))
                .collect();
            answer(id, a.library_status, json!({"data": items}))
        } else if path.ends_with("/search")
            && matches!(params.get("types"), Some(ParamValue::Text(types)) if types == apple_json::SEARCH_TYPES)
        {
            let term = match params.get("term") {
                Some(ParamValue::Text(term)) => term.clone(),
                _ => String::new(),
            };
            let limit = match params.get("limit") {
                Some(ParamValue::Number(limit)) => *limit as u8,
                _ => 0,
            };
            a.search_all_sent.push((term, limit));
            match a.search_all_replies.pop_front().unwrap_or(BrowseReply::Ok) {
                BrowseReply::EmptySearch => answer(id, None, json!({"results": {}})),
                BrowseReply::Ok if a.search_all_empty => answer(id, None, json!({"results": {}})),
                BrowseReply::Ok => answer(id, None, search_all_data(limit)),
                BrowseReply::Status(status) => answer(id, Some(status), Value::Null),
                BrowseReply::Malformed => answer(id, None, json!({"results": {"songs": []}})),
                BrowseReply::TooLarge => Notice::Event(Received {
                    event: Event::Error(HelperError {
                        code: ErrorCode::ResponseTooLarge,
                        message: "the answer is too large".into(),
                    }),
                    reply_to: Some(id),
                }),
            }
        } else if path.ends_with("/search") {
            let ids: Vec<String> = if a.search_ids.is_empty() {
                vec!["101".into(), "102".into()]
            } else {
                a.search_ids.clone()
            };
            let items: Vec<Value> = ids
                .iter()
                .map(|id| {
                    let mut item = song(id);
                    if let Some(url) = template(id, a.search_art) {
                        item["attributes"]["artwork"] =
                            json!({"url": url, "width": 3000, "height": 3000});
                    }
                    if a.search_artists {
                        item["relationships"] = named_artist_of(id);
                    }
                    item
                })
                .collect();
            answer(
                id,
                a.search_status,
                json!({"results": {"songs": {"data": items}}}),
            )
        } else if path.ends_with("/view/singles") {
            let number = |name: &str| match params.get(name) {
                Some(ParamValue::Number(n)) => *n as usize,
                _ => 0,
            };
            let (offset, limit) = (number("offset"), number("limit"));
            a.artist_singles_sent.push(offset);
            let items: Vec<Value> = a
                .artist_singles
                .iter()
                .skip(offset)
                .take(limit)
                .map(|id| {
                    json!({"id": id, "type": "albums", "attributes": {"name": format!("Single {id}"),
                        "artistName": "Test Artist", "releaseDate": "2023-04-05", "trackCount": 1}})
                })
                .collect();
            let mut data = json!({"data": items});
            if offset + limit < a.artist_singles.len() {
                data["next"] = json!(format!("{path}?offset={}", offset + limit));
            }
            let status = a.artist_singles.is_empty().then_some(404);
            answer(id, status, data)
        } else if let Some(artist) = path.strip_prefix("/v1/catalog/us/artists/") {
            let songs: Vec<Value> = a
                .artist_songs
                .iter()
                .map(|id| {
                    let mut item = song(id);
                    item["attributes"]["releaseDate"] = json!("2018-08-17");
                    if let Some(url) = template(&format!("song-{id}"), a.artist_art) {
                        item["attributes"]["artwork"] = json!({"url": url});
                    }
                    item
                })
                .collect();
            let albums: Vec<Value> = a
                .artist_albums
                .iter()
                .map(|id| {
                    let mut attributes = json!({"name": format!("Album {id}"), "releaseDate": "2021-02-03", "trackCount": 9});
                    if let Some(url) = template(&format!("album-{id}"), a.artist_art) {
                        attributes["artwork"] = json!({"url": url});
                    }
                    json!({"id": id, "type": "albums", "attributes": attributes})
                })
                .collect();
            let album_of = |id: &str| {
                let mut attributes = json!({"name": format!("Album {id}"), "releaseDate": "2024-05-06", "trackCount": 5});
                if let Some(url) = template(&format!("album-{id}"), a.artist_art)
                    && !a.latest_bare
                {
                    attributes["artwork"] = json!({"url": url});
                }
                json!({"id": id, "type": "albums", "attributes": attributes})
            };
            let latest: Vec<Value> = a.artist_latest.iter().map(|id| album_of(id)).collect();
            let similar: Vec<Value> = a
                .artist_similar
                .iter()
                .map(|id| {
                    let mut attributes = json!({"name": format!("Similar {id}")});
                    if let Some(url) = template(&format!("similar-{id}"), a.artist_art) {
                        attributes["artwork"] = json!({"url": url});
                    }
                    json!({"id": id, "type": "artists", "attributes": attributes})
                })
                .collect();
            let mut attributes = json!({"name": "Test Artist"});
            if let Some(url) = template(&format!("artist-{artist}"), a.artist_art) {
                attributes["artwork"] = json!({"url": url});
            }
            let named = a
                .artist_answers_as
                .clone()
                .unwrap_or_else(|| artist.to_owned());
            if a.artist_editorial
                && params.get("extend").is_some()
                && let (Some(banner), Some(logo)) = (
                    template("artist-banner", a.artist_art),
                    template("artist-logo", a.artist_art),
                )
            {
                attributes["editorialArtwork"] = json!({
                    "centeredFullscreenBackground": {"url": banner},
                    "artistLogo": {"url": template("artist-ignored", a.artist_art)},
                    "musicContentColorLogoTrimmed": {"dictionary": {"url": logo}}
                });
            }
            if a.artist_motion
                && params.get("extend").is_some()
                && let Some(still) = template("motion-still", Art::Own)
            {
                attributes["editorialVideo"] = json!({
                    "motionArtistFullscreen16x9": {
                        "video": "https://mvod.itunes.apple.com/clip/master.m3u8",
                        "previewFrame": {"url": still}
                    }
                });
            }
            // Only the views that were asked for come back, as Apple does.
            let asked = match params.get("views") {
                Some(ParamValue::Text(views)) => views.clone(),
                _ => String::new(),
            };
            a.artist_views_sent.push(asked.clone());
            let mut views = serde_json::Map::new();
            for (name, data) in [
                ("top-songs", songs),
                ("full-albums", albums),
                ("latest-release", latest),
                ("similar-artists", similar),
            ] {
                if asked.split(',').any(|view| view == name) {
                    views.insert(name.to_owned(), json!({"data": data}));
                }
            }
            let editorial_refused =
                params.get("extend").is_some() && a.artist_editorial_status.is_some();
            if editorial_refused {
                answer(id, a.artist_editorial_status, Value::Null)
            } else if a
                .artist_too_large
                .iter()
                .any(|big| asked.split(',').any(|view| view == big))
            {
                Notice::Event(Received {
                    event: Event::Error(HelperError {
                        code: ErrorCode::ResponseTooLarge,
                        message: "the answer is too large".into(),
                    }),
                    reply_to: Some(id),
                })
            } else {
                answer(
                    id,
                    a.artist_status,
                    json!({"data": [{"id": named, "type": "artists", "attributes": attributes,
                        "views": views}]}),
                )
            }
        } else if params.contains_key("include") {
            let Some(ParamValue::Text(ids)) = params.get("ids") else {
                panic!("a lookup names its ids");
            };
            a.refs_sent.push(ids.clone());
            let items: Vec<Value> = ids
                .split(',')
                .filter(|id| a.playable.is_empty() || a.playable.contains(id))
                .map(|id| {
                    let mut item = song(id);
                    if let Some(url) = template(id, a.lookup_art) {
                        item["attributes"]["artwork"] = json!({"url": url});
                    }
                    item["relationships"] = if a.duo_artists {
                        duo_of(id)
                    } else {
                        artist_of(id)
                    };
                    item
                })
                .collect();
            answer(
                id,
                a.refs_status.or(a.lookup_status),
                json!({"data": items}),
            )
        } else if let Some(ParamValue::Text(code)) = params.get("filter[isrc]") {
            a.isrc_sent.push(code.clone());
            answer(id, None, json!({"data": a.isrc_songs}))
        } else if let Some(ParamValue::Text(gone)) = params.get("filter[equivalents]") {
            a.equivalents_sent.push(gone.clone());
            answer(id, None, json!({"data": a.equivalents}))
        } else if !path.starts_with(&format!(
            "/v1/catalog/{}/",
            a.storefront.unwrap_or(FAKE_STOREFRONT)
        )) {
            let Some(ParamValue::Text(ids)) = params.get("ids") else {
                panic!("a lookup names its ids");
            };
            let there = ids.split(',').filter(|id| a.elsewhere.contains(id));
            answer(
                id,
                None,
                json!({"data": there.map(song).collect::<Vec<_>>()}),
            )
        } else {
            let Some(ParamValue::Text(ids)) = params.get("ids") else {
                panic!("a lookup names its ids");
            };
            let mut found: Vec<Value> = ids
                .split(',')
                .filter(|id| a.playable.contains(id))
                .map(|id| {
                    let mut item = song(id);
                    if let Some(url) = template(id, a.lookup_art) {
                        item["attributes"]["artwork"] = json!({"url": url});
                    }
                    if a.lookup_artists {
                        item["relationships"] = artist_of(id);
                    }
                    item
                })
                .collect();
            found.extend(a.lookup_extra.iter().cloned());
            answer(id, a.lookup_status, json!({"data": found}))
        };
        let held = (a.hold_artist && path.contains("/artists/"))
            || (a.hold_extras
                && path.contains("/artists/")
                && matches!(params.get("views"), Some(ParamValue::Text(v)) if v.contains("latest-release")))
            || (a.hold_refs && params.contains_key("include"))
            || (a.hold_search && path.ends_with("/search"))
            || (a.hold_lookup && path.ends_with("/songs") && !params.contains_key("include"))
            || (a.hold_storefront && path == "/v1/me/storefront")
            || (a.hold_library && path == "/v1/me/library/songs");
        if held {
            a.held.push(notice);
        } else {
            a.inbox.push_back(notice);
        }
        Ok(id)
    }

    fn notices(&mut self) -> Box<dyn Notices> {
        let link = self.clone();
        Box::new(Polled(move || {
            match link.0.lock().unwrap().inbox.pop_front() {
                Some(notice) => LinkRecv::Notice(notice),
                None => LinkRecv::Empty,
            }
        }))
    }
}
