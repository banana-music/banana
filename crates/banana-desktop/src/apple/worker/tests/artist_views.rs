use super::*;

#[test]
fn an_artist_page_carries_the_latest_release_similar_artists_and_song_years_with_their_pictures() {
    let mut rig = new_rig(&[]).showing();
    {
        let mut a = rig.link.0.lock().unwrap();
        a.artist_songs = vec!["201".into(), "202".into()];
        a.artist_albums = vec!["301".into(), "302".into()];
        a.artist_latest = Some("399".into());
        a.artist_similar = vec!["5801".into(), "5765".into(), "5802".into()];
        a.artist_art = Art::Own;
    }
    rig.send(artist_request(9, "5765"));
    let first = rig.until(|seen| !events(seen).is_empty());
    let AppleEvent::ArtistPage {
        albums,
        latest,
        similar,
        years,
        ..
    } = events(&first)[0]
    else {
        panic!("the page is first: {first:?}");
    };
    assert_eq!(albums.len(), 2);
    let latest = latest.as_ref().expect("a latest release");
    assert_eq!(
        (
            latest.id.as_str(),
            latest.year,
            latest.released.as_deref(),
            latest.track_count
        ),
        ("399", Some(2024), Some("2024-05-06"), Some(5))
    );
    // The artist is never similar to itself.
    let names: Vec<_> = similar
        .iter()
        .map(|s| (s.id.as_str(), s.name.as_str()))
        .collect();
    assert_eq!(names, [("5801", "Similar 5801"), ("5802", "Similar 5802")]);
    let years: Vec<_> = years.iter().map(|y| (y.id.as_str(), y.year)).collect();
    assert_eq!(years, [("201", 2018), ("202", 2018)]);
    // 1 artist, 1 latest, 2 songs, 2 albums and 2 similar artists: eight images.
    let out = rig.until(|seen| pictures(seen).len() == 8);
    let mut got: Vec<_> = pictures(&out)
        .into_iter()
        .map(|(r, k, id, _)| (r, format!("{k:?}"), id))
        .collect();
    got.sort();
    assert_eq!(
        got,
        [
            (9, "Album".to_owned(), "301".to_owned()),
            (9, "Album".to_owned(), "302".to_owned()),
            (9, "Album".to_owned(), "399".to_owned()),
            (9, "Artist".to_owned(), "5765".to_owned()),
            (9, "Similar".to_owned(), "5801".to_owned()),
            (9, "Similar".to_owned(), "5802".to_owned()),
            (9, "Song".to_owned(), "201".to_owned()),
            (9, "Song".to_owned(), "202".to_owned()),
        ]
    );
}

#[test]
fn an_artist_page_with_none_of_the_new_views_is_the_page_it_was() {
    let mut rig = new_rig(&[]);
    {
        let mut a = rig.link.0.lock().unwrap();
        a.artist_songs = vec!["201".into()];
        a.artist_albums = vec!["301".into()];
    }
    rig.send(artist_request(9, "5765"));
    let first = rig.until(|seen| !events(seen).is_empty());
    let AppleEvent::ArtistPage {
        latest, similar, ..
    } = events(&first)[0]
    else {
        panic!("the page is first: {first:?}");
    };
    // No latest release view: the album the page lists stands in for it.
    assert_eq!(latest.as_ref().map(|a| a.id.as_str()), Some("301"));
    assert!(similar.is_empty());
}

#[test]
fn a_full_artist_page_with_similar_artists_stays_inside_the_download_caps() {
    let mut rig = new_rig(&[]).showing();
    {
        let mut a = rig.link.0.lock().unwrap();
        a.artist_songs = numbered("2", 20);
        a.artist_albums = numbered("4", 24);
        a.artist_latest = Some("699".into());
        a.artist_similar = numbered("7", 30);
        a.artist_art = Art::Own;
    }
    rig.send(artist_request(9, "5765"));
    let want = 1 + 1 + 20 + 24 + 10;
    let out = rig.until(|seen| pictures(seen).len() == want);
    assert_eq!(pictures(&out).len(), want);
    assert_eq!(rig.fetcher.count.load(Ordering::SeqCst), want);
    assert!(rig.fetcher.most.load(Ordering::SeqCst) <= MAX_BACKGROUND_ART_DOWNLOADS);
    assert!(rig.worker.art_queue.is_empty());
    let kinds: HashSet<_> = pictures(&out)
        .into_iter()
        .filter(|(_, kind, ..)| *kind == ArtistArtKind::Similar)
        .map(|(_, _, id, _)| id)
        .collect();
    assert_eq!(kinds.len(), 10, "the page keeps ten similar artists");
}

// ---------- the artist page survives a read the helper finds too large ----------

#[test]
fn optional_views_the_helper_finds_too_large_cost_only_themselves() {
    // The four views together passed the helper's cap by about 70 KiB. The optional views are a read of their
    // own now, so their refusal leaves the core page whole.
    let mut rig = new_rig(&[]).showing();
    {
        let mut a = rig.link.0.lock().unwrap();
        a.artist_songs = vec!["201".into(), "202".into()];
        a.artist_albums = vec!["301".into(), "302".into()];
        a.artist_similar = vec!["5801".into()];
        a.artist_too_large = vec!["similar-artists".into()];
        a.artist_art = Art::Own;
    }
    rig.send(artist_request(9, "5765"));
    let first = rig.until(|seen| !events(seen).is_empty());
    let AppleEvent::ArtistPage {
        songs,
        albums,
        latest,
        similar,
        ..
    } = page_event(&first)
    else {
        unreachable!()
    };
    assert_eq!(
        (songs.len(), albums.len()),
        (2, 2),
        "the core page is whole"
    );
    assert!(similar.is_empty(), "nothing made up for the refused view");
    assert_eq!(
        latest.as_ref().map(|a| a.id.as_str()),
        Some("301"),
        "the newest dated album stands in for the latest release"
    );
    assert!(
        !events(&first)
            .iter()
            .any(|e| matches!(e, AppleEvent::ArtistFailed { .. }))
    );
    assert!(
        logs(&first)
            .iter()
            .any(|l| l.contains("extras failed: response too large"))
    );
    assert_eq!(
        rig.link.0.lock().unwrap().artist_views_sent,
        ["top-songs,full-albums", "latest-release,similar-artists"]
    );
    // Pictures still follow for what the page has.
    let out = rig.until(|seen| pictures(seen).len() == 5);
    assert_eq!(pictures(&out).len(), 5);
}

#[test]
fn a_core_read_the_helper_finds_too_large_falls_back_to_the_top_songs() {
    let mut rig = new_rig(&[]);
    {
        let mut a = rig.link.0.lock().unwrap();
        a.artist_songs = vec!["201".into(), "202".into()];
        a.artist_albums = vec!["301".into()];
        a.artist_latest = Some("399".into());
        a.artist_similar = vec!["5801".into()];
        a.artist_too_large = vec!["full-albums".into()];
        a.artist_art = Art::Own;
    }
    rig.send(artist_request(9, "5765"));
    let first = rig.until(|seen| !events(seen).is_empty());
    let AppleEvent::ArtistPage {
        songs,
        albums,
        latest,
        similar,
        ..
    } = page_event(&first)
    else {
        unreachable!()
    };
    assert_eq!(songs.len(), 2, "the top songs are the page");
    assert!(albums.is_empty(), "the albums were too large to read");
    assert_eq!(latest.as_ref().map(|a| a.id.as_str()), Some("399"));
    assert_eq!(similar.len(), 1);
    assert_eq!(
        rig.link.0.lock().unwrap().artist_views_sent,
        [
            "top-songs,full-albums",
            "latest-release,similar-artists",
            "top-songs"
        ]
    );
}

#[test]
fn a_page_the_helper_refuses_even_as_top_songs_is_a_calm_failure() {
    let mut rig = new_rig(&[]);
    {
        let mut a = rig.link.0.lock().unwrap();
        a.artist_songs = vec!["201".into()];
        a.artist_too_large = vec!["top-songs".into()];
    }
    rig.send(artist_request(9, "5765"));
    let out = rig.until(|seen| !events(seen).is_empty());
    assert!(matches!(
        events(&out)[..],
        [AppleEvent::ArtistFailed {
            request: 9,
            failure: AppleArtistFailure::AppleUnavailable
        }]
    ));
    assert_eq!(
        rig.link.0.lock().unwrap().artist_views_sent,
        [
            "top-songs,full-albums",
            "latest-release,similar-artists",
            "top-songs"
        ],
        "one smaller try, never a loop"
    );
}

#[test]
fn the_optional_views_in_flight_at_sign_out_or_a_new_sign_in_are_never_reported() {
    for new_sign_in in [false, true] {
        let mut rig = new_rig(&[]).showing();
        {
            let mut a = rig.link.0.lock().unwrap();
            a.hold_extras = true;
            a.artist_songs = vec!["201".into()];
            a.artist_albums = vec!["301".into()];
            a.artist_similar = vec!["5801".into()];
            a.artist_art = Art::Own;
        }
        rig.send(artist_request(9, "5765"));
        let core_is_in = |rig: &Rig| {
            let waiting = &rig.worker.waiting;
            waiting
                .iter()
                .any(|w| matches!(w, Waiting::ArtistExtras(9, ..)))
        };
        for _ in 0..200 {
            if core_is_in(&rig) {
                break;
            }
            rig.drain(Duration::from_millis(20));
        }
        assert!(
            core_is_in(&rig),
            "the core is in and the extras are waiting"
        );
        if new_sign_in {
            rig.send(auth(AuthState::SignedIn));
            rig.send(auth(AuthState::SignedOut));
            rig.send(auth(AuthState::SignedIn));
        } else {
            rig.send(WorkerMsg::Requests(vec![AppleRequest::SignOut]));
        }
        assert!(
            !rig.worker
                .waiting
                .iter()
                .any(|w| matches!(w, Waiting::ArtistExtras(..) | Waiting::Artist(..))),
            "new_sign_in {new_sign_in}"
        );
        release(&rig);
        let late = rig.drain(Duration::from_millis(300));
        assert_eq!(artist_traffic(&late), 0, "{late:?}");
    }
}

#[test]
fn a_latest_release_with_no_cover_keeps_the_cover_of_the_album_with_the_same_id() {
    let mut rig = new_rig(&[]).showing();
    {
        let mut a = rig.link.0.lock().unwrap();
        a.artist_albums = vec!["301".into()];
        a.artist_latest = Some("301".into());
        a.latest_bare = true;
        a.artist_art = Art::Own;
    }
    rig.send(artist_request(9, "5765"));
    // 1 artist and the one album, which is also the latest release.
    let out = rig.until(|seen| pictures(seen).len() == 2);
    let mut got: Vec<_> = pictures(&out)
        .into_iter()
        .map(|(_, k, id, _)| (format!("{k:?}"), id))
        .collect();
    got.sort();
    assert_eq!(
        got,
        [
            ("Album".to_owned(), "301".to_owned()),
            ("Artist".to_owned(), "5765".to_owned())
        ]
    );
    assert!(
        rig.fetcher
            .urls
            .lock()
            .unwrap()
            .iter()
            .any(|u| u.contains("album-301")),
        "the album's own cover was fetched"
    );
}

// ---------- the optional artist views never cost the core page its time ----------

/// The page waits for both reads, so they are sent together: one round trip instead of two, and still one page.
#[test]
fn both_reads_of_an_artist_page_are_on_their_way_before_either_answers() {
    let mut rig = new_rig(&[]);
    {
        let mut a = rig.link.0.lock().unwrap();
        a.hold_artist = true;
        a.artist_songs = vec!["201".into()];
        a.artist_albums = vec!["301".into()];
        a.artist_latest = Some("399".into());
        a.artist_similar = vec!["5801".into()];
    }
    rig.send(artist_request(9, "5765"));
    wait_for_request(&mut rig, "/artists/");
    assert_eq!(
        rig.link.0.lock().unwrap().artist_views_sent,
        ["top-songs,full-albums", "latest-release,similar-artists"]
    );
    // The optional views may come first.
    rig.link.0.lock().unwrap().held.reverse();
    release(&rig);
    let first = rig.until(|seen| !events(seen).is_empty());
    let AppleEvent::ArtistPage {
        songs,
        latest,
        similar,
        ..
    } = page_event(&first)
    else {
        unreachable!()
    };
    assert_eq!((songs.len(), similar.len()), (1, 1));
    assert_eq!(latest.as_ref().map(|a| a.id.as_str()), Some("399"));
    let late = rig.drain(Duration::from_millis(100));
    assert_eq!(artist_traffic(&late), 0, "one page: {late:?}");
    assert_eq!(rig.link.0.lock().unwrap().artist_views_sent.len(), 2);
}

/// While Banana counts playlists in the background there is nearly always one such read under way.
#[test]
fn both_reads_of_an_artist_page_go_out_next_to_one_background_read() {
    let mut rig = new_rig(&[]);
    quick_browse(&mut rig);
    sign_in_browse(&mut rig);
    rig.hold_browse();
    rig.send(browse_msg(301, req(AppleBrowseView::LibrarySongs)));
    for _ in 0..100 {
        if rig.worker.catalog.in_flight() == 1 && rig.worker.browse_in_flight() == 1 {
            break;
        }
        rig.drain(Duration::from_millis(5));
    }
    assert_eq!(rig.worker.catalog.in_flight(), 1);
    rig.link.0.lock().unwrap().hold_artist = true;
    rig.send(artist_request(9, "5765"));
    wait_for_request(&mut rig, "/artists/");
    assert_eq!(
        rig.link.0.lock().unwrap().artist_views_sent,
        ["top-songs,full-albums", "latest-release,similar-artists"]
    );
    assert_eq!(
        rig.worker.catalog.in_flight(),
        3,
        "one slot stays free for Play"
    );
}

fn quick_policy(rig: &mut Rig, page_budget_ms: u64, extras_wait_ms: u64) {
    rig.worker.artist_policy = ArtistPolicy {
        page_budget: Duration::from_millis(page_budget_ms),
        extras_wait: Duration::from_millis(extras_wait_ms),
    };
}

#[test]
fn a_valid_core_page_goes_out_when_the_optional_read_never_answers_in_time() {
    // The page's own timer ends the request after 15 seconds. A core that arrives with the optional read still waiting is
    // sent at the deadline, not left to be ignored after the page has already shown its timeout.
    let mut rig = new_rig(&[]);
    quick_policy(&mut rig, 5_000, 300);
    {
        let mut a = rig.link.0.lock().unwrap();
        a.hold_extras = true;
        a.artist_songs = vec!["201".into(), "202".into()];
        a.artist_albums = vec!["301".into()];
        a.artist_similar = vec!["5801".into()];
        a.artist_art = Art::Own;
    }
    let started = Instant::now();
    rig.send(artist_request(9, "5765"));
    let first = rig.until(|seen| !events(seen).is_empty());
    assert!(
        started.elapsed() < Duration::from_millis(3_000),
        "the page did not wait for ever"
    );
    let AppleEvent::ArtistPage {
        songs,
        albums,
        similar,
        latest,
        ..
    } = page_event(&first)
    else {
        unreachable!()
    };
    assert_eq!((songs.len(), albums.len()), (2, 1), "the core page, whole");
    assert!(
        similar.is_empty(),
        "the extras never arrived, and none are made up"
    );
    assert_eq!(latest.as_ref().map(|a| a.id.as_str()), Some("301"));
    assert!(
        !events(&first)
            .iter()
            .any(|e| matches!(e, AppleEvent::ArtistFailed { .. }))
    );
    assert!(logs(&first).iter().any(|l| l.contains("extras gave up")));
    // The extras answer later: there is no one waiting for it, so no second page and no change.
    release(&rig);
    let late = rig.drain(Duration::from_millis(400));
    assert!(
        !events(&late).iter().any(|e| matches!(
            e,
            AppleEvent::ArtistPage { .. } | AppleEvent::ArtistFailed { .. }
        )),
        "{late:?}"
    );
    assert!(
        rig.worker
            .waiting
            .iter()
            .all(|w| !matches!(w, Waiting::ArtistExtras(..)))
    );
}

#[test]
fn a_core_that_arrives_out_of_budget_goes_out_alone_and_asks_for_nothing_more() {
    let mut rig = new_rig(&[]);
    quick_policy(&mut rig, 0, 5_000);
    {
        let mut a = rig.link.0.lock().unwrap();
        a.artist_songs = vec!["201".into()];
        a.artist_albums = vec!["301".into()];
        a.artist_similar = vec!["5801".into()];
    }
    rig.send(artist_request(9, "5765"));
    let first = rig.until(|seen| !events(seen).is_empty());
    let AppleEvent::ArtistPage { songs, similar, .. } = page_event(&first) else {
        unreachable!()
    };
    assert_eq!(songs.len(), 1);
    assert!(similar.is_empty());
    assert_eq!(
        rig.link.0.lock().unwrap().artist_views_sent,
        ["top-songs,full-albums"],
        "no read was started that could not finish in time"
    );
}

#[test]
fn the_top_songs_fallback_is_bounded_by_the_same_budget() {
    // In budget: the smaller read still opens the page, and a lost optional read after it costs only itself.
    let mut rig = new_rig(&[]);
    quick_policy(&mut rig, 5_000, 300);
    {
        let mut a = rig.link.0.lock().unwrap();
        a.hold_extras = true;
        a.artist_songs = vec!["201".into()];
        a.artist_albums = vec!["301".into()];
        a.artist_too_large = vec!["full-albums".into()];
    }
    rig.send(artist_request(9, "5765"));
    let first = rig.until(|seen| !events(seen).is_empty());
    let AppleEvent::ArtistPage { songs, albums, .. } = page_event(&first) else {
        unreachable!()
    };
    assert_eq!((songs.len(), albums.len()), (1, 0));
    assert_eq!(
        rig.link.0.lock().unwrap().artist_views_sent,
        [
            "top-songs,full-albums",
            "latest-release,similar-artists",
            "top-songs"
        ]
    );
    // Out of budget: no smaller read is started, the request ends with a failure that names it.
    let mut rig = new_rig(&[]);
    quick_policy(&mut rig, 0, 300);
    {
        let mut a = rig.link.0.lock().unwrap();
        a.artist_songs = vec!["201".into()];
        a.artist_too_large = vec!["full-albums".into()];
    }
    rig.send(artist_request(9, "5765"));
    let out = rig.until(|seen| !events(seen).is_empty());
    assert!(
        matches!(
            events(&out)[..],
            [AppleEvent::ArtistFailed {
                request: 9,
                failure: AppleArtistFailure::AppleUnavailable
            }]
        ),
        "{out:?}"
    );
    assert_eq!(
        rig.link.0.lock().unwrap().artist_views_sent,
        ["top-songs,full-albums"]
    );
}

#[test]
fn the_default_artist_budget_ends_before_the_page_gives_up() {
    let policy = ArtistPolicy::default();
    assert!(policy.page_budget + Duration::from_secs(1) <= Duration::from_secs(15));
    assert!(policy.extras_wait < policy.page_budget);
}

#[test]
fn an_account_change_after_the_deadline_passed_still_reports_nothing_of_the_old_page() {
    for new_sign_in in [false, true] {
        let mut rig = new_rig(&[]);
        quick_policy(&mut rig, 5_000, 200);
        {
            let mut a = rig.link.0.lock().unwrap();
            a.hold_extras = true;
            a.artist_songs = vec!["201".into()];
            a.artist_albums = vec!["301".into()];
        }
        rig.send(artist_request(9, "5765"));
        for _ in 0..200 {
            let waiting = &rig.worker.waiting;
            if waiting
                .iter()
                .any(|w| matches!(w, Waiting::ArtistExtras(9, ..)))
            {
                break;
            }
            rig.drain(Duration::from_millis(10));
        }
        // The deadline passes while the account changes under the waiting page.
        if new_sign_in {
            rig.send(auth(AuthState::SignedIn));
            rig.send(auth(AuthState::SignedOut));
            rig.send(auth(AuthState::SignedIn));
        } else {
            rig.send(WorkerMsg::Requests(vec![AppleRequest::SignOut]));
        }
        std::thread::sleep(Duration::from_millis(300));
        release(&rig);
        let late = rig.drain(Duration::from_millis(500));
        assert_eq!(
            artist_traffic(&late),
            0,
            "new_sign_in {new_sign_in}: {late:?}"
        );
    }
}
