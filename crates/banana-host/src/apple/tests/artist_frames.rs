use super::*;

/// A page at every in-bounds count, with `quotes` quote characters in each text (each one escaped to two bytes).
fn heavy_page(request: u32, quotes: usize) -> AppleEvent {
    let text = "\"".repeat(quotes);
    let track = |n: usize| TrackMeta {
        identity: TrackIdentity::Catalog(cid(&format!("{}", 100 + n))),
        library_id: None,
        title: PlainText::sanitize(&text),
        artist: PlainText::sanitize(&text),
        album: Some(PlainText::sanitize(&text)),
        duration_ms: Some(200_000),
    };
    let album_of = |n: usize| AppleAlbum {
        id: cid(&format!("{}", 500 + n)),
        name: PlainText::sanitize(&text),
        year: Some(2020),
        released: Some("2020-01-02".to_owned()),
        track_count: Some(10),
        reference: None,
    };
    AppleEvent::ArtistPage {
        play_excluded: Vec::new(),
        motion: false,
        banner: false,
        singles: None,
        appears_on: None,
        request,
        artist: cid("5765"),
        name: PlainText::sanitize(&text),
        songs: (0..MAX_APPLE_ARTIST_SONGS).map(track).collect(),
        albums: (0..MAX_APPLE_ARTIST_ALBUMS).map(album_of).collect(),
        latest: Some(Box::new(album_of(99))),
        similar: (0..MAX_APPLE_ARTIST_SIMILAR)
            .map(|n| AppleSimilarArtist {
                id: cid(&format!("{}", 800 + n)),
                name: PlainText::sanitize(&text),
            })
            .collect(),
        years: (0..MAX_APPLE_ARTIST_SONGS)
            .map(|n| AppleSongYear {
                id: cid(&format!("{}", 100 + n)),
                year: 2018,
            })
            .collect(),
    }
}

fn page_size(page: &Outbound) -> usize {
    serde_json::to_vec(page).expect("encodes").len()
}

#[test]
fn a_page_at_every_in_bounds_count_with_quote_heavy_text_is_cut_to_fit_one_frame() {
    // The optional parts push this one past the frame: it is the shape Sol measured (more than 65,536 bytes encoded).
    let whole = {
        let AppleEvent::ArtistPage {
            request,
            artist,
            name,
            songs,
            albums,
            latest,
            similar,
            years,
            ..
        } = heavy_page(5, 320)
        else {
            unreachable!()
        };
        Outbound::AppleArtistPage {
            play_excluded: Vec::new(),
            motion: false,
            banner: false,
            singles: None,
            appears_on: None,
            request,
            artist,
            name,
            songs,
            albums,
            latest: latest.map(|a| *a),
            similar,
            years,
        }
    };
    assert!(
        page_size(&whole) > MAX_FRAME_BYTES,
        "the fixture is over the cap: {}",
        page_size(&whole)
    );
    let (mut router, _) = router();
    ask_artist(&mut router, 5, "5765");
    let out = router.apple_event(heavy_page(5, 320));
    let [
        page @ Outbound::AppleArtistPage {
            songs,
            albums,
            similar,
            years,
            ..
        },
    ] = out.as_slice()
    else {
        panic!("the page is not lost: {}", out.len());
    };
    // The real encode takes it.
    let frame = banana_ipc::encode(page).expect("one frame");
    assert!(frame.len() - 4 <= MAX_FRAME_BYTES);
    // The optional parts went first; the core is whole.
    assert_eq!(songs.len(), MAX_APPLE_ARTIST_SONGS);
    assert_eq!(albums.len(), MAX_APPLE_ARTIST_ALBUMS);
    assert!(similar.len() < MAX_APPLE_ARTIST_SIMILAR && years.is_empty());
    // What was cut is not allowed, and what was kept is.
    assert!(open_artist(&mut router, 6, "800").is_empty() == !similar.is_empty());
    router.take_apple_requests();
    let last_similar = format!("{}", 800 + MAX_APPLE_ARTIST_SIMILAR - 1);
    assert!(not_listed(&open_artist(&mut router, 7, &last_similar), 7));
    assert_eq!(
        picture(&mut router, 5, ArtistArtKind::Similar, &last_similar, COVER).len(),
        0,
        "a cut artist has no picture"
    );
}

#[test]
fn a_page_of_the_longest_texts_loses_songs_before_it_loses_the_frame_and_never_silently() {
    // Every text at its 1,024 byte bound, all quotes: the core alone is over one frame.
    let (mut router, _) = router();
    ask_artist(&mut router, 5, "5765");
    let out = router.apple_event(heavy_page(5, 1024));
    let [
        page @ Outbound::AppleArtistPage {
            songs,
            latest,
            similar,
            years,
            ..
        },
    ] = out.as_slice()
    else {
        panic!("a page, not a silent drop: {}", out.len());
    };
    assert!(banana_ipc::encode(page).is_ok());
    assert!(songs.len() < MAX_APPLE_ARTIST_SONGS);
    assert!(latest.is_none() && similar.is_empty() && years.is_empty());
    // The songs that were cut are not allowed, the ones kept are.
    let kept = songs.len();
    assert!(
        router
            .allowed_apple_track(&apple(&format!("{}", 100 + kept - 1), "t").identity)
            .is_some()
    );
    assert!(
        router
            .allowed_apple_track(&apple(&format!("{}", 100 + kept), "t").identity)
            .is_none()
    );
}

#[test]
fn a_page_that_cannot_be_made_to_fit_ends_its_request_with_a_failure_that_names_it() {
    let (mut router, _) = router();
    router.apple.page_cap = Some(40);
    ask_artist(&mut router, 5, "5765");
    let out = router.apple_event(heavy_page(5, 10));
    assert!(
        matches!(
            out.as_slice(),
            [Outbound::AppleArtistFailed {
                request: 5,
                code: AppleArtistFailure::AppleUnavailable
            }]
        ),
        "{out:?}"
    );
    // Nothing of it was allowed, and its request is over.
    assert!(
        router
            .allowed_apple_track(&apple("100", "t").identity)
            .is_none()
    );
    assert!(picture(&mut router, 5, ArtistArtKind::Artist, "5765", COVER).is_empty());
    assert!(
        router.apple_event(heavy_page(5, 10)).is_empty(),
        "the request settles once"
    );
}
