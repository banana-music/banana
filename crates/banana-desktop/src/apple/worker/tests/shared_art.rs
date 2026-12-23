use super::*;

#[test]
fn search_and_browse_covers_share_one_scheduler_in_either_arrival_order() {
    // Search first: its background download of the shared source is joined by the browse cards.
    let mut rig = new_rig(&[]).showing();
    quick_browse(&mut rig);
    sign_in_browse(&mut rig);
    rig.fetcher.delay.store(250, Ordering::SeqCst);
    {
        let mut link = rig.link.0.lock().unwrap();
        link.search_art = Art::Shared;
        link.browse_art = Art::Shared;
    }
    answer_search(&rig, &["101", "102"], Art::Shared);
    rig.send(search(7));
    rig.until(|seen| {
        events(seen)
            .iter()
            .any(|event| matches!(event, AppleEvent::SearchResults { .. }))
    });
    assert_eq!(rig.worker.art_running.len(), 1);
    rig.send(browse_msg(170, req(AppleBrowseView::LibraryAlbums)));
    let out = rig.until(|seen| {
        pages(seen).iter().any(|page| page.0 == 170)
            && covers(seen).len() == 2
            && browse_arts(seen).len() == 2
    });
    assert_eq!(
        out.iter()
            .filter(|out| matches!(out, WorkerOut::Event(AppleEvent::SearchResults { .. })))
            .count(),
        0
    );
    assert_eq!(
        rig.fetcher.count.load(Ordering::SeqCst),
        1,
        "one shared download"
    );
    assert_eq!(
        fetched(&rig),
        [thumb_url("shared", Art::Shared)],
        "the search and both browse cards share one source URL"
    );

    // Browse first: search joins the running background cover for the same source.
    let mut rig = new_rig(&[]).showing();
    quick_browse(&mut rig);
    sign_in_browse(&mut rig);
    rig.fetcher.delay.store(250, Ordering::SeqCst);
    {
        let mut link = rig.link.0.lock().unwrap();
        link.search_art = Art::Shared;
        link.browse_art = Art::Shared;
    }
    rig.send(browse_msg(171, req(AppleBrowseView::LibraryAlbums)));
    let out = rig.until(|seen| pages(seen).iter().any(|page| page.0 == 171));
    assert!(browse_arts(&out).is_empty());
    assert_eq!(rig.worker.art_running.len(), 1);
    rig.send(search(8));
    let out = rig.until(|seen| covers(seen).len() == 2 && browse_arts(seen).len() == 2);
    assert_eq!(covers(&out).len(), 2);
    assert_eq!(browse_arts(&out).len(), 2);
    assert_eq!(rig.fetcher.count.load(Ordering::SeqCst), 1);
    assert_eq!(fetched(&rig), [thumb_url("shared", Art::Shared)]);
}

#[test]
fn crop_and_size_differences_dedupe_by_canonical_source() {
    let bb = "https://is1-ssl.mzstatic.com/image/thumb/101/300x300bb.jpg";
    let crop = "https://is1-ssl.mzstatic.com/image/thumb/101/300x300{c}.jpg";
    let bigger = "https://is1-ssl.mzstatic.com/image/thumb/101/600x600{c}.jpg";
    assert_eq!(source_key(crop), source_key(bb));
    assert_eq!(source_key(bigger), source_key(bb));
    assert_ne!(
        source_key(bb),
        source_key("https://is1-ssl.mzstatic.com/image/thumb/102/300x300bb.jpg")
    );
    assert_ne!(
        source_key(bb),
        source_key("https://is2-ssl.mzstatic.com/image/thumb/101/300x300bb.jpg")
    );
    // Only the recognised Apple rendition filename with its size/crop/extension is aliased. Dimension-like directory
    // text, standalone size-prefixed names and different crops or extensions stay distinct.
    assert_eq!(
        source_key("https://is1-ssl.mzstatic.com/image/thumb/101/300x300bb.jpg"),
        source_key("https://is1-ssl.mzstatic.com/image/thumb/101/600x600{c}.jpg")
    );
    assert_ne!(
        source_key("https://is1-ssl.mzstatic.com/image/thumb/300x300/asset/300x300bb.jpg"),
        source_key("https://is1-ssl.mzstatic.com/image/thumb/600x600/asset/300x300bb.jpg")
    );
    assert_ne!(
        source_key("https://is1-ssl.mzstatic.com/assets/300x300-original.jpg"),
        source_key("https://is1-ssl.mzstatic.com/assets/600x600-original.jpg")
    );
    assert_ne!(
        source_key("https://is1-ssl.mzstatic.com/assets/300x300-custom.jpg"),
        source_key("https://is1-ssl.mzstatic.com/assets/600x600-custom.jpg")
    );
    assert_ne!(
        source_key("https://is1-ssl.mzstatic.com/assets/300x300.jpg"),
        source_key("https://is1-ssl.mzstatic.com/assets/600x600.jpg")
    );
    assert_ne!(
        source_key("https://is1-ssl.mzstatic.com/assets/300x300bb.jpg"),
        source_key("https://is1-ssl.mzstatic.com/assets/600x600bb.jpg")
    );
    assert_ne!(
        source_key("https://is1-ssl.mzstatic.com/assets/300x300bb-edit.jpg"),
        source_key("https://is1-ssl.mzstatic.com/assets/600x600bb-edit.jpg")
    );
    assert_ne!(
        source_key("https://is1-ssl.mzstatic.com/assets/300x300bb.webp"),
        source_key("https://is1-ssl.mzstatic.com/assets/600x600bb.webp")
    );
    assert_ne!(
        source_key("https://is1-ssl.mzstatic.com/assets/300x300bb.png"),
        source_key("https://is1-ssl.mzstatic.com/assets/300x300bb.jpg")
    );
    assert_ne!(
        source_key("https://is1-ssl.mzstatic.com/image/thumb/101/300x300bb.jpg"),
        source_key("https://is1-ssl.mzstatic.com/image/thumb/101/300x300cc.jpg")
    );
    // Query and fragment variants are preserved verbatim, so different query parameters never collide.
    let query_a = "https://is1-ssl.mzstatic.com/image/thumb/101/300x300bb.jpg?x=1";
    let query_b = "https://is1-ssl.mzstatic.com/image/thumb/101/300x300bb.jpg?x=2";
    let sized_a = "https://is1-ssl.mzstatic.com/image/thumb/101/300x300bb.jpg?w=300";
    let sized_b = "https://is1-ssl.mzstatic.com/image/thumb/101/300x300bb.jpg?w=600";
    assert_ne!(source_key(query_a), source_key(bb));
    assert_ne!(source_key(query_a), source_key(query_b));
    assert_ne!(source_key(sized_a), source_key(sized_b));
    assert_eq!(
        source_key("https://is1-ssl.mzstatic.com/image/thumb/101/300x300{c}.jpg?x=1"),
        source_key(query_a)
    );

    // Playback first with the helper's unresolved {c} URL; the search template resolves to bb and joins the same fetch.
    let mut rig = new_rig(&[]).showing();
    rig.fetcher.delay.store(250, Ordering::SeqCst);
    answer_search(&rig, &["101"], Art::Crop);
    let play = helper_playback_url("101", 600);
    rig.send(load(Some(slot(1, "101")), [None, None]));
    rig.send(now_playing("101", Some(&play)));
    assert_eq!(rig.worker.art_in_flight.len(), 1);
    rig.send(search(7));
    let out = rig.until(|seen| covers(seen).len() == 1 && arts(seen).len() == 1);
    assert_eq!(covers(&out)[0].1, "101");
    assert_eq!(arts(&out)[0].0, EntryId::from_raw(1));
    assert_eq!(
        rig.fetcher.count.load(Ordering::SeqCst),
        1,
        "one download for both views"
    );
    assert_eq!(fetched(&rig), [play]);

    // Search first with Rust's 300x300bb URL; playback with the helper's 600x600{c} URL joins the running cover.
    let mut rig = new_rig(&[]).showing();
    rig.fetcher.delay.store(250, Ordering::SeqCst);
    answer_search(&rig, &["101"], Art::Crop);
    rig.send(search(7));
    rig.until(|seen| {
        events(seen)
            .iter()
            .any(|event| matches!(event, AppleEvent::SearchResults { .. }))
    });
    assert_eq!(rig.worker.art_running.len(), 1);
    let play = helper_playback_url("101", 600);
    rig.send(load(Some(slot(1, "101")), [None, None]));
    rig.send(now_playing("101", Some(&play)));
    let out = rig.until(|seen| covers(seen).len() == 1 && arts(seen).len() == 1);
    assert_eq!(covers(&out)[0].1, "101");
    assert_eq!(arts(&out)[0].0, EntryId::from_raw(1));
    assert_eq!(
        rig.fetcher.count.load(Ordering::SeqCst),
        1,
        "one download for both views"
    );
    assert_eq!(
        fetched(&rig),
        [thumb_url("101", Art::Crop)],
        "the running search cover was not fetched again"
    );
    assert!(rig.worker.art_running.is_empty());
    assert!(rig.worker.play_after_thumb.is_empty());
}

#[test]
fn playback_first_oversized_or_small_cover_serves_browse_and_search_under_one_byte_rule() {
    for (size, want_cover) in [(COVER_MAX_BYTES as usize + 1, false), (0, true)] {
        let mut rig = new_rig(&[]).showing();
        quick_browse(&mut rig);
        sign_in_browse(&mut rig);
        rig.fetcher.delay.store(200, Ordering::SeqCst);
        rig.fetcher.size.store(size, Ordering::SeqCst);
        rig.link.0.lock().unwrap().browse_art = Art::Shared;
        answer_search(&rig, &["101"], Art::Shared);
        let source = thumb_url("shared", Art::Shared);
        rig.send(load(Some(slot(1, "101")), [None, None]));
        rig.send(now_playing("101", Some(&source)));
        assert_eq!(rig.worker.art_in_flight.len(), 1);
        rig.send(browse_msg(180, req(AppleBrowseView::LibraryAlbums)));
        let out = rig.until(|seen| {
            !arts(seen).is_empty()
                && pages(seen).iter().any(|page| page.0 == 180)
                && (!want_cover || browse_arts(seen).len() == 2)
        });
        assert_eq!(arts(&out).len(), 1);
        if want_cover {
            // The browse cards get the shared image from the same foreground fetch.
            assert_eq!(browse_arts(&out).len(), 2);
        } else {
            let late = art_idle(&mut rig);
            assert!(browse_arts(&late).is_empty(), "{late:?}");
        }
        let usual = fetched(&rig).into_iter().filter(|url| *url == source);
        assert_eq!(usual.count(), 1, "no second download of the same side");
    }
}

#[test]
fn search_and_browse_first_keep_working_when_playback_takes_over_or_joins() {
    // Browse cover downloading first: playback joins through play_after_thumb and adopts the cover copy.
    let mut rig = new_rig(&[]).showing();
    quick_browse(&mut rig);
    sign_in_browse(&mut rig);
    rig.fetcher.delay.store(200, Ordering::SeqCst);
    rig.link.0.lock().unwrap().browse_art = Art::Own;
    rig.send(browse_msg(190, req(AppleBrowseView::LibraryAlbums)));
    let out = rig.until(|seen| pages(seen).iter().any(|page| page.0 == 190));
    assert!(browse_arts(&out).is_empty());
    assert_eq!(
        rig.worker.art_running.len(),
        2,
        "both album covers are downloading"
    );
    let play_url = thumb_url("browse-l.one", Art::Own);
    rig.send(load(Some(slot(1, "l.one")), [None, None]));
    rig.send(now_playing("l.one", Some(&play_url)));
    let out = rig.until(|seen| !arts(seen).is_empty() && browse_arts(seen).len() == 2);
    assert_eq!(arts(&out).len(), 1);
    assert_eq!(browse_arts(&out).len(), 2);
    assert_eq!(
        fetched(&rig).iter().filter(|url| *url == &play_url).count(),
        1,
        "one download for the shared source"
    );
    assert!(rig.worker.play_after_thumb.is_empty());

    // Browse covers queued first: playback takes over a queued source and the browse card still gets it.
    let mut rig = new_rig(&[]).showing();
    quick_browse(&mut rig);
    sign_in_browse(&mut rig);
    rig.fetcher.delay.store(200, Ordering::SeqCst);
    rig.link.0.lock().unwrap().browse_art = Art::Own;
    rig.link.0.lock().unwrap().browse_shelves = 3;
    rig.send(browse_msg(191, req(AppleBrowseView::Recommendations)));
    rig.until(|seen| pages(seen).iter().any(|page| page.0 == 191));
    let queued_url = thumb_url("browse-pl.2.5", Art::Own);
    assert!(
        rig.worker
            .art_queue
            .iter()
            .any(|url| url.as_str() == queued_url),
        "a card of the third shelf waits in the shared queue"
    );
    let visible = 3 * MAX_APPLE_SHELF_ITEMS;
    rig.send(load(Some(slot(1, "pl.2.5")), [None, None]));
    rig.send(now_playing("pl.2.5", Some(&queued_url)));
    assert_eq!(rig.worker.art_in_flight.len(), 1);
    assert!(
        !rig.worker
            .art_queue
            .iter()
            .any(|url| url.as_str() == queued_url),
        "playback took the queued source over"
    );
    let out = rig.until(|seen| !arts(seen).is_empty() && browse_arts(seen).len() == visible);
    assert_eq!(arts(&out).len(), 1);
    assert!(
        browse_arts(&out).iter().any(|(_, _, _, key, _, _)| key
            .as_str()
            .ends_with(&format!("-{}", 2 * MAX_APPLE_SHELF_ITEMS + 5))),
        "the taken-over cover still reaches its browse card"
    );
}
