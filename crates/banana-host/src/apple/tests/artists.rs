use super::*;

fn named(id: &str, name: &str) -> AppleArtistCredit {
    AppleArtistCredit {
        id: cid(id),
        name: Some(PlainText::sanitize(name)),
    }
}

fn artist_page(
    router: &mut Router,
    request: u32,
    songs: Vec<TrackMeta>,
    albums: Vec<AppleAlbum>,
) -> Vec<Outbound> {
    ask_artist(router, request, "5765");
    router.apple_event(AppleEvent::ArtistPage {
        play_excluded: Vec::new(),
        motion: false,
        banner: false,
        singles: None,
        appears_on: None,
        latest: None,
        similar: Vec::new(),
        years: Vec::new(),
        request,
        artist: cid("5765"),
        name: PlainText::sanitize("Band"),
        songs,
        albums,
    })
}

#[test]
fn the_page_may_open_only_artists_the_router_handed_out_and_only_while_connected() {
    let (mut router, _) = router();
    // Nobody has named this artist yet: the request ends at once with its own code.
    assert!(not_listed(&open_artist(&mut router, 3, "5765"), 3));
    assert!(router.take_apple_requests().is_empty());
    // The artist of a song the router knows is named by a `TrackArtists` event.
    found(&mut router, &[apple("100", "Song")]);
    let out = router.apple_event(AppleEvent::TrackArtists(vec![
        (cid("100"), credit("5765")),
        (cid("999"), credit("777")),
    ]));
    let [Outbound::AppleTrackArtists { tracks }] = out.as_slice() else {
        panic!("{out:?}");
    };
    assert_eq!(
        tracks.len(),
        1,
        "a song the router never handed out is not passed on"
    );
    assert_eq!(
        (tracks[0].id.as_str(), tracks[0].artist.as_str()),
        ("100", "5765")
    );
    assert!(not_listed(&open_artist(&mut router, 4, "777"), 4));
    assert!(open_artist(&mut router, 5, "5765").is_empty());
    assert_eq!(
        router.take_apple_requests(),
        [AppleRequest::Artist {
            request: 5,
            artist: cid("5765")
        }]
    );
    // Not connected any more: a calm failure that names the request, and nothing is sent.
    router.apple_event(AppleEvent::Status {
        state: AppleState::Recovering,
        reason: None,
    });
    let out = open_artist(&mut router, 6, "5765");
    assert!(
        matches!(
            out.as_slice(),
            [Outbound::AppleArtistFailed {
                request: 6,
                code: AppleArtistFailure::AppleUnavailable
            }]
        ),
        "{out:?}"
    );
    assert!(router.take_apple_requests().is_empty());
    // Nothing at all to name: no message.
    assert!(
        router
            .apple_event(AppleEvent::TrackArtists(Vec::new()))
            .is_empty()
    );
    assert!(
        router
            .apple_event(AppleEvent::TrackArtists(vec![(cid("999"), credit("1"))]))
            .is_empty()
    );
}

#[test]
fn every_credited_artist_of_a_song_is_passed_on_with_its_own_id_and_may_be_opened() {
    let (mut router, _) = router();
    found(&mut router, &[apple("100", "Revenant")]);
    let long = "x".repeat(banana_ipc::MAX_APPLE_CREDIT_NAME_BYTES + 1);
    let mut credits = vec![
        named("5765", "Loathe"),
        named("6001", "NOWHERE2RUN"),
        named("5765", "Loathe again"),
        named("6002", &long),
    ];
    credits.extend((0..10).map(|n| named(&format!("{}", 7000 + n), "Guest")));
    let out = router.apple_event(AppleEvent::TrackArtists(vec![(cid("100"), credits)]));
    let [Outbound::AppleTrackArtists { tracks }] = out.as_slice() else {
        panic!("{out:?}");
    };
    let t = &tracks[0];
    // The first stays first; the second keeps its own id; a repeat counts once; an over-long name is dropped, not the
    // artist; and the list is capped.
    assert_eq!(t.artist.as_str(), "5765");
    assert_eq!(t.artists.len(), banana_ipc::MAX_APPLE_SONG_ARTISTS);
    assert_eq!(
        t.artists
            .iter()
            .take(3)
            .map(|a| (a.id.as_str(), a.name.as_ref().map(PlainText::as_str)))
            .collect::<Vec<_>>(),
        [
            ("5765", Some("Loathe")),
            ("6001", Some("NOWHERE2RUN")),
            ("6002", None)
        ]
    );
    // The second artist may be opened as its own page, as may every credit passed on; one past the cap may not.
    for (n, id) in [(1, "6001"), (2, "5765"), (3, "6002"), (4, "7002")] {
        assert!(!not_listed(&open_artist(&mut router, n, id), n), "{id}");
    }
    assert!(not_listed(&open_artist(&mut router, 5, "7003"), 5));
    // A song with no credits at all names nothing.
    assert!(
        router
            .apple_event(AppleEvent::TrackArtists(vec![(cid("100"), Vec::new())]))
            .is_empty()
    );
}

#[test]
fn many_songs_with_long_credits_are_split_so_every_message_fits_a_frame() {
    let (mut router, _) = router();
    let songs: Vec<TrackMeta> = (0..MAX_APPLE_RESULTS)
        .map(|n| apple(&format!("{}", 100 + n), "Song"))
        .collect();
    found(&mut router, &songs);
    // The worst case: the longest ids and names that need the most escaping.
    let name = "\"".repeat(banana_ipc::MAX_APPLE_CREDIT_NAME_BYTES);
    let pairs: Vec<(CatalogId, Vec<AppleArtistCredit>)> = (0..MAX_APPLE_RESULTS)
        .map(|n| {
            let credits = (0..banana_ipc::MAX_APPLE_SONG_ARTISTS)
                .map(|k| named(&format!("{}{:0>120}", k, n), &name))
                .collect();
            (cid(&format!("{}", 100 + n)), credits)
        })
        .collect();
    let out = router.apple_event(AppleEvent::TrackArtists(pairs));
    assert_eq!(
        out.len(),
        MAX_APPLE_RESULTS.div_ceil(TRACK_ARTISTS_PER_MESSAGE)
    );
    let mut total = 0;
    for message in &out {
        let Outbound::AppleTrackArtists { tracks } = message else {
            panic!("{message:?}");
        };
        total += tracks.len();
        assert!(tracks.len() <= TRACK_ARTISTS_PER_MESSAGE);
        assert!(banana_ipc::encode(message).expect("encodes").len() <= MAX_FRAME_BYTES);
    }
    assert_eq!(total, MAX_APPLE_RESULTS);
}

#[test]
fn an_artist_page_fills_the_allowlist_and_is_capped() {
    let (mut router, _) = router();
    let mut songs: Vec<TrackMeta> = (0..40)
        .map(|n| apple(&format!("{}", 100 + n), "t"))
        .collect();
    songs.insert(0, local(1));
    let albums: Vec<AppleAlbum> = (0..40).map(|n| album(&format!("{}", 500 + n))).collect();
    let out = artist_page(&mut router, 5, songs, albums);
    let [
        Outbound::AppleArtistPage {
            request: 5,
            artist,
            name,
            songs,
            albums,
            ..
        },
    ] = out.as_slice()
    else {
        panic!("{out:?}");
    };
    assert_eq!((artist.as_str(), name.as_str()), ("5765", "Band"));
    assert_eq!(songs.len(), MAX_APPLE_ARTIST_SONGS);
    assert_eq!(albums.len(), MAX_APPLE_ARTIST_ALBUMS);
    assert!(
        songs
            .iter()
            .all(|t| matches!(t.identity, TrackIdentity::Catalog(_)))
    );
    // The songs may be queued now, and the artist may be opened again (a retry or a later visit).
    assert!(
        router
            .allowed_apple_track(&apple("100", "t").identity)
            .is_some()
    );
    assert!(
        router
            .allowed_apple_track(&apple("119", "t").identity)
            .is_some()
    );
    assert!(
        router
            .allowed_apple_track(&apple("120", "t").identity)
            .is_none(),
        "cut from the page"
    );
    assert!(open_artist(&mut router, 6, "5765").is_empty());
    assert_eq!(router.take_apple_requests().len(), 1);
}

fn similar(id: &str) -> AppleSimilarArtist {
    AppleSimilarArtist {
        id: cid(id),
        name: PlainText::sanitize("Similar"),
    }
}

#[test]
fn similar_artists_join_the_artists_the_page_may_open_and_are_capped_and_cleaned() {
    let (mut router, _) = router();
    ask_artist(&mut router, 5, "5765");
    let mut named: Vec<AppleSimilarArtist> = vec![similar("5765"), similar("800"), similar("800")];
    named.extend((0..30).map(|n| similar(&format!("{}", 900 + n))));
    let out = router.apple_event(AppleEvent::ArtistPage {
        play_excluded: Vec::new(),
        motion: false,
        banner: false,
        singles: None,
        appears_on: None,
        request: 5,
        artist: cid("5765"),
        name: PlainText::sanitize("Band"),
        songs: vec![apple("100", "t")],
        albums: vec![album("500")],
        latest: Some(Box::new(album("500"))),
        similar: named,
        years: vec![
            AppleSongYear {
                id: cid("100"),
                year: 2018,
            },
            AppleSongYear {
                id: cid("100"),
                year: 1999,
            },
            AppleSongYear {
                id: cid("777"),
                year: 2001,
            },
        ],
    });
    let [
        Outbound::AppleArtistPage {
            similar,
            years,
            latest,
            ..
        },
    ] = out.as_slice()
    else {
        panic!("{out:?}");
    };
    assert_eq!(similar.len(), MAX_APPLE_ARTIST_SIMILAR);
    let ids: Vec<_> = similar.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(
        &ids[..3],
        ["800", "900", "901"],
        "not itself, and not twice"
    );
    assert_eq!(latest.as_ref().map(|a| a.id.as_str()), Some("500"));
    let years: Vec<_> = years.iter().map(|y| (y.id.as_str(), y.year)).collect();
    assert_eq!(years, [("100", 2018)], "one year, for a song the page has");
    // Each similar artist may be opened now; one cut from the page may not.
    assert!(open_artist(&mut router, 6, "800").is_empty());
    assert_eq!(router.take_apple_requests().len(), 1);
    assert!(not_listed(&open_artist(&mut router, 7, "930"), 7));
    // Their pictures go out only for the kind and page that named them.
    assert!(
        picture(&mut router, 5, ArtistArtKind::Artist, "800", COVER).is_empty(),
        "a similar artist is not the page's artist"
    );
    assert_eq!(
        picture(&mut router, 5, ArtistArtKind::Similar, "800", COVER).len(),
        1
    );
    assert!(picture(&mut router, 5, ArtistArtKind::Similar, "930", COVER).is_empty());
    assert!(picture(&mut router, 6, ArtistArtKind::Similar, "900", COVER).is_empty());
    // The latest release has its own picture, also when it is one of the albums.
    assert_eq!(
        picture(&mut router, 5, ArtistArtKind::Album, "500", COVER).len(),
        1
    );
}

#[test]
fn the_latest_release_may_have_a_picture_when_it_is_not_one_of_the_albums() {
    let (mut router, _) = router();
    ask_artist(&mut router, 5, "5765");
    router.apple_event(AppleEvent::ArtistPage {
        play_excluded: Vec::new(),
        motion: false,
        banner: false,
        singles: None,
        appears_on: None,
        request: 5,
        artist: cid("5765"),
        name: PlainText::sanitize("Band"),
        songs: Vec::new(),
        albums: vec![album("500")],
        latest: Some(Box::new(album("600"))),
        similar: Vec::new(),
        years: Vec::new(),
    });
    assert_eq!(
        picture(&mut router, 5, ArtistArtKind::Album, "600", COVER).len(),
        1
    );
    assert!(picture(&mut router, 5, ArtistArtKind::Album, "601", COVER).is_empty());
}

#[test]
fn similar_artists_are_forgotten_with_the_account() {
    let (mut router, _) = router();
    router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(None)));
    ask_artist(&mut router, 5, "5765");
    router.apple_event(AppleEvent::ArtistPage {
        play_excluded: Vec::new(),
        motion: false,
        banner: false,
        singles: None,
        appears_on: None,
        request: 5,
        artist: cid("5765"),
        name: PlainText::sanitize("Band"),
        songs: Vec::new(),
        albums: Vec::new(),
        latest: None,
        similar: vec![similar("800")],
        years: Vec::new(),
    });
    assert!(open_artist(&mut router, 6, "800").is_empty());
    router.take_apple_requests();
    router.apple_event(AppleEvent::Account(AppleAccount::SignedOut));
    router.apple_event(AppleEvent::Status {
        state: AppleState::Connected,
        reason: None,
    });
    assert!(not_listed(&open_artist(&mut router, 7, "800"), 7));
}

#[test]
fn an_artist_picture_for_the_discord_card_is_kept_per_song_and_forgotten_with_the_account() {
    use banana_core::ids::TrackIdentity;
    const PICTURE: &str = "https://is1-ssl.mzstatic.com/image/thumb/a/artist.jpg/300x300bb.jpg";
    let (mut router, _) = router();
    router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(None)));
    let song = TrackIdentity::Catalog(cid("100"));
    assert_eq!(router.artist_picture(&song), None);
    let out = router.apple_event(AppleEvent::ArtistPictures(vec![(
        cid("100"),
        PICTURE.to_owned(),
    )]));
    assert!(out.is_empty(), "nothing goes to the page");
    assert_eq!(router.artist_picture(&song), Some(PICTURE));
    assert_eq!(
        router.artist_picture(&TrackIdentity::Catalog(cid("101"))),
        None
    );
    router.apple_event(AppleEvent::Account(AppleAccount::SignedOut));
    assert_eq!(router.artist_picture(&song), None);
}

#[test]
fn a_picture_goes_to_the_page_only_for_a_listed_page_and_item() {
    let (mut router, _) = router();
    assert!(
        picture(&mut router, 5, ArtistArtKind::Artist, "5765", COVER).is_empty(),
        "no page yet"
    );
    artist_page(&mut router, 5, vec![apple("100", "t")], vec![album("500")]);
    for (kind, id) in [
        (ArtistArtKind::Artist, "5765"),
        (ArtistArtKind::Album, "500"),
        (ArtistArtKind::Song, "100"),
    ] {
        let out = picture(&mut router, 5, kind, id, COVER);
        assert!(
            matches!(out.as_slice(), [Outbound::AppleArtPage { page: banana_ipc::ArtPage::Artist { request: 5 }, items, .. }]
                if items[0].slot == banana_ipc::ArtSlot::Picture { role: kind, id: cid(id) }),
            "{kind:?} {id}: {out:?}"
        );
    }
    // Another page, another kind for the same id, and an id the page did not name.
    artist_page(&mut router, 6, vec![apple("100", "t")], vec![album("500")]);
    assert!(
        picture(&mut router, 7, ArtistArtKind::Album, "500", COVER).is_empty(),
        "another page"
    );
    assert!(
        picture(&mut router, 6, ArtistArtKind::Song, "500", COVER).is_empty(),
        "wrong kind"
    );
    assert!(
        picture(&mut router, 6, ArtistArtKind::Album, "501", COVER).is_empty(),
        "not on the page"
    );
    assert_eq!(
        picture(&mut router, 6, ArtistArtKind::Album, "500", COVER).len(),
        1
    );
}

#[test]
fn a_picture_must_be_a_local_art_path() {
    let (mut router, _) = router();
    artist_page(&mut router, 5, vec![apple("100", "t")], Vec::new());
    for bad in [
        "https://is1-ssl.mzstatic.com/image/a.jpg",
        "//is1-ssl.mzstatic.com/image/a.jpg",
        "http://localhost/art/0123456789abcdef0123456789abcdef.jpg",
        "banana://localhost/art/0123456789abcdef0123456789abcdef.jpg",
        "/art/0123456789ABCDEF0123456789abcdef.jpg",
        "/art/0123456789abcdef0123456789abcdef.gif",
        "/art/0123456789abcdef.jpg",
        "/art/../0123456789abcdef0123456789abcdef.jpg",
        "/art/0123456789abcdef0123456789abcdef.jpg?x=1",
        "javascript:alert(1)",
        "data:image/png;base64,AAAA",
        "",
    ] {
        assert!(
            picture(&mut router, 5, ArtistArtKind::Song, "100", bad).is_empty(),
            "{bad}"
        );
    }
    assert_eq!(
        picture(&mut router, 5, ArtistArtKind::Song, "100", COVER).len(),
        1
    );
}

#[test]
fn pictures_are_kept_for_the_latest_pages_only_and_a_new_answer_replaces_its_request() {
    let (mut router, _) = router();
    for request in 1..=ARTIST_ART_PAGES as u32 + 1 {
        artist_page(&mut router, request, vec![apple("100", "t")], Vec::new());
    }
    assert!(
        picture(&mut router, 1, ArtistArtKind::Artist, "5765", COVER).is_empty(),
        "the oldest page"
    );
    assert_eq!(
        picture(&mut router, 2, ArtistArtKind::Artist, "5765", COVER).len(),
        1
    );
    assert!(router.apple.artist_art.len() <= ARTIST_ART_PAGES);
    // The same request answered again lists its pictures again.
    artist_page(&mut router, 3, vec![apple("101", "u")], Vec::new());
    assert!(
        picture(&mut router, 3, ArtistArtKind::Song, "100", COVER).is_empty(),
        "the old answer is gone"
    );
    assert_eq!(
        picture(&mut router, 3, ArtistArtKind::Song, "101", COVER).len(),
        1
    );
}

#[test]
fn a_failed_artist_page_names_its_request() {
    let (mut router, _) = router();
    for (failure, code) in [
        (AppleArtistFailure::AppleBusy, AppleArtistFailure::AppleBusy),
        (AppleArtistFailure::NotFound, AppleArtistFailure::NotFound),
        (
            AppleArtistFailure::AppleUnavailable,
            AppleArtistFailure::AppleUnavailable,
        ),
    ] {
        ask_artist(&mut router, 9, "5765");
        let out = router.apple_event(AppleEvent::ArtistFailed {
            request: 9,
            failure,
        });
        assert!(
            matches!(out.as_slice(), [Outbound::AppleArtistFailed { request: 9, code: c }] if *c == code),
            "{out:?}"
        );
        // The request is over: the same answer again, or one for a request nobody made, is dropped.
        assert!(
            router
                .apple_event(AppleEvent::ArtistFailed {
                    request: 9,
                    failure
                })
                .is_empty()
        );
    }
    assert!(
        router
            .apple_event(AppleEvent::ArtistFailed {
                request: 77,
                failure: AppleArtistFailure::NotFound
            })
            .is_empty()
    );
}

#[test]
fn artists_are_remembered_up_to_a_cap_and_forgotten_with_the_account() {
    let (mut router, _) = router();
    found(&mut router, &[apple("100", "t")]);
    let many: Vec<(CatalogId, Vec<AppleArtistCredit>)> = (0..APPLE_ARTIST_CAP as u32 + 10)
        .map(|n| (cid("100"), credit(&format!("{}", 10_000 + n))))
        .collect();
    for chunk in many.chunks(MAX_APPLE_RESULTS) {
        router.apple_event(AppleEvent::TrackArtists(chunk.to_vec()));
    }
    assert_eq!(router.apple.artists.len(), APPLE_ARTIST_CAP);
    assert!(
        not_listed(&open_artist(&mut router, 1, "10000"), 1),
        "the oldest is forgotten, and the page is told so"
    );
    let newest = format!("{}", 10_000 + APPLE_ARTIST_CAP as u32 + 9);
    assert!(open_artist(&mut router, 2, &newest).is_empty());
    // Ten were forgotten, so 10010 is the oldest and 10011 the next. Opening 10010, and naming 10011 again, keeps both
    // past one more artist: the one forgotten is 10012.
    assert!(open_artist(&mut router, 3, "10010").is_empty());
    for artist in ["10011", "90000"] {
        router.apple_event(AppleEvent::TrackArtists(vec![(cid("100"), credit(artist))]));
    }
    assert!(open_artist(&mut router, 4, "10010").is_empty());
    assert!(open_artist(&mut router, 5, "10011").is_empty());
    assert!(not_listed(&open_artist(&mut router, 6, "10012"), 6));
    // Sign out wipes the artists and the waiting pictures.
    artist_page(&mut router, 7, vec![apple("100", "t")], Vec::new());
    router.relay(Inbound::AppleSignOut);
    assert!(router.apple.artists.is_empty() && router.apple.artist_art.is_empty());
    assert!(picture(&mut router, 7, ArtistArtKind::Artist, "5765", COVER).is_empty());
}

#[test]
fn an_artist_page_nobody_asked_for_changes_nothing() {
    let (mut router, _) = router();
    let out = router.apple_event(AppleEvent::ArtistPage {
        play_excluded: Vec::new(),
        motion: false,
        banner: false,
        singles: None,
        appears_on: None,
        latest: None,
        similar: Vec::new(),
        years: Vec::new(),
        request: 5,
        artist: cid("5765"),
        name: PlainText::sanitize("Band"),
        songs: vec![apple("100", "t")],
        albums: vec![album("500")],
    });
    assert!(out.is_empty(), "{out:?}");
    assert!(router.apple.artists.is_empty());
    assert!(
        router
            .allowed_apple_track(&apple("100", "t").identity)
            .is_none()
    );
    assert!(picture(&mut router, 5, ArtistArtKind::Artist, "5765", COVER).is_empty());
    // A request settles once: its page is taken, and a second answer for it is dropped.
    let out = artist_page(&mut router, 6, vec![apple("100", "t")], Vec::new());
    assert_eq!(out.len(), 1);
    let out = router.apple_event(AppleEvent::ArtistPage {
        play_excluded: Vec::new(),
        motion: false,
        banner: false,
        singles: None,
        appears_on: None,
        latest: None,
        similar: Vec::new(),
        years: Vec::new(),
        request: 6,
        artist: cid("5765"),
        name: PlainText::sanitize("Band"),
        songs: vec![apple("101", "u")],
        albums: Vec::new(),
    });
    assert!(out.is_empty(), "{out:?}");
    assert!(
        router
            .allowed_apple_track(&apple("101", "u").identity)
            .is_none()
    );
}

#[test]
fn a_page_in_flight_at_sign_out_is_dropped_and_cannot_refill_the_allowlist() {
    let (mut router, _) = router();
    ask_artist(&mut router, 5, "5765");
    ask_artist(&mut router, 6, "5766");
    // The page signs out: each waiting request ends with a calm failure that names it.
    let out = router.relay(Inbound::AppleSignOut);
    let failed: Vec<(u32, AppleArtistFailure)> = out
        .iter()
        .filter_map(|m| match m {
            Outbound::AppleArtistFailed { request, code } => Some((*request, *code)),
            _ => None,
        })
        .collect();
    assert_eq!(
        failed,
        [
            (5, AppleArtistFailure::AppleUnavailable),
            (6, AppleArtistFailure::AppleUnavailable)
        ]
    );
    // Their pages arrive late: nothing is accepted, and the artist cannot be opened after a reconnect.
    for request in [5, 6] {
        let out = router.apple_event(AppleEvent::ArtistPage {
            play_excluded: Vec::new(),
            motion: false,
            banner: false,
            singles: None,
            appears_on: None,
            latest: None,
            similar: Vec::new(),
            years: Vec::new(),
            request,
            artist: cid("5765"),
            name: PlainText::sanitize("Band"),
            songs: vec![apple("100", "t")],
            albums: vec![album("500")],
        });
        assert!(out.is_empty(), "{out:?}");
    }
    assert!(
        router
            .apple_event(AppleEvent::ArtistFailed {
                request: 5,
                failure: AppleArtistFailure::NotFound
            })
            .is_empty()
    );
    router.apple_event(AppleEvent::Status {
        state: AppleState::Connected,
        reason: None,
    });
    assert!(not_listed(&open_artist(&mut router, 7, "5765"), 7));
    assert!(
        router
            .allowed_apple_track(&apple("100", "t").identity)
            .is_none()
    );
    assert!(picture(&mut router, 5, ArtistArtKind::Artist, "5765", COVER).is_empty());
}

#[test]
fn another_account_ends_the_waiting_artist_requests_too() {
    let (mut router, _) = router();
    router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
        "us", "aa",
    ))));
    ask_artist(&mut router, 5, "5765");
    // The same account again keeps the request.
    let out = router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
        "us", "aa",
    ))));
    assert!(
        !out.iter()
            .any(|m| matches!(m, Outbound::AppleArtistFailed { .. }))
    );
    // Another account: the request ends, and its page is dropped when it comes.
    let out = router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
        "us", "bb",
    ))));
    assert!(
        out.iter().any(|m| matches!(
            m,
            Outbound::AppleArtistFailed {
                request: 5,
                code: AppleArtistFailure::AppleUnavailable
            }
        )),
        "{out:?}"
    );
    let out = router.apple_event(AppleEvent::ArtistPage {
        play_excluded: Vec::new(),
        motion: false,
        banner: false,
        singles: None,
        appears_on: None,
        latest: None,
        similar: Vec::new(),
        years: Vec::new(),
        request: 5,
        artist: cid("5765"),
        name: PlainText::sanitize("Band"),
        songs: Vec::new(),
        albums: Vec::new(),
    });
    assert!(out.is_empty(), "{out:?}");
    assert!(router.apple.artists.is_empty());
}

#[test]
fn a_motion_header_is_asked_only_for_a_held_artist_and_only_the_latest_answer_passes() {
    let (mut router, _) = router();
    let ask = |router: &mut Router, id: u32, artist: Option<&str>, wide: bool| {
        router.relay_with_id(
            id,
            Inbound::AppleArtistMotion {
                artist: artist.map(cid),
                wide,
                still: false,
            },
        )
    };
    // An artist nobody named gets an empty answer, and whatever was held is dropped.
    assert!(matches!(
        ask(&mut router, 3, Some("5765"), true).as_slice(),
        [Outbound::AppleArtistMotion {
            request: 3,
            still: None,
            video: None
        }]
    ));
    assert_eq!(
        router.take_apple_requests(),
        [AppleRequest::CancelArtistMotion]
    );
    artist_page(&mut router, 4, Vec::new(), Vec::new());
    router.take_apple_requests();
    assert!(ask(&mut router, 5, Some("5765"), true).is_empty());
    assert_eq!(
        router.take_apple_requests(),
        [AppleRequest::ArtistMotion {
            request: 5,
            artist: cid("5765"),
            wide: true,
            still_only: false
        }]
    );
    let still = "/art/0123456789abcdef0123456789abcdef.jpg".to_owned();
    let video = "/media/0123456789abcdef0123456789abcdef.mp4".to_owned();
    let answer = |router: &mut Router, request: u32, video: &str| {
        router.apple_event(AppleEvent::ArtistMotion {
            request,
            still: Some(still.clone()),
            video: Some(video.to_owned()),
        })
    };
    assert!(
        answer(&mut router, 3, &video).is_empty(),
        "an older request"
    );
    assert!(answer(&mut router, 5, "https://example.com/a.mp4").is_empty());
    assert!(matches!(
        answer(&mut router, 5, &video).as_slice(),
        [Outbound::AppleArtistMotion {
            request: 5,
            still: Some(a),
            video: Some(b)
        }] if *a == still && *b == video
    ));
    // Leaving the page drops the header and needs no answer.
    assert!(ask(&mut router, 6, None, false).is_empty());
    assert_eq!(
        router.take_apple_requests(),
        [AppleRequest::CancelArtistMotion]
    );
    assert!(answer(&mut router, 5, &video).is_empty());
}
