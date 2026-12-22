use super::*;

#[test]
fn returned_cursors_keep_working_past_page_eviction_and_on_revisits() {
    let mut rig = new_rig(&[]);
    quick_browse(&mut rig);
    sign_in_browse(&mut rig);
    let mut cursor: Option<String> = None;
    let mut walked = Vec::new();
    for step in 0..12u32 {
        let id = 600 + step;
        let request = AppleBrowseRequest {
            view: AppleBrowseView::LibrarySongs,
            detail: None,
            cursor: cursor.take(),
            refresh: false,
            query: None,
        };
        let out = rig.browse(id, request);
        let page = page_for(&out, id).unwrap_or_else(|| panic!("page {step} failed: {out:?}"));
        assert!(failure_for(&out, id).is_none());
        walked.push(page.2);
        cursor = page.5;
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(
        walked.len(),
        9,
        "nine pages walked past eviction without a refusal"
    );
    let songs = rig
        .worker
        .browse
        .collections
        .get(&BrowseCollectionKey::LibrarySongs)
        .expect("library songs collection");
    assert_eq!(
        songs
            .pages
            .iter()
            .map(|page| page.offset)
            .collect::<Vec<_>>(),
        [25, 50, 75, 100, 125, 150, 175, 200],
        "only the newest eight page records stay cached"
    );

    // Revisit the first page after it was evicted: it is fetched again and its new chain keeps working.
    let sent_before = rig.browse_sent().len();
    let out = rig.browse(620, req(AppleBrowseView::LibrarySongs));
    let first = page_for(&out, 620).expect("refetched first page");
    assert_eq!(rig.browse_sent().len(), sent_before + 1);
    assert!(first.5.is_some());
    // Warm revisit reuses the same scope and one live continuation; the evicted second page is fetched cleanly.
    let warm = rig.browse(621, req(AppleBrowseView::LibrarySongs));
    let warm_page = page_for(&warm, 621).expect("warm first page");
    assert_eq!(warm_page.2, first.2);
    assert_eq!(
        warm_page.5, first.5,
        "live continuation reused on a revisit"
    );
    assert_eq!(rig.browse_sent().len(), sent_before + 1);
    let next_cursor = warm_page.5.expect("cursor for the next page");
    let out = rig.browse(
        622,
        AppleBrowseRequest {
            cursor: Some(next_cursor),
            ..req(AppleBrowseView::LibrarySongs)
        },
    );
    let second = page_for(&out, 622).expect("second page after revisit");
    assert_eq!(second.4.len(), 1);
}

#[test]
fn repeated_warm_first_page_visits_reuse_one_tracked_continuation_until_page_eviction() {
    let mut rig = new_rig(&[]);
    quick_browse(&mut rig);
    sign_in_browse(&mut rig);
    let first =
        page_for(&rig.browse(700, req(AppleBrowseView::LibrarySongs)), 700).expect("first page");
    let c1 = first.5.clone().expect("first cursor");
    let second = page_for(
        &rig.browse(
            701,
            AppleBrowseRequest {
                cursor: Some(c1.clone()),
                ..req(AppleBrowseView::LibrarySongs)
            },
        ),
        701,
    )
    .expect("second page");
    let c2 = second.5.clone().expect("second cursor");
    assert_eq!(rig.browse_sent().len(), 2);

    // Repeated warm first-page visits reuse one live continuation and do not grow the cursor table.
    let mut warm_cursor = None;
    for id in 702..707u32 {
        let out = rig.browse(id, req(AppleBrowseView::LibrarySongs));
        let page = page_for(&out, id).expect("warm first page");
        assert_eq!(page.2, first.2);
        match &warm_cursor {
            None => warm_cursor = Some(page.5.clone().expect("fresh live continuation")),
            Some(handle) => assert_eq!(
                page.5.as_deref(),
                Some(handle.as_str()),
                "the same live continuation is reused"
            ),
        }
        assert_eq!(rig.browse_sent().len(), 2, "warm visits never fetch");
    }
    let warm = warm_cursor.expect("warm handle");
    assert_ne!(
        warm, c1,
        "the consumed original handle is not handed out again"
    );
    assert_eq!(
        rig.worker.browse.cursors.len(),
        2,
        "one handle for each cached page that has a next page"
    );
    assert!(rig.worker.browse.cursors.contains_key(&warm));
    assert!(rig.worker.browse.cursors.contains_key(&c2));

    // Using the warm handle returns the already cached second page instead of fetching it again or duplicating 25.
    let served = page_for(
        &rig.browse(
            707,
            AppleBrowseRequest {
                cursor: Some(warm.clone()),
                ..req(AppleBrowseView::LibrarySongs)
            },
        ),
        707,
    )
    .expect("cached successor");
    assert_eq!(served.2, second.2);
    assert_eq!(served.5.as_deref(), Some(c2.as_str()));
    assert_eq!(
        rig.browse_sent().len(),
        2,
        "cached successor is not fetched again"
    );
    let songs = rig
        .worker
        .browse
        .collections
        .get(&BrowseCollectionKey::LibrarySongs)
        .expect("library songs collection");
    assert_eq!(
        songs
            .pages
            .iter()
            .map(|page| page.offset)
            .collect::<Vec<_>>(),
        [0, 25],
        "no duplicate page record at offset 25"
    );
    assert!(!rig.worker.browse.cursors.contains_key(&warm));

    // A fresh warm visit mints one replacement stored on the first page; page eviction removes it with the page.
    let warm_again = page_for(&rig.browse(708, req(AppleBrowseView::LibrarySongs)), 708)
        .expect("warm first page again")
        .5
        .expect("replacement handle");
    assert!(rig.worker.browse.cursors.contains_key(&warm_again));
    let mut cursor = c2;
    // Six more pages fill offsets 50 through 175; the page at 200 is the fixture's last and is fetched just after.
    for id in [709u32, 710, 711, 712, 713, 714] {
        let out = rig.browse(
            id,
            AppleBrowseRequest {
                cursor: Some(cursor),
                ..req(AppleBrowseView::LibrarySongs)
            },
        );
        let page = page_for(&out, id).unwrap_or_else(|| panic!("page {id} failed: {out:?}"));
        cursor = page
            .5
            .unwrap_or_else(|| panic!("page {id} should have a next cursor"));
    }
    let last = rig.browse(
        715,
        AppleBrowseRequest {
            cursor: Some(cursor),
            ..req(AppleBrowseView::LibrarySongs)
        },
    );
    let last_page = page_for(&last, 715).expect("last page");
    assert!(last_page.5.is_none(), "the last page ends the chain");
    assert_eq!(retired(&last), [first.2], "page nine evicts page one");
    let songs = rig
        .worker
        .browse
        .collections
        .get(&BrowseCollectionKey::LibrarySongs)
        .expect("library songs collection");
    assert_eq!(
        songs
            .pages
            .iter()
            .map(|page| page.offset)
            .collect::<Vec<_>>(),
        [25, 50, 75, 100, 125, 150, 175, 200]
    );
    assert!(
        !rig.worker.browse.cursors.contains_key(&warm_again),
        "evicting the page removes the continuation handle stored on it"
    );
}

#[test]
fn busy_admission_keeps_the_cursor_and_refuses_refresh_without_replacing_state() {
    let mut rig = new_rig(&[]);
    quick_browse(&mut rig);
    let generation = sign_in_browse(&mut rig);
    let first =
        page_for(&rig.browse(720, req(AppleBrowseView::LibrarySongs)), 720).expect("first page");
    let cursor = first.5.clone().expect("cursor");
    for n in 0..8 {
        rig.worker.browse.detail_refs.insert(
            format!("q{n}"),
            DetailRefRecord {
                target: DetailTarget::RecommendationGroup(format!("rec.q{n}")),
                generation,
                owner: BrowseCollectionKey::Recommendations,
                owner_scope: 0,
            },
        );
    }
    let shelf = |n: usize| AppleBrowseRequest {
        view: AppleBrowseView::Recommendations,
        detail: Some(detail_ref(
            ResourceNamespace::Catalog,
            ResourceKind::Shelf,
            &format!("q{n}"),
        )),
        cursor: None,
        refresh: false,
        query: None,
    };
    rig.hold_browse();
    for n in 0..8usize {
        rig.send(browse_msg(721 + n as u32, shelf(n)));
    }
    rig.drain(Duration::from_millis(40));
    assert_eq!(rig.worker.browse.jobs.len(), MAX_BROWSE_JOBS);

    // Load more while the queue is full: Busy, and the one-shot cursor stays live.
    let busy_load = rig.browse(
        729,
        AppleBrowseRequest {
            cursor: Some(cursor.clone()),
            ..req(AppleBrowseView::LibrarySongs)
        },
    );
    assert_eq!(
        failure_for(&busy_load, 729).expect("busy load more").4,
        AppleBrowseFailure::Busy
    );
    assert!(
        rig.worker.browse.cursors.contains_key(&cursor),
        "Busy must not consume the cursor"
    );
    assert!(
        rig.worker
            .browse
            .jobs
            .iter()
            .all(|job| !(job.key == BrowseCollectionKey::LibrarySongs && job.offset == 25))
    );

    // Refresh of an uncached collection while full: Busy, no empty collection record, old state untouched.
    let busy_refresh = rig.browse(
        730,
        AppleBrowseRequest {
            refresh: true,
            ..req(AppleBrowseView::Recent)
        },
    );
    assert_eq!(
        failure_for(&busy_refresh, 730).expect("busy refresh").4,
        AppleBrowseFailure::Busy
    );
    assert!(
        !rig.worker
            .browse
            .collections
            .contains_key(&BrowseCollectionKey::Recent),
        "a refused refresh leaves no empty collection record"
    );
    let songs = rig
        .worker
        .browse
        .collections
        .get(&BrowseCollectionKey::LibrarySongs)
        .expect("library songs collection");
    assert_eq!(songs.pages.len(), 1);
    assert_eq!(songs.revision, 1);

    // Free one slot by releasing one held reply; the same cursor is then admitted instead of rejected as invalid.
    assert!(rig.release_one_browse());
    let out = rig.until(|seen| {
        pages(seen).iter().any(|page| page.0 == 721)
            || failures(seen).iter().any(|failure| failure.0 == 721)
    });
    assert!(
        pages(&out).iter().any(|page| page.0 == 721)
            || failures(&out).iter().any(|failure| failure.0 == 721)
    );
    rig.send(browse_msg(
        731,
        AppleBrowseRequest {
            cursor: Some(cursor.clone()),
            ..req(AppleBrowseView::LibrarySongs)
        },
    ));
    assert!(
        rig.worker
            .browse
            .jobs
            .iter()
            .any(|job| job.key == BrowseCollectionKey::LibrarySongs && job.offset == 25),
        "the preserved cursor is admitted once a slot is free"
    );
    assert!(
        rig.worker.browse.cursors.contains_key(&cursor),
        "the cursor stays tied to the active load-more until its page is stored"
    );
    rig.release_all_browse();
    rig.settle_browse_work();
    assert!(rig.worker.browse.jobs.is_empty());
    assert!(rig.worker.browse.active_ids.is_empty());
    assert!(
        !rig.worker.browse.cursors.contains_key(&cursor),
        "a successful load-more consumes the cursor it was asked with"
    );
}

#[test]
fn a_terminal_retryable_load_more_failure_keeps_the_cursor_for_the_same_cursor_retry() {
    let mut rig = new_rig(&[]);
    quick_browse(&mut rig);
    sign_in_browse(&mut rig);
    let first =
        page_for(&rig.browse(740, req(AppleBrowseView::LibrarySongs)), 740).expect("first page");
    let cursor = first.5.clone().expect("cursor");

    // The load-more is accepted and exhausts its bounded retries on a transient server failure.
    rig.script_browse([
        BrowseReply::Status(500),
        BrowseReply::Status(500),
        BrowseReply::Status(500),
    ]);
    let out = rig.browse(
        741,
        AppleBrowseRequest {
            cursor: Some(cursor.clone()),
            ..req(AppleBrowseView::LibrarySongs)
        },
    );
    assert_eq!(
        failure_for(&out, 741)
            .expect("terminal retryable failure")
            .4,
        AppleBrowseFailure::Busy
    );
    assert_eq!(
        rig.browse_sent(),
        [
            ("librarySongs".to_string(), 25, 0),
            ("librarySongs".to_string(), 25, 25),
            ("librarySongs".to_string(), 25, 25),
            ("librarySongs".to_string(), 25, 25),
        ]
    );
    assert!(
        rig.worker.browse.cursors.contains_key(&cursor),
        "the same cursor survives a terminal retryable failure while its page and revision are live"
    );
    let songs = rig
        .worker
        .browse
        .collections
        .get(&BrowseCollectionKey::LibrarySongs)
        .expect("owning collection");
    assert_eq!(songs.revision, 1);
    assert!(songs.pages.iter().any(|page| page.offset == 0));

    // Retrying that identical cursor is accepted as a fresh read instead of InvalidRequest, and succeeds.
    let out = rig.browse(
        742,
        AppleBrowseRequest {
            cursor: Some(cursor.clone()),
            ..req(AppleBrowseView::LibrarySongs)
        },
    );
    let retried = page_for(&out, 742).expect("retry with the same cursor succeeds");
    assert_eq!(retried.4.len(), 1);
    assert!(retried.5.is_some(), "the successor page has its own cursor");
    assert_eq!(
        rig.browse_sent().last(),
        Some(&("librarySongs".to_string(), 25, 25)),
        "the retry fetched offset 25 once more"
    );
    assert!(
        !rig.worker.browse.cursors.contains_key(&cursor),
        "the cursor is consumed once the retried read stores its page"
    );
}

#[test]
fn a_refusal_from_apple_is_not_reported_as_being_offline() {
    let mut rig = new_rig(&[]);
    quick_browse(&mut rig);
    sign_in_browse(&mut rig);
    rig.script_browse([
        BrowseReply::Status(400),
        BrowseReply::Status(400),
        BrowseReply::Status(400),
    ]);
    let out = rig.browse(750, req(AppleBrowseView::LibraryAlbums));
    assert_eq!(
        failure_for(&out, 750).expect("terminal failure").4,
        AppleBrowseFailure::Unavailable
    );
}
