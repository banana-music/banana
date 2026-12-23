use super::*;

#[test]
fn a_search_reads_the_storefront_once_then_returns_catalog_tracks() {
    let mut rig = new_rig(&[]);
    rig.send(search(7));
    let out = rig.until(|seen| !events(seen).is_empty());
    let [AppleEvent::SearchResults { query_id, tracks }] = events(&out)[..] else {
        panic!("{out:?}");
    };
    assert_eq!(*query_id, 7);
    let ids: Vec<_> = tracks
        .iter()
        .map(|t| match &t.identity {
            TrackIdentity::Catalog(id) => id.as_str().to_owned(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(ids, ["101", "102"]);
    rig.until(|seen| !pairs(seen).is_empty());
    rig.send(search(8));
    // The same results again: their artists are known, so they go out with the results and no lookup is sent.
    let again = rig.until(|seen| !events(seen).is_empty());
    assert!(!pairs(&again).is_empty(), "{again:?}");
    rig.drain(Duration::from_millis(100));
    // One storefront read, two searches, and one lookup for the artists of the first results.
    assert_eq!(
        rig.sent(),
        [
            "/v1/me/storefront",
            "/v1/catalog/us/search",
            "/v1/catalog/us/songs",
            "/v1/catalog/us/search",
        ]
    );
}

#[test]
fn a_failed_search_is_a_calm_failure_that_says_whether_to_ask_again() {
    for (status, busy) in [(429, true), (500, false)] {
        let mut rig = new_rig(&[]);
        rig.link.0.lock().unwrap().search_status = Some(status);
        rig.send(search(3));
        let out = rig.until(|seen| !events(seen).is_empty());
        assert_eq!(
            events(&out),
            [&AppleEvent::SearchFailed { query_id: 3, busy }],
            "{status}"
        );
    }
    let mut rig = new_rig(&[]);
    rig.link.0.lock().unwrap().storefront_status = Some(500);
    rig.send(search(4));
    let out = rig.until(|seen| !events(seen).is_empty());
    assert_eq!(
        events(&out),
        [&AppleEvent::SearchFailed {
            query_id: 4,
            busy: false
        }]
    );
}

#[test]
fn upcoming_items_are_confirmed_or_rejected_by_a_catalog_lookup() {
    let mut rig = new_rig(&["a2"]);
    rig.link.0.lock().unwrap().elsewhere = vec!["a3"];
    rig.send(load(
        Some(slot(1, "a1")),
        [Some(slot(2, "a2")), Some(slot(3, "a3"))],
    ));
    let out = rig.until(|seen| {
        events(seen)
            .iter()
            .filter(|e| matches!(e, AppleEvent::Report(_)))
            .count()
            == 2
    });
    let events = events(&out);
    assert!(
        matches!(events[0], AppleEvent::Tracks(tracks) if tracks.len() == 1),
        "the playable one fills the allowlist first: {events:?}"
    );
    let reports: Vec<_> = (events.into_iter())
        .filter(|event| matches!(event, AppleEvent::Report(_)))
        .collect();
    assert_eq!(
        reports,
        [
            &AppleEvent::Report(PlayerReport::Accepted {
                rev: WindowRev(1),
                entry: EntryId::from_raw(2)
            }),
            &AppleEvent::Report(PlayerReport::Rejected {
                rev: WindowRev(1),
                entry: EntryId::from_raw(3),
                reason: UnavailableReason::NotInStorefront
            }),
        ]
    );
    assert_eq!(rig.port.take(), ["setQueue", "play"]);
}

/// "Not in your region" is said only when Apple has the song in another storefront.
#[test]
fn a_lookup_answer_that_is_not_about_the_region_does_not_say_so() {
    let item = |id: &str, plays: &str| {
        json!({"id": id, "type": "songs", "attributes": {
            "name": "Song", "artistName": "Artist", "playParams": {"id": plays, "kind": "song"}}})
    };
    let mut listed = item("a3", "a3");
    listed["attributes"]["playParams"] = Value::Null;
    for (extra, reason) in [
        (listed, Some(UnavailableReason::Unknown)),
        // Playback under another id, and another song than Banana asked for.
        (item("a3", "a9"), None),
        (item("a9", "a9"), None),
    ] {
        let mut rig = new_rig(&["a2"]);
        rig.link.0.lock().unwrap().lookup_extra = vec![extra.clone()];
        rig.send(load(
            Some(slot(1, "a1")),
            [Some(slot(3, "a3")), Some(slot(2, "a2"))],
        ));
        let out = rig.until(|seen| {
            logs(seen).iter().any(|line| {
                line.ends_with("listed without playback") || line.contains("no clear answer")
            })
        });
        let said: Vec<_> = events(&out)
            .into_iter()
            .filter_map(|e| match e {
                AppleEvent::Report(PlayerReport::Rejected { entry, reason, .. }) => {
                    Some((*entry, *reason))
                }
                _ => None,
            })
            .collect();
        let expected: Vec<_> = reason
            .map(|reason| (EntryId::from_raw(3), reason))
            .into_iter()
            .collect();
        assert_eq!(said, expected, "{extra}");
    }
}

#[test]
fn only_the_current_item_gets_art_and_each_image_is_fetched_once_at_a_time() {
    const ART: &str = "https://is1-ssl.mzstatic.com/image/thumb/a.jpg";
    let mut rig = new_rig(&[]);
    // No current item yet: nothing is fetched.
    rig.send(now_playing("a1", Some(ART)));
    rig.send(load(Some(slot(1, "a1")), [None, None]));
    // Another id, or no artwork: nothing is fetched.
    rig.send(now_playing("zz", Some(ART)));
    rig.send(now_playing("a1", None));
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(rig.fetcher.count.load(Ordering::SeqCst), 0);
    rig.send(now_playing("a1", Some(ART)));
    rig.send(now_playing("a1", Some(ART)));
    let out = rig.until(|seen| {
        events(seen)
            .iter()
            .any(|e| matches!(e, AppleEvent::Art { .. }))
    });
    assert_eq!(
        rig.fetcher.count.load(Ordering::SeqCst),
        1,
        "one fetch in flight"
    );
    let art: Vec<_> = events(&out)
        .into_iter()
        .filter_map(|e| match e {
            AppleEvent::Art { entry, path } => Some((*entry, path.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(art.len(), 1);
    assert_eq!(art[0].0, EntryId::from_raw(1));
    assert!(art[0].1.starts_with("/art/") && art[0].1.ends_with(".png"));
    // Art that arrives after the item changed is dropped.
    rig.send(now_playing("a1", Some(ART)));
    rig.send(load(Some(slot(2, "a2")), [None, None]));
    let late = rig.drain(Duration::from_millis(400));
    assert!(
        !events(&late)
            .iter()
            .any(|e| matches!(e, AppleEvent::Art { .. })),
        "{late:?}"
    );
}

/// The player names a song it ran into by itself while the queue still has the one before it.
#[test]
fn a_song_the_player_ran_into_gets_its_cover_and_artists_once_it_is_current() {
    let art = |song: &str| format!("https://is1-ssl.mzstatic.com/image/thumb/{song}/300x300bb.jpg");
    let mut rig = new_rig(&[]);
    rig.fetcher.delay.store(1, Ordering::SeqCst);
    rig.send(load(Some(slot(1, "a1")), [Some(slot(2, "a2")), None]));
    rig.send(now_playing("a1", Some(&art("a1"))));
    rig.until(|seen| !arts(seen).is_empty());
    let next = CatalogId::new("a2").unwrap();
    rig.send(WorkerMsg::Requests(vec![AppleRequest::PrepareNext(Some(
        (EntryId::from_raw(2), next.clone()),
    ))]));
    let mut out = rig.send(now_playing("a2", Some(&art("a2"))));
    assert!(
        events(&out).contains(&&AppleEvent::Report(PlayerReport::Ended {
            entry: EntryId::from_raw(1)
        }))
    );
    assert!(arts(&out).is_empty(), "the queue still has the first song");
    out.extend(rig.send(load(Some(slot(2, "a2")), [None, None])));
    assert_eq!(rig.worker.playing_artists, Some(next));
    out.extend(rig.drain(Duration::from_millis(200)));
    let arts = arts(&out);
    assert_eq!(arts.len(), 1, "{out:?}");
    assert_eq!(arts[0].0, EntryId::from_raw(2));
    assert_eq!(rig.worker.art.store.address_of(&arts[0].1), Some(art("a2")));
    assert_eq!(fetched(&rig), [art("a1"), art("a2")]);
}

/// Several versions of a song often share the cover of their single.
#[test]
fn a_cover_still_downloading_for_the_song_before_goes_to_the_one_that_plays_now() {
    const ART: &str = "https://is1-ssl.mzstatic.com/image/thumb/single/300x300bb.jpg";
    let mut rig = new_rig(&[]);
    rig.send(load(Some(slot(1, "a1")), [None, None]));
    rig.send(now_playing("a1", Some(ART)));
    rig.send(load(Some(slot(2, "a2")), [None, None]));
    rig.send(now_playing("a2", Some(ART)));
    let out = rig.drain(Duration::from_millis(400));
    let entries: Vec<_> = arts(&out).into_iter().map(|(entry, _)| entry).collect();
    assert_eq!(entries, [EntryId::from_raw(2)]);
    assert_eq!(rig.fetcher.count.load(Ordering::SeqCst), 1);
}

/// A rate-limited storefront read does not orphan an upcoming item; the retry confirms it.
#[test]
fn an_upcoming_item_is_confirmed_after_a_rate_limited_storefront_read() {
    let mut rig = new_rig(&["a2"]);
    rig.link.0.lock().unwrap().storefront_limited = 1;
    rig.send(load(Some(slot(1, "a1")), [Some(slot(2, "a2")), None]));
    let out = rig.until(|seen| {
        events(seen)
            .iter()
            .any(|e| matches!(e, AppleEvent::Report(PlayerReport::Accepted { .. })))
    });
    assert!(
        events(&out).contains(&&AppleEvent::Report(PlayerReport::Accepted {
            rev: WindowRev(1),
            entry: EntryId::from_raw(2)
        })),
        "{out:?}"
    );
    // The confirmation lookup, then the lookup of the confirmed song's artist, so the queued song links to it.
    assert_eq!(
        rig.sent(),
        [
            "/v1/me/storefront",
            "/v1/me/storefront",
            "/v1/catalog/us/songs",
            "/v1/catalog/us/songs"
        ]
    );
}

#[test]
fn a_playback_lookup_waits_for_a_catalog_slot_instead_of_being_dropped() {
    let mut rig = new_rig(&["901"]);
    quick_browse(&mut rig);
    sign_in_browse(&mut rig);
    rig.hold_browse();
    rig.link.0.lock().unwrap().hold_lookup = true;
    rig.send(browse_msg(210, req(AppleBrowseView::Recent)));
    rig.send(browse_msg(211, req(AppleBrowseView::LibrarySongs)));
    rig.drain(Duration::from_millis(30));
    assert_eq!(rig.worker.catalog.in_flight(), 2);
    let storefront = StorefrontId::new(FAKE_STOREFRONT).unwrap();
    let ids = vec![CatalogId::new("880").unwrap()];
    let _held_one = rig.worker.catalog.songs(&storefront, &ids).expect("first");
    let _held_two = rig.worker.catalog.songs(&storefront, &ids).expect("second");
    assert_eq!(rig.worker.catalog.in_flight(), 4);
    let out = rig.send(load(None, [Some(slot(1, "901")), None]));
    assert!(
        logs(&out).is_empty(),
        "no dropped lookup log while a slot is busy: {out:?}"
    );
    assert_eq!(
        rig.worker.deferred_lookups.len(),
        1,
        "the lookup waits instead of failing"
    );
    rig.link.0.lock().unwrap().hold_lookup = false;
    release(&rig);
    let out = rig.until(|seen| {
        events(seen).iter().any(|event| match event {
            AppleEvent::Tracks(tracks) => tracks
                .iter()
                .any(|track| matches!(&track.identity, TrackIdentity::Catalog(id) if id.as_str() == "901")),
            _ => false,
        })
    });
    assert!(rig.worker.deferred_lookups.is_empty());
    assert!(
        events(&out)
            .iter()
            .any(|event| matches!(event, AppleEvent::Tracks(_))),
        "the deferred lookup completes once a slot frees"
    );
}

#[test]
fn deferred_lookups_do_not_spin_when_the_catalog_slot_limit_is_tighter_than_four() {
    let mut rig = new_rig_with_config(&[], 1, Duration::from_secs(1));
    quick_browse(&mut rig);
    rig.link.0.lock().unwrap().hold_lookup = true;
    rig.worker.storefront = Some(StorefrontId::new(FAKE_STOREFRONT).unwrap());
    for n in 1..=3u64 {
        rig.worker.deferred_lookups.push_back((
            rig.worker.account_gen,
            WindowRev(n),
            vec![(EntryId::from_raw(n), "901".into())],
        ));
    }
    let mut out = Vec::new();
    rig.worker.drive_deferred_lookups(&mut out);
    assert_eq!(
        rig.worker.catalog.in_flight(),
        1,
        "the catalog's configured maximum is one request"
    );
    assert_eq!(
        rig.worker.deferred_lookups.len(),
        2,
        "one lookup starts and the rest stay queued"
    );
    assert!(
        logs(&out).is_empty(),
        "no lookup is failed or logged while the slot is full: {out:?}"
    );
    let sent_after_one = rig.sent().len();
    rig.worker.drive_deferred_lookups(&mut out);
    assert_eq!(
        rig.worker.deferred_lookups.len(),
        2,
        "a later poll leaves the queued lookups untouched while the slot is full"
    );
    assert_eq!(rig.sent().len(), sent_after_one);
}

#[test]
fn the_song_now_playing_gets_its_artist_links_even_when_no_page_listed_it() {
    let mut rig = new_rig(&["101"]);
    quick_browse(&mut rig);
    sign_in_browse(&mut rig);
    // A song that came from a restored queue or a saved playlist: nothing listed it, so no artist is known yet.
    rig.send(load(Some(slot(1, "101")), [None, None]));
    rig.send(now_playing("101", None));
    let out = rig.until(|seen| !pairs(seen).is_empty());
    assert_eq!(pairs(&out), [("101".to_string(), "a101".to_string())]);
    // The same song reported again names its artist from memory, with no second lookup.
    let lookups = |rig: &Rig| {
        rig.sent()
            .iter()
            .filter(|path| path.as_str() == "/v1/catalog/us/songs")
            .count()
    };
    let before = lookups(&rig);
    let out = rig.send(now_playing("101", None));
    assert_eq!(pairs(&out), [("101".to_string(), "a101".to_string())]);
    rig.drain(Duration::from_millis(50));
    assert_eq!(lookups(&rig), before);
}

#[test]
fn songs_confirmed_for_the_queue_are_asked_for_their_artists() {
    let mut rig = new_rig(&["101", "102"]);
    quick_browse(&mut rig);
    sign_in_browse(&mut rig);
    // The next slots are looked up to confirm they can play; their artists follow, so a queued song links to its artist.
    rig.send(load(Some(slot(1, "101")), [Some(slot(2, "102")), None]));
    let out = rig.until(|seen| !pairs(seen).is_empty());
    assert!(
        pairs(&out).iter().any(|(song, _)| song == "102"),
        "{:?}",
        pairs(&out)
    );
}
