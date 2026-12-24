use super::*;
use banana_ipc::{AppleFavoriteResult as Told, AppleLibraryWrite as Ask};

fn told(out: &[WorkerOut]) -> Vec<(u32, Told)> {
    events(out)
        .into_iter()
        .filter_map(|event| match event {
            AppleEvent::LibraryWrite { request, result } => Some((*request, *result)),
            _ => None,
        })
        .collect()
}

fn names(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|id| (*id).to_owned()).collect()
}

fn sent(rig: &Rig) -> Vec<(&'static str, String, Vec<String>)> {
    rig.link.0.lock().unwrap().writes_sent.clone()
}

/// Asks for a page and waits for it. A cached page comes back at once.
fn read(rig: &mut Rig, id: u32, request: AppleBrowseRequest) -> Vec<WorkerOut> {
    let mut out = rig.send(browse_msg(id, request));
    if page_for(&out, id).is_none() {
        out.extend(rig.until(|seen| pages(seen).iter().any(|page| page.0 == id)));
    }
    out
}

/// The page asks for the library playlists and gets the card with this title.
fn card(rig: &mut Rig, id: u32, title: &str) -> AppleBrowseCard {
    let out = read(rig, id, req(AppleBrowseView::LibraryPlaylists));
    let page = page_for(&out, id).expect("library playlists");
    page.4
        .iter()
        .find_map(|item| match item {
            AppleBrowseItem::Card(card) if card.title == title => Some(card.clone()),
            _ => None,
        })
        .expect("the playlist is listed")
}

fn signed_in(timeout: Duration, mine: &[&str]) -> Rig {
    let mut rig = new_rig_with_config(&[], 4, timeout);
    quick_browse(&mut rig);
    sign_in_browse(&mut rig);
    rig.link.0.lock().unwrap().mine = names(mine);
    rig
}

fn ask(rig: &mut Rig, request: u32, write: Ask) -> Vec<WorkerOut> {
    let mut out = rig.send(WorkerMsg::Requests(vec![AppleRequest::LibraryWrite {
        request,
        write,
    }]));
    if told(&out).is_empty() {
        out.extend(rig.until(|seen| !told(seen).is_empty()));
    }
    out
}

fn add(card: &AppleBrowseCard, songs: &[&str]) -> Ask {
    Ask::AddToPlaylist {
        playlist: card.reference.clone(),
        songs: names(songs),
    }
}

#[test]
fn songs_go_into_a_sidebar_playlist_after_its_list_left_the_cache() {
    let mut rig = signed_in(Duration::from_secs(5), &["1"]);
    let mine = card(&mut rig, 201, "Mine");
    browse_past_the_cache(&mut rig, 300);
    let list = BrowseCollectionKey::LibraryPlaylists;
    assert!(!rig.worker.browse.collections.contains_key(&list));
    let out = ask(&mut rig, 7, add(&mine, &["102"]));
    assert_eq!(told(&out), [(7, Told::Added)]);
    rig.drain(Duration::from_millis(60));
    assert_eq!(sent(&rig), [("add", "p.mine".to_owned(), names(&["102"]))]);
}

#[test]
fn songs_go_into_an_editable_playlist_once_and_in_order() {
    let mut rig = signed_in(Duration::from_secs(5), &["1"]);
    let mine = card(&mut rig, 201, "Mine");
    assert!(mine.can_add);
    let out = ask(&mut rig, 7, add(&mine, &["102", "101"]));
    assert_eq!(told(&out), [(7, Told::Added)]);
    rig.drain(Duration::from_millis(60));
    assert_eq!(
        sent(&rig),
        [("add", "p.mine".to_owned(), names(&["102", "101"]))]
    );
}

/// `canEdit` false and a missing `canEdit` are the same: the card does not offer it and the worker does not send it.
#[test]
fn a_playlist_apple_does_not_call_editable_is_never_written() {
    let mut rig = signed_in(Duration::from_secs(5), &["1"]);
    for (at, title) in ["Shared", "Road trip"].into_iter().enumerate() {
        let locked = card(&mut rig, 201 + at as u32, title);
        assert!(!locked.can_add, "{title}");
        let out = ask(&mut rig, 7, add(&locked, &["101"]));
        assert_eq!(told(&out), [(7, Told::Refused)], "{title}");
    }
    let mine = card(&mut rig, 210, "Mine");
    let mut unknown = mine.clone();
    unknown.reference.id = "d99999".into();
    let out = ask(&mut rig, 8, add(&unknown, &["101"]));
    assert_eq!(told(&out), [(8, Told::NotListed)]);
    let mut crossed = mine;
    crossed.reference.namespace = ResourceNamespace::Catalog;
    let out = ask(&mut rig, 9, add(&crossed, &["101"]));
    assert_eq!(told(&out), [(9, Told::NotListed)]);
    assert!(sent(&rig).is_empty());
}

/// No answer: the playlist is read to its end, over more than one page, and the songs are never sent again.
#[test]
fn an_unanswered_addition_is_looked_up_at_the_end_of_the_playlist() {
    let long: Vec<String> = (0..150).map(|n| format!("{}", 5000 + n)).collect();
    let with = |end: &[&str]| -> Vec<String> { long.iter().cloned().chain(names(end)).collect() };
    for (after, expected) in [
        (with(&["102", "101"]), Told::AtEnd),
        (with(&[]), Told::Unconfirmed),
        (with(&["101", "102"]), Told::Unconfirmed),
        (with(&["102", "101", ""]), Told::Unconfirmed),
        (names(&["102", "101"]), Told::AtEnd),
        (names(&["101"]), Told::Unconfirmed),
    ] {
        let mut rig = signed_in(Duration::from_millis(200), &["1"]);
        let mine = card(&mut rig, 201, "Mine");
        {
            let mut a = rig.link.0.lock().unwrap();
            a.write_silent = true;
            a.mine = after.clone();
        }
        let out = ask(&mut rig, 7, add(&mine, &["102", "101"]));
        assert_eq!(told(&out), [(7, expected)], "{} songs", after.len());
        rig.drain(Duration::from_millis(60));
        assert_eq!(sent(&rig).len(), 1);
    }
}

#[test]
fn a_new_playlist_and_saves_are_sent_once_and_stay_unknown_without_an_answer() {
    let writes = [
        (
            Ask::NewPlaylist {
                name: "Früh".into(),
                songs: names(&["101"]),
            },
            ("create", "Früh".to_owned(), names(&["101"])),
        ),
        (
            Ask::SaveSongs {
                songs: names(&["101", "102"]),
            },
            ("save", "Songs".to_owned(), names(&["101", "102"])),
        ),
    ];
    for (write, expected) in writes {
        for (reply, result) in [
            (None, Told::Added),
            (Some(403), Told::Refused),
            (Some(429), Told::AppleBusy),
            (Some(408), Told::Unconfirmed),
            (Some(500), Told::Unconfirmed),
            (Some(0), Told::Unconfirmed),
        ] {
            let mut rig = signed_in(Duration::from_secs(5), &["1"]);
            rig.link.0.lock().unwrap().write_replies.push_back(reply);
            let out = ask(&mut rig, 7, write.clone());
            assert_eq!(told(&out), [(7, result)], "{reply:?}");
            rig.drain(Duration::from_millis(60));
            assert_eq!(sent(&rig), std::slice::from_ref(&expected), "{reply:?}");
        }
    }
}

#[test]
fn a_playlist_that_changed_is_read_again_when_the_page_opens_it() {
    let mut rig = signed_in(Duration::from_secs(5), &["1"]);
    let mine = card(&mut rig, 201, "Mine");
    let open = |rig: &mut Rig, id: u32| {
        let request = AppleBrowseRequest {
            detail: Some(mine.reference.clone()),
            ..req(AppleBrowseView::PlaylistTracks)
        };
        let out = read(rig, id, request);
        page_for(&out, id).expect("tracks").4.len()
    };
    assert_eq!(open(&mut rig, 202), 1);
    rig.link.0.lock().unwrap().mine = names(&["1", "101"]);
    assert_eq!(open(&mut rig, 203), 1, "the cached page");
    ask(&mut rig, 7, add(&mine, &["101"]));
    assert_eq!(open(&mut rig, 204), 2);
}

#[test]
fn a_library_change_dies_with_its_account() {
    let mut rig = signed_in(Duration::from_millis(300), &["1"]);
    rig.link.0.lock().unwrap().write_silent = true;
    let save = |songs: &[&str]| Ask::SaveSongs {
        songs: names(songs),
    };
    for (request, songs) in [(7, ["101"]), (8, ["102"])] {
        rig.send(WorkerMsg::Requests(vec![AppleRequest::LibraryWrite {
            request,
            write: save(&songs),
        }]));
    }
    rig.send(auth(AuthState::SignedOut));
    let out = ask(&mut rig, 9, save(&["103"]));
    assert_eq!(told(&out), [(9, Told::AppleUnavailable)]);
    rig.send(auth(AuthState::SignedIn));
    let out = rig.drain(Duration::from_millis(500));
    assert!(told(&out).is_empty(), "the host ended both requests itself");
    assert_eq!(sent(&rig).len(), 1);
}

/// A like clicked while the end of a playlist is read goes out at once. Another addition to a playlist waits for that reading.
#[test]
fn a_like_does_not_wait_for_the_end_of_a_playlist_but_the_next_addition_does() {
    let mut rig = signed_in(Duration::from_millis(400), &["1"]);
    let mine = card(&mut rig, 201, "Mine");
    rig.link
        .0
        .lock()
        .unwrap()
        .write_replies
        .push_back(Some(500));
    rig.link.0.lock().unwrap().browse_hold = true;
    for (request, song) in [(7, "101"), (8, "102")] {
        rig.send(WorkerMsg::Requests(vec![AppleRequest::LibraryWrite {
            request,
            write: add(&mine, &[song]),
        }]));
    }
    rig.send(WorkerMsg::Requests(vec![AppleRequest::Favorite {
        request: 9,
        song: CatalogId::new("103").expect("id"),
    }]));
    let liked = |seen: &[WorkerOut]| {
        events(seen).into_iter().any(|event| {
            matches!(
                event,
                AppleEvent::Favorite {
                    request: 9,
                    result: Told::Added
                }
            )
        })
    };
    let out = rig.until(liked);
    assert!(told(&out).is_empty(), "the end is still being read");
    assert_eq!(sent(&rig).len(), 1, "the second addition waits");
    let out = rig.until(|seen| told(seen).len() == 2);
    assert_eq!(told(&out), [(7, Told::Unconfirmed), (8, Told::Added)]);
    assert_eq!(sent(&rig).len(), 2);
}

/// The references of a catalog album and a catalog playlist, from the cards on Home.
fn catalog_cards(rig: &mut Rig) -> (ResourceRef, ResourceRef) {
    let out = read(rig, 201, req(AppleBrowseView::Recommendations));
    let page = page_for(&out, 201).expect("recommendations");
    let AppleBrowseItem::Shelf(shelf) = &page.4[0] else {
        panic!("a shelf");
    };
    let of = |kind: ResourceKind| {
        shelf
            .items
            .iter()
            .find_map(|item| match item {
                AppleBrowseItem::Card(card) if card.reference.kind == kind => {
                    Some(card.reference.clone())
                }
                _ => None,
            })
            .expect("a card of this kind")
    };
    (of(ResourceKind::Album), of(ResourceKind::Playlist))
}

/// The album and the playlist go by the reference of their card, the artist by its id. Without an answer nothing is sent again.
#[test]
fn albums_playlists_and_artists_become_favorites_once() {
    for (silent, result) in [(false, Told::Added), (true, Told::Unconfirmed)] {
        let mut rig = signed_in(Duration::from_millis(200), &["1"]);
        let (album, playlist) = catalog_cards(&mut rig);
        let own = card(&mut rig, 202, "Mine").reference;
        rig.link.0.lock().unwrap().write_silent = silent;
        let favorite = |item: &ResourceRef| Ask::Favorite { item: item.clone() };
        for (request, write) in [
            (7, favorite(&album)),
            (8, favorite(&playlist)),
            (
                9,
                Ask::FavoriteArtist {
                    artist: "5765".into(),
                },
            ),
        ] {
            assert_eq!(told(&ask(&mut rig, request, write)), [(request, result)]);
        }
        let mut unknown = album.clone();
        unknown.id = "d99999".into();
        for (request, item, result) in [(10, own, Told::Refused), (11, unknown, Told::NotListed)] {
            let out = ask(&mut rig, request, favorite(&item));
            assert_eq!(told(&out), [(request, result)]);
        }
        rig.drain(Duration::from_millis(60));
        let sent = sent(&rig);
        let kinds: Vec<_> = sent
            .iter()
            .map(|(op, kind, _)| (*op, kind.as_str()))
            .collect();
        assert_eq!(
            kinds,
            [
                ("favorite", "Album"),
                ("favorite", "Playlist"),
                ("favorite", "Artist")
            ]
        );
        assert_eq!(sent[1].2, ["pl.1"]);
        assert_eq!(sent[2].2, ["5765"]);
    }
}

#[test]
fn a_favorite_is_taken_back_once_whatever_it_is() {
    let mut rig = signed_in(Duration::from_secs(5), &["1"]);
    let (album, playlist) = catalog_cards(&mut rig);
    let own = card(&mut rig, 202, "Mine").reference;
    let mut unknown = album.clone();
    unknown.id = "d99999".into();
    let item = |item: ResourceRef| Ask::Unfavorite { item };
    for (request, write, result) in [
        (6, Ask::UnfavoriteSong { song: "101".into() }, Told::Removed),
        (7, item(album), Told::Removed),
        (8, item(playlist), Told::Removed),
        (
            9,
            Ask::UnfavoriteArtist {
                artist: "5765".into(),
            },
            Told::Removed,
        ),
        (10, item(own), Told::Refused),
        (11, item(unknown), Told::NotListed),
    ] {
        assert_eq!(told(&ask(&mut rig, request, write)), [(request, result)]);
    }
    rig.drain(Duration::from_millis(60));
    let sent = sent(&rig);
    let kinds: Vec<_> = sent
        .iter()
        .map(|(op, kind, _)| (*op, kind.as_str()))
        .collect();
    assert_eq!(
        kinds,
        [
            ("unfavorite", "Song"),
            ("unfavorite", "Album"),
            ("unfavorite", "Playlist"),
            ("unfavorite", "Artist")
        ]
    );
    assert_eq!(sent[0].2, ["101"]);
    assert_eq!(sent[2].2, ["pl.1"]);
}

/// A refusal is told as one. After an unclear answer a song is looked up once, and nothing is sent a second time.
#[test]
fn an_unclear_unlike_is_checked_once_and_never_sent_again() {
    for (reply, kept, expected, checks) in [
        (Some(404), Some(true), Told::Refused, 0),
        (Some(429), Some(true), Told::AppleBusy, 0),
        (Some(500), Some(false), Told::Removed, 1),
        (Some(500), Some(true), Told::Unconfirmed, 1),
        (Some(0), None, Told::Unconfirmed, 1),
    ] {
        let mut rig = signed_in(Duration::from_secs(5), &["1"]);
        {
            let mut a = rig.link.0.lock().unwrap();
            a.write_replies.push_back(reply);
            a.in_favorites = kept;
        }
        let out = ask(&mut rig, 7, Ask::UnfavoriteSong { song: "101".into() });
        assert_eq!(told(&out), [(7, expected)], "{reply:?} {kept:?}");
        rig.drain(Duration::from_millis(60));
        assert_eq!(sent(&rig).len(), 1);
        assert_eq!(rig.link.0.lock().unwrap().favorite_checks, checks);
    }
}

/// Like, then unlike before Apple answered: Apple gets both, in the order of the clicks.
#[test]
fn an_unlike_waits_for_the_like_before_it() {
    let mut rig = signed_in(Duration::from_millis(200), &["1"]);
    {
        let mut a = rig.link.0.lock().unwrap();
        a.favorite_silent = true;
        a.in_favorites = Some(true);
    }
    rig.send(WorkerMsg::Requests(vec![AppleRequest::Favorite {
        request: 7,
        song: CatalogId::new("101").expect("id"),
    }]));
    let write = Ask::UnfavoriteSong { song: "101".into() };
    rig.send(WorkerMsg::Requests(vec![AppleRequest::LibraryWrite {
        request: 8,
        write,
    }]));
    assert!(sent(&rig).is_empty(), "the like has no answer yet");
    let out = rig.until(|seen| !told(seen).is_empty());
    assert_eq!(told(&out), [(8, Told::Removed)]);
    assert_eq!(sent(&rig).len(), 1);
}

/// Opens the playlist and gives the row keys of its songs.
fn rows(rig: &mut Rig, id: u32, playlist: &AppleBrowseCard) -> Vec<String> {
    let request = AppleBrowseRequest {
        detail: Some(playlist.reference.clone()),
        ..req(AppleBrowseView::PlaylistTracks)
    };
    let out = read(rig, id, request);
    let page = page_for(&out, id).expect("tracks");
    page.4
        .iter()
        .filter_map(|item| match item {
            AppleBrowseItem::Song(song) => Some(song.occurrence_key.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_song_leaves_a_playlist_by_its_row_and_only_from_that_playlist() {
    let mut rig = signed_in(Duration::from_secs(5), &["1", "101"]);
    let mine = card(&mut rig, 201, "Mine");
    let shared = card(&mut rig, 202, "Shared");
    let remove = |card: &AppleBrowseCard, row: &str| Ask::RemoveFromPlaylist {
        playlist: card.reference.clone(),
        row: row.to_owned(),
    };
    let out = ask(&mut rig, 6, remove(&mine, "w1-1-0"));
    assert_eq!(told(&out), [(6, Told::NotListed)], "its page was not read");
    let keys = rows(&mut rig, 203, &mine);
    assert_eq!(keys.len(), 2);
    for (request, write, result) in [
        (7, remove(&mine, "w999-1-0"), Told::NotListed),
        (8, remove(&shared, &keys[1]), Told::Refused),
        (9, remove(&mine, &keys[1]), Told::Removed),
    ] {
        assert_eq!(told(&ask(&mut rig, request, write)), [(request, result)]);
    }
    rig.drain(Duration::from_millis(60));
    let sent = sent(&rig);
    assert_eq!(sent.len(), 1);
    assert_eq!((sent[0].0, sent[0].1.as_str()), ("remove", "p.mine"));
    assert!(
        sent[0].2[0].starts_with("i."),
        "the library id, never the catalog id"
    );
}

/// Apple's description and visibility go back as they were just read. Without them nothing is sent.
#[test]
fn a_rename_reads_the_playlist_first_and_keeps_the_rest_of_it() {
    let text =
        json!({"canEdit": true, "isPublic": true, "description": {"standard": "Two\nlines"}});
    for (status, attributes, result, kept) in [
        (
            None,
            text.clone(),
            Told::Renamed,
            Some("Some(\"Two\\nlines\") Some(true)"),
        ),
        (None, json!({}), Told::Renamed, Some("None None")),
        (None, json!({"canEdit": false}), Told::Refused, None),
        (None, json!({"description": 5}), Told::AppleBusy, None),
        (Some(403), text.clone(), Told::Refused, None),
        (Some(500), text.clone(), Told::AppleBusy, None),
        (Some(1), text, Told::AppleBusy, None),
    ] {
        let mut rig = signed_in(Duration::from_millis(200), &["1"]);
        let mine = card(&mut rig, 201, "Mine");
        rig.link.0.lock().unwrap().details = (status, attributes);
        let rename = Ask::RenamePlaylist {
            playlist: mine.reference,
            name: "New".into(),
        };
        let out = ask(&mut rig, 7, rename);
        assert_eq!(told(&out), [(7, result)], "{status:?}");
        rig.drain(Duration::from_millis(60));
        let expected: Vec<_> = kept
            .map(|kept| ("rename", "p.mine".to_owned(), names(&["New", kept])))
            .into_iter()
            .collect();
        assert_eq!(sent(&rig), expected, "{status:?}");
    }
}

#[test]
fn only_a_playlist_apple_calls_deletable_is_deleted_and_an_unclear_answer_is_not_repeated() {
    for (reply, result) in [
        (None, Told::Removed),
        (Some(403), Told::Refused),
        (Some(500), Told::Unconfirmed),
    ] {
        let mut rig = signed_in(Duration::from_secs(5), &["1"]);
        let mine = card(&mut rig, 201, "Mine");
        let shared = card(&mut rig, 202, "Shared");
        let trip = card(&mut rig, 203, "Road trip");
        assert!(mine.can_delete && !shared.can_delete && !trip.can_delete);
        let delete = |card: &AppleBrowseCard| Ask::DeletePlaylist {
            playlist: card.reference.clone(),
        };
        for (request, card) in [(5, &shared), (6, &trip)] {
            let out = ask(&mut rig, request, delete(card));
            assert_eq!(told(&out), [(request, Told::Refused)]);
        }
        rig.link.0.lock().unwrap().write_replies.push_back(reply);
        assert_eq!(told(&ask(&mut rig, 7, delete(&mine))), [(7, result)]);
        rig.drain(Duration::from_millis(60));
        assert_eq!(sent(&rig), [("delete", "p.mine".to_owned(), Vec::new())]);
    }
}

/// The sign-in goes while a playlist is read for its rename: the new name is never sent.
#[test]
fn a_rename_waiting_for_its_reading_dies_with_its_account() {
    let mut rig = signed_in(Duration::from_millis(300), &["1"]);
    let mine = card(&mut rig, 201, "Mine");
    rig.link.0.lock().unwrap().details = (Some(1), json!({}));
    rig.send(WorkerMsg::Requests(vec![AppleRequest::LibraryWrite {
        request: 7,
        write: Ask::RenamePlaylist {
            playlist: mine.reference,
            name: "New".into(),
        },
    }]));
    rig.send(auth(AuthState::SignedOut));
    rig.send(auth(AuthState::SignedIn));
    let out = rig.drain(Duration::from_millis(500));
    assert!(told(&out).is_empty(), "the host ended the request itself");
    assert!(sent(&rig).is_empty());
}

/// A playlist of these library ids, opened, with the row keys of what the page shows.
fn ordered(ids: &[&str]) -> (Rig, AppleBrowseCard, Vec<String>) {
    let songs: Vec<String> = (0..ids.len()).map(|n| format!("{}", 7000 + n)).collect();
    let songs: Vec<&str> = songs.iter().map(String::as_str).collect();
    let mut rig = signed_in(Duration::from_millis(400), &songs);
    rig.link.0.lock().unwrap().mine_ids = names(ids);
    let mine = card(&mut rig, 201, "Mine");
    let keys = rows(&mut rig, 203, &mine);
    (rig, mine, keys)
}

fn put(card: &AppleBrowseCard, row: &str, after: Option<&str>) -> Ask {
    Ask::ReorderPlaylist {
        playlist: card.reference.clone(),
        row: row.to_owned(),
        after: after.map(str::to_owned),
    }
}

fn orders(rig: &Rig) -> Vec<Vec<String>> {
    sent(rig)
        .into_iter()
        .filter(|(kind, _, _)| *kind == "order")
        .map(|(_, _, line)| line)
        .collect()
}

#[test]
fn a_new_order_sends_back_everything_the_playlist_holds() {
    // The page shows a, b, c and d. The videos between them stay where they are.
    let list = ["i.a", "i.v1", "i.b", "i.c", "i.v2", "i.d"];
    for (row, after, expected, videos) in [
        (
            3,
            None,
            ["i.d", "i.a", "i.v1", "i.b", "i.c", "i.v2"],
            "[2, 5]",
        ),
        (
            0,
            Some(3),
            ["i.v1", "i.b", "i.c", "i.v2", "i.d", "i.a"],
            "[0, 3]",
        ),
        (
            0,
            Some(1),
            ["i.v1", "i.b", "i.a", "i.c", "i.v2", "i.d"],
            "[0, 4]",
        ),
        (
            2,
            Some(0),
            ["i.a", "i.c", "i.v1", "i.b", "i.v2", "i.d"],
            "[2, 4]",
        ),
    ] {
        let (mut rig, mine, keys) = ordered(&list);
        assert_eq!(keys.len(), 4);
        let write = put(&mine, &keys[row], after.map(|at: usize| keys[at].as_str()));
        assert_eq!(told(&ask(&mut rig, 7, write)), [(7, Told::Moved)]);
        rig.drain(Duration::from_millis(60));
        let mut line = names(&expected);
        line.push(format!("videos {videos}"));
        assert_eq!(orders(&rig), [line]);
    }
}

/// The page loads 25 rows at a time. The rest of the list comes from Apple and goes back behind them, and a song that stands in
/// it twice moves by its row.
#[test]
fn a_partly_loaded_playlist_keeps_its_unloaded_end() {
    let ids: Vec<String> = (0..230).map(|n| format!("i.n{}", n % 200)).collect();
    let list: Vec<&str> = ids.iter().map(String::as_str).collect();
    let (mut rig, mine, keys) = ordered(&list);
    assert_eq!(keys.len(), 25);
    // Three pages and no count: a change between two of them would not show.
    let out = ask(&mut rig, 6, put(&mine, &keys[0], Some(&keys[24])));
    assert_eq!(told(&out), [(6, Told::CannotReorder)]);
    rig.link.0.lock().unwrap().browse_total = Some(230);
    let out = ask(&mut rig, 7, put(&mine, &keys[0], Some(&keys[24])));
    assert_eq!(told(&out), [(7, Told::Moved)]);
    let mut expected = ids.clone();
    let moved = expected.remove(0);
    expected.insert(24, moved);
    expected.push("videos []".into());
    assert_eq!(orders(&rig), [expected]);
}

/// Anything the page does not show the way Apple has it stops the change before it is sent.
#[test]
fn a_playlist_that_changed_elsewhere_is_never_overwritten() {
    for now in [
        &["i.b", "i.a", "i.c"][..],
        &["i.a", "i.c"],
        &["i.x", "i.a", "i.b", "i.c"],
        &["i.a", "i.b", "i.x", "i.c"],
        &["i.a", "i.b", "i.v1", "i.c"],
        &[],
    ] {
        let (mut rig, mine, keys) = ordered(&["i.a", "i.b", "i.c"]);
        {
            let mut a = rig.link.0.lock().unwrap();
            a.mine = now.iter().map(|_| "7000".to_owned()).collect();
            a.mine_ids = names(now);
        }
        let out = ask(&mut rig, 7, put(&mine, &keys[0], Some(&keys[2])));
        assert_eq!(told(&out), [(7, Told::NotListed)], "{now:?}");
        assert!(sent(&rig).is_empty(), "{now:?}");
    }
    // What was added behind the shown rows stays there.
    let (mut rig, mine, keys) = ordered(&["i.a", "i.b"]);
    {
        let mut a = rig.link.0.lock().unwrap();
        a.mine.push("7002".into());
        a.mine_ids.push("i.x".into());
    }
    let out = ask(&mut rig, 7, put(&mine, &keys[1], None));
    assert_eq!(told(&out), [(7, Told::Moved)]);
    assert_eq!(orders(&rig), [names(&["i.b", "i.a", "i.x", "videos []"])]);
}

#[test]
fn a_new_order_needs_an_editable_playlist_its_own_rows_and_a_list_read_whole() {
    let (mut rig, mine, keys) = ordered(&["i.a", "i.b"]);
    let shared = card(&mut rig, 204, "Shared");
    for (request, write, result) in [
        (5, put(&shared, &keys[0], None), Told::Refused),
        (6, put(&mine, "w999-1-0", None), Told::NotListed),
        (7, put(&mine, &keys[1], Some("w999-1-0")), Told::NotListed),
    ] {
        assert_eq!(told(&ask(&mut rig, request, write)), [(request, result)]);
    }
    for (reply, result) in [
        (BrowseReply::Status(403), Told::Refused),
        (BrowseReply::Status(500), Told::AppleBusy),
        (BrowseReply::Status(429), Told::AppleBusy),
        (BrowseReply::Malformed, Told::CannotReorder),
        (BrowseReply::TooLarge, Told::CannotReorder),
    ] {
        rig.link.0.lock().unwrap().browse_replies.push_back(reply);
        let out = ask(&mut rig, 8, put(&mine, &keys[1], None));
        assert_eq!(told(&out), [(8, result)]);
    }
    assert!(sent(&rig).is_empty());
    for count in [100, 501] {
        // 100 with no total could be a first page whose link is missing.
        let ids: Vec<String> = (0..count).map(|n| format!("i.n{n}")).collect();
        let list: Vec<&str> = ids.iter().map(String::as_str).collect();
        let (mut rig, mine, keys) = ordered(&list);
        let out = ask(&mut rig, 7, put(&mine, &keys[1], None));
        assert_eq!(told(&out), [(7, Told::CannotReorder)], "{count}");
        assert!(sent(&rig).is_empty(), "{count}");
    }
}

/// Two moves in a row: the second one fits the order the first one made, and an old answer from Apple is not taken for a change
/// made elsewhere.
#[test]
fn a_second_move_builds_on_the_first_even_when_apple_answers_late() {
    let (mut rig, mine, keys) = ordered(&["i.a", "i.b", "i.c"]);
    let out = ask(&mut rig, 7, put(&mine, &keys[2], None));
    assert_eq!(told(&out), [(7, Told::Moved)]);
    rig.link.0.lock().unwrap().mine_lag = Some((1, names(&["i.a", "i.b", "i.c"])));
    let out = ask(&mut rig, 8, put(&mine, &keys[1], Some(&keys[2])));
    assert_eq!(told(&out), [(8, Told::Moved)]);
    assert_eq!(
        orders(&rig)[1..],
        [names(&["i.c", "i.b", "i.a", "videos []"])]
    );
}

/// Songs Banana has just added must be in what Apple returns before the list goes back, or they would be lost.
#[test]
fn an_addition_apple_does_not_show_yet_stops_a_new_order() {
    let (mut rig, mine, keys) = ordered(&["i.a", "i.b"]);
    assert_eq!(
        told(&ask(&mut rig, 7, add(&mine, &["9100"]))),
        [(7, Told::Added)]
    );
    let out = ask(&mut rig, 8, put(&mine, &keys[1], None));
    assert_eq!(told(&out), [(8, Told::AppleBusy)]);
    assert!(orders(&rig).is_empty());
    {
        let mut a = rig.link.0.lock().unwrap();
        a.mine.push("9100".into());
        a.mine_ids.push("i.new".into());
    }
    let out = ask(&mut rig, 9, put(&mine, &keys[1], None));
    assert_eq!(told(&out), [(9, Told::Moved)]);
    assert_eq!(orders(&rig), [names(&["i.b", "i.a", "i.new", "videos []"])]);
}

#[test]
fn an_unclear_answer_to_a_new_order_is_told_and_nothing_is_sent_again() {
    for (reply, result) in [(Some(500), Told::Unconfirmed), (Some(403), Told::Refused)] {
        let (mut rig, mine, keys) = ordered(&["i.a", "i.b"]);
        rig.link.0.lock().unwrap().write_replies.push_back(reply);
        let out = ask(&mut rig, 7, put(&mine, &keys[1], None));
        assert_eq!(told(&out), [(7, result)]);
        rig.drain(Duration::from_millis(60));
        assert_eq!(orders(&rig).len(), 1);
    }
}

/// The sign-in goes while the playlist is read: its order is never sent, not even after the next sign-in.
#[test]
fn a_new_order_waiting_for_its_reading_dies_with_its_account() {
    let (mut rig, mine, keys) = ordered(&["i.a", "i.b"]);
    rig.link.0.lock().unwrap().browse_hold = true;
    rig.send(WorkerMsg::Requests(vec![AppleRequest::LibraryWrite {
        request: 7,
        write: put(&mine, &keys[1], None),
    }]));
    rig.send(auth(AuthState::SignedOut));
    {
        let mut a = rig.link.0.lock().unwrap();
        a.browse_hold = false;
        let held = std::mem::take(&mut a.browse_held);
        a.inbox.extend(held);
    }
    rig.send(auth(AuthState::SignedIn));
    let out = rig.drain(Duration::from_millis(500));
    assert!(told(&out).is_empty(), "the host ended the request itself");
    assert!(sent(&rig).is_empty());
}

/// The removed song was the last one shown, so an old list still starts with the rows on the page.
#[test]
fn an_old_list_never_brings_back_a_removed_song() {
    for reply in [None, Some(500)] {
        let ids: Vec<String> = (0..26).map(|n| format!("i.n{n}")).collect();
        let list: Vec<&str> = ids.iter().map(String::as_str).collect();
        let (mut rig, mine, keys) = ordered(&list);
        rig.link.0.lock().unwrap().write_replies.push_back(reply);
        let remove = Ask::RemoveFromPlaylist {
            playlist: mine.reference.clone(),
            row: keys[24].clone(),
        };
        ask(&mut rig, 7, remove);
        // The page reads it again too, and also gets the old list.
        let keys = rows(&mut rig, 210, &mine);
        let out = ask(&mut rig, 8, put(&mine, &keys[1], None));
        assert_eq!(told(&out), [(8, Told::AppleBusy)]);
        assert!(orders(&rig).is_empty());
    }
    let ids: Vec<String> = (0..26).map(|n| format!("i.n{n}")).collect();
    let list: Vec<&str> = ids.iter().map(String::as_str).collect();
    let (mut rig, mine, keys) = ordered(&list);
    let remove = Ask::RemoveFromPlaylist {
        playlist: mine.reference.clone(),
        row: keys[24].clone(),
    };
    assert_eq!(told(&ask(&mut rig, 7, remove)), [(7, Told::Removed)]);
    let out = ask(&mut rig, 8, put(&mine, &keys[1], None));
    assert_eq!(
        told(&out),
        [(8, Told::AppleBusy)],
        "without reading the page again"
    );
    {
        let mut a = rig.link.0.lock().unwrap();
        a.mine.remove(24);
        a.mine_ids.remove(24);
    }
    let out = ask(&mut rig, 9, put(&mine, &keys[1], None));
    assert_eq!(told(&out), [(9, Told::Moved)]);
    assert!(!orders(&rig)[0].contains(&"i.n24".to_owned()));
}

#[test]
fn an_old_list_never_drops_a_second_copy_just_added() {
    let (mut rig, mine, keys) = ordered(&["i.a", "i.b"]);
    assert_eq!(
        told(&ask(&mut rig, 7, add(&mine, &["7000"]))),
        [(7, Told::Added)]
    );
    let out = ask(&mut rig, 8, put(&mine, &keys[1], None));
    assert_eq!(told(&out), [(8, Told::AppleBusy)]);
    {
        let mut a = rig.link.0.lock().unwrap();
        a.mine.push("7000".into());
        a.mine_ids.push("i.a".into());
    }
    let out = ask(&mut rig, 9, put(&mine, &keys[1], None));
    assert_eq!(told(&out), [(9, Told::Moved)]);
    // Moved back: a list from before the addition starts as the page shows it again.
    {
        let mut a = rig.link.0.lock().unwrap();
        a.mine.pop();
        a.mine_ids = names(&["i.b", "i.a"]);
    }
    let out = ask(&mut rig, 10, put(&mine, &keys[0], None));
    assert_eq!(told(&out), [(10, Told::AppleBusy)]);
    assert_eq!(orders(&rig), [names(&["i.b", "i.a", "i.a", "videos []"])]);
}

/// Apple does not say which playlist it made, so any that was not listed before waits.
#[test]
fn a_playlist_that_may_have_just_been_made_waits() {
    for (songs, listed_before, result) in [
        (&["1"][..], false, Told::AppleBusy),
        (&["1"], true, Told::Moved),
        (&[], false, Told::Moved),
    ] {
        let mut rig = signed_in(Duration::from_millis(400), &["7000", "7001"]);
        if listed_before {
            card(&mut rig, 201, "Mine");
        }
        let new = Ask::NewPlaylist {
            name: "New".into(),
            songs: names(songs),
        };
        assert_eq!(told(&ask(&mut rig, 7, new)), [(7, Told::Added)]);
        let mine = card(&mut rig, 202, "Mine");
        let keys = rows(&mut rig, 203, &mine);
        let out = ask(&mut rig, 8, put(&mine, &keys[1], None));
        assert_eq!(told(&out), [(8, result)], "{songs:?} {listed_before}");
    }
}

/// The songs added are the last ones already, so the end of an old list looks like the new one.
#[test]
fn an_old_list_that_ends_with_the_added_songs_is_told_apart() {
    for (songs, reread) in [
        (&["7001"][..], false),
        (&["7001"], true),
        (&["7000", "7001"], false),
        (&["7000", "7001"], true),
    ] {
        let (mut rig, mine, mut keys) = ordered(&["i.a", "i.b"]);
        ask(&mut rig, 7, add(&mine, songs));
        if reread {
            keys = rows(&mut rig, 210, &mine);
        }
        let out = ask(&mut rig, 8, put(&mine, &keys[1], None));
        assert_eq!(told(&out), [(8, Told::AppleBusy)], "{songs:?} {reread}");
        assert!(orders(&rig).is_empty(), "{songs:?} {reread}");
        {
            let mut a = rig.link.0.lock().unwrap();
            for song in songs {
                a.mine.push((*song).to_owned());
                let id = if *song == "7000" { "i.a" } else { "i.b" };
                a.mine_ids.push(id.into());
            }
        }
        let out = ask(&mut rig, 9, put(&mine, &keys[1], None));
        assert_eq!(told(&out), [(9, Told::Moved)], "{songs:?} {reread}");
        assert_eq!(orders(&rig)[0].len(), 2 + songs.len() + 1);
    }
}

/// Nobody knows how the playlist ended before the addition, so even a list that shows it waits.
#[test]
fn an_addition_to_a_playlist_not_loaded_whole_waits() {
    let mut rig = signed_in(Duration::from_millis(400), &["7000", "7001"]);
    let mine = card(&mut rig, 201, "Mine");
    ask(&mut rig, 7, add(&mine, &["7001"]));
    let keys = rows(&mut rig, 203, &mine);
    let out = ask(&mut rig, 8, put(&mine, &keys[1], None));
    assert_eq!(told(&out), [(8, Told::AppleBusy)], "never opened before");

    let ids: Vec<String> = (0..30).map(|n| format!("i.n{n}")).collect();
    let list: Vec<&str> = ids.iter().map(String::as_str).collect();
    let (mut rig, mine, keys) = ordered(&list);
    assert_eq!(keys.len(), 25);
    ask(&mut rig, 7, add(&mine, &["7029"]));
    let out = ask(&mut rig, 8, put(&mine, &keys[1], None));
    assert_eq!(told(&out), [(8, Told::AppleBusy)], "partly loaded");
    assert!(orders(&rig).is_empty());

    // A full page may have a next link nobody could read, and a hidden entry may be a copy of the added song.
    for list in [&list[..25], &["i.a", "i.b", "i.v1"]] {
        let (mut rig, mine, keys) = ordered(list);
        ask(&mut rig, 7, add(&mine, &["7001"]));
        {
            let mut a = rig.link.0.lock().unwrap();
            a.mine.push("7001".into());
            a.mine_ids.push("i.again".into());
        }
        let out = ask(&mut rig, 8, put(&mine, &keys[1], None));
        assert_eq!(told(&out), [(8, Told::AppleBusy)], "{}", list.len());
        assert!(orders(&rig).is_empty());
    }
}
