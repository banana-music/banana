use super::*;

#[test]
fn library_playlist_missing_counts_are_read_completely_and_reported_once() {
    let mut rig = new_rig(&[]);
    quick_browse(&mut rig);
    let generation = sign_in_browse(&mut rig);
    rig.send(browse_msg(201, req(AppleBrowseView::LibraryPlaylists)));
    let out = rig.until(|seen| {
        events(seen)
            .iter()
            .any(|event| matches!(event, AppleEvent::BrowseMeta { .. }))
    });
    let page = page_for(&out, 201).expect("library playlists page");
    let (card, meta) = page
        .4
        .iter()
        .find_map(|item| match item {
            AppleBrowseItem::Card(card) if card.title == "Road trip" => Some(card),
            _ => None,
        })
        .and_then(|card| {
            let meta = events(&out).into_iter().find_map(|event| match event {
                AppleEvent::BrowseMeta {
                    generation: g,
                    collection,
                    resource_id,
                    track_count,
                    ..
                } if *g == generation && *resource_id == card.reference.id => {
                    Some((collection.clone(), resource_id.clone(), *track_count))
                }
                _ => None,
            })?;
            Some((card, meta))
        })
        .expect("Road trip metadata");
    assert_eq!(meta.0.provider, ResourceProvider::AppleMusic);
    assert_eq!(
        meta.2, 3,
        "three tracks were counted across the complete read"
    );
    assert_eq!(meta.1, card.reference.id);
    assert_eq!(
        events(&out)
            .iter()
            .filter(|event| matches!(event, AppleEvent::BrowseMeta { .. }))
            .count(),
        1,
        "Focus already had Apple's count and needs no lookup"
    );
    assert_eq!(
        rig.browse_sent()
            .iter()
            .filter(|(kind, limit, offset)| kind == "libraryPlaylistTracks"
                && *limit == 100
                && *offset == 0)
            .count(),
        1
    );
    let cached = rig
        .worker
        .browse
        .collections
        .values()
        .flat_map(|collection| &collection.pages)
        .flat_map(|page| &page.items)
        .find_map(|item| match item {
            AppleBrowseItem::Card(card) if card.title == "Road trip" => Some(card),
            _ => None,
        })
        .and_then(|card| card.track_count);
    assert_eq!(
        cached,
        Some(3),
        "the cached page carries the real count for revisits"
    );
}

fn counted_metas(out: &[WorkerOut]) -> usize {
    events(out)
        .iter()
        .filter(|event| matches!(event, AppleEvent::BrowseMeta { .. }))
        .count()
}

#[test]
fn count_refusals_clear_or_pause_the_whole_queue() {
    for status in [401u16, 403] {
        let mut rig = new_rig(&[]);
        quick_browse(&mut rig);
        let generation = sign_in_browse(&mut rig);
        rig.send(browse_msg(201, req(AppleBrowseView::LibraryPlaylists)));
        let out = rig.until(|seen| pages(seen).iter().any(|page| page.0 == 201));
        let scope = page_for(&out, 201).expect("page").2;
        rig.drain(Duration::from_millis(30));
        rig.worker.browse.counts.clear();
        rig.worker.browse.count_seen.clear();
        rig.worker.browse.count_values.clear();
        rig.script_browse((0..120).map(|_| BrowseReply::Status(status)));
        let before = count_reads(&rig);
        for n in 0..100 {
            rig.worker
                .browse
                .counts
                .push(live_count_job(generation, scope, n));
        }
        let out = rig.drain(Duration::from_millis(300));
        assert_eq!(
            count_reads(&rig) - before,
            1,
            "{status}: one refusal clears the queue"
        );
        assert!(
            rig.worker.browse.counts.is_empty(),
            "{status}: no queued job stays"
        );
        assert_eq!(counted_metas(&out), 0, "{status}: no count is invented");
    }
    for status in [429u16, 500] {
        let mut rig = new_rig(&[]);
        quick_browse(&mut rig);
        let generation = sign_in_browse(&mut rig);
        rig.send(browse_msg(201, req(AppleBrowseView::LibraryPlaylists)));
        let out = rig.until(|seen| pages(seen).iter().any(|page| page.0 == 201));
        let scope = page_for(&out, 201).expect("page").2;
        rig.drain(Duration::from_millis(30));
        rig.worker.browse.counts.clear();
        rig.worker.browse.count_seen.clear();
        rig.worker.browse.count_values.clear();
        rig.script_browse((0..300).map(|_| BrowseReply::Status(status)));
        let before = count_reads(&rig);
        for n in 0..100 {
            rig.worker
                .browse
                .counts
                .push(live_count_job(generation, scope, n));
        }
        let out = rig.drain(Duration::from_millis(1_200));
        let reads = count_reads(&rig) - before;
        assert!(
            (1..20).contains(&reads),
            "{status}: a paused queue sends a handful of reads, not 100 (sent {reads})"
        );
        assert!(
            rig.worker.browse.counts.len() >= 90,
            "{status}: most jobs wait for the backoff, {} left",
            rig.worker.browse.counts.len()
        );
        assert_eq!(counted_metas(&out), 0, "{status}: no count is invented");
    }
}

#[test]
fn count_jobs_for_a_page_that_is_not_live_are_dropped_before_any_read() {
    let mut rig = new_rig(&[]);
    quick_browse(&mut rig);
    let generation = sign_in_browse(&mut rig);
    for n in 0..20 {
        rig.worker
            .browse
            .counts
            .push(live_count_job(generation, 999_999, n));
    }
    let out = rig.drain(Duration::from_millis(300));
    assert_eq!(
        count_reads(&rig),
        0,
        "a retired or replaced page never reads a count"
    );
    assert!(rig.worker.browse.counts.is_empty());
    assert_eq!(counted_metas(&out), 0);
}

#[test]
fn a_refreshed_library_playlist_page_reuses_its_known_count_without_another_read() {
    let mut rig = new_rig(&[]);
    quick_browse(&mut rig);
    sign_in_browse(&mut rig);
    rig.send(browse_msg(201, req(AppleBrowseView::LibraryPlaylists)));
    rig.until(|seen| {
        pages(seen).iter().any(|page| page.0 == 201)
            && events(seen)
                .iter()
                .any(|event| matches!(event, AppleEvent::BrowseMeta { .. }))
    });
    assert_eq!(count_reads(&rig), 1);
    for round in 0..4u32 {
        let id = 210 + round;
        let mut request = req(AppleBrowseView::LibraryPlaylists);
        request.refresh = true;
        rig.send(browse_msg(id, request));
        let out = rig.until(|seen| pages(seen).iter().any(|page| page.0 == id));
        let page = page_for(&out, id).expect("refreshed page");
        let road_trip = page
            .4
            .iter()
            .find_map(|item| match item {
                AppleBrowseItem::Card(card) if card.title == "Road trip" => Some(card),
                _ => None,
            })
            .expect("Road trip card");
        assert_eq!(
            road_trip.track_count,
            Some(3),
            "round {round}: the refreshed handle carries the real count already learned"
        );
    }
    rig.drain(Duration::from_millis(100));
    assert_eq!(
        count_reads(&rig),
        1,
        "the same library playlist is read once per generation"
    );
    assert!(rig.worker.browse.counts.is_empty());
}

#[test]
fn a_playlist_count_with_music_videos_stays_neutral_instead_of_undercounting_songs() {
    let mut rig = new_rig(&[]);
    quick_browse(&mut rig);
    sign_in_browse(&mut rig);
    rig.link.0.lock().unwrap().browse_playlist_videos = true;
    rig.send(browse_msg(201, req(AppleBrowseView::LibraryPlaylists)));
    let out = rig.until(|seen| pages(seen).iter().any(|page| page.0 == 201));
    let out2 = rig.drain(Duration::from_millis(250));
    assert_eq!(count_reads(&rig), 1, "the missing count was read once");
    assert_eq!(
        counted_metas(&out) + counted_metas(&out2),
        0,
        "3 songs + 2 videos is not reported as 3 songs"
    );
    let cached = rig
        .worker
        .browse
        .collections
        .values()
        .flat_map(|collection| &collection.pages)
        .flat_map(|page| &page.items)
        .find_map(|item| match item {
            AppleBrowseItem::Card(card) if card.title == "Road trip" => Some(card.track_count),
            _ => None,
        })
        .flatten();
    assert_eq!(cached, None, "the card keeps a neutral unknown count");
    assert!(rig.worker.browse.counts.is_empty());
}

#[test]
fn a_playlist_with_more_songs_than_are_counted_is_read_once_when_apple_says_how_many() {
    // Without a total the reading goes on to its limit, and ends without a number as well.
    for (total, songs, reads, told) in [
        (None, 1_500, 10, 0),
        (Some(1_500), 1_500, 1, 0),
        (Some(1_000), 1_000, 10, 1),
        (Some(250), 250, 3, 1),
    ] {
        let mut rig = new_rig(&[]);
        quick_browse(&mut rig);
        let generation = sign_in_browse(&mut rig);
        rig.send(browse_msg(201, req(AppleBrowseView::LibraryPlaylists)));
        let out = rig.until(|seen| pages(seen).iter().any(|page| page.0 == 201));
        let scope = page_for(&out, 201).expect("page").2;
        rig.drain(Duration::from_millis(50));
        {
            let mut a = rig.link.0.lock().unwrap();
            a.mine = numbered("9", songs);
            a.browse_total = total;
        }
        let before = count_reads(&rig);
        rig.worker.browse.counts.push(PlaylistCountJob {
            playlist_id: LibraryId::new("p.mine").expect("id"),
            ..live_count_job(generation, scope, 0)
        });
        let mut out = Vec::new();
        while !rig.worker.browse.counts.is_empty() {
            out.extend(rig.drain(Duration::from_millis(10)));
        }
        assert_eq!(count_reads(&rig) - before, reads, "{total:?}");
        assert_eq!(counted_metas(&out), told, "{total:?}");
    }
}
