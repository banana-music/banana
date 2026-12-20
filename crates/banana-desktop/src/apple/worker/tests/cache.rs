use super::*;

#[test]
fn the_cache_keeps_eight_pages_per_collection_and_evicts_the_oldest_on_page_nine() {
    let mut rig = new_rig(&[]);
    quick_browse(&mut rig);
    sign_in_browse(&mut rig);

    // Eight pages of one collection are 200 rows, the page's list cap: all eight records, cursors and scopes stay
    // live until a ninth page is stored.
    let mut cursor: Option<String> = None;
    let mut scopes = Vec::new();
    let mut retired_scopes = Vec::new();
    for n in 0..8u32 {
        let id = 100 + n;
        let out = rig.browse(
            id,
            AppleBrowseRequest {
                view: AppleBrowseView::LibrarySongs,
                detail: None,
                cursor: cursor.take(),
                refresh: false,
                query: None,
            },
        );
        retired_scopes.extend(retired(&out));
        let page = page_for(&out, id).unwrap_or_else(|| panic!("page {n} failed: {out:?}"));
        scopes.push(page.2);
        cursor = page.5;
    }
    assert_eq!(scopes.len(), 8);
    assert!(
        retired_scopes.is_empty(),
        "eight pages are all usable without scope retirement"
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
        [0, 25, 50, 75, 100, 125, 150, 175]
    );
    assert_eq!(songs.pages.len(), MAX_BROWSE_PAGES_PER_COLLECTION);
    assert!(rig.worker.browse.total_bytes <= BROWSE_CACHE_BYTES);
    let live_cursor = cursor.expect("cursor from the eighth page");
    assert!(rig.worker.browse.cursors.contains_key(&live_cursor));
    // The first page is still cached too: a warm visit serves it without a new upstream read.
    let sent_before = rig.browse_sent().len();
    let cached = page_for(&rig.browse(198, req(AppleBrowseView::LibrarySongs)), 198)
        .expect("cached first page");
    assert_eq!(cached.2, scopes[0]);
    assert_eq!(
        rig.browse_sent().len(),
        sent_before,
        "eight cached pages stay usable"
    );

    // Page nine fits in the same eight-record cache only by evicting page one and retiring its host scope; the
    // newest eight pages remain cached.
    let out = rig.browse(
        150,
        AppleBrowseRequest {
            view: AppleBrowseView::LibrarySongs,
            detail: None,
            cursor: Some(live_cursor.clone()),
            refresh: false,
            query: None,
        },
    );
    let page = page_for(&out, 150).expect("page nine");
    assert_eq!(
        retired(&out),
        [scopes[0]],
        "page nine evicts only the oldest page"
    );
    assert_eq!(page.4.len(), 1);
    assert!(page.5.is_none(), "the fixture's ninth page is its last");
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
    assert_eq!(songs.pages.len(), MAX_BROWSE_PAGES_PER_COLLECTION);
    assert!(!rig.worker.browse.cursors.contains_key(&live_cursor));
}

#[test]
fn live_collections_survive_detail_opens_and_evict_only_past_sixteen() {
    let mut rig = new_rig(&[]);
    quick_browse(&mut rig);
    let generation = sign_in_browse(&mut rig);
    assert_eq!(MAX_BROWSE_COLLECTIONS, 16);

    // One live feed with a pending continuation cursor stays cached while fifteen detail collections open: the
    // sixteen slots cover Home's feeds, the Library feeds and their opened details.
    let first = page_for(&rig.browse(100, req(AppleBrowseView::LibrarySongs)), 100)
        .expect("songs feed first page");
    let songs_scope = first.2;
    let songs_cursor = first.5.clone().expect("songs feed next cursor");
    for n in 0..=MAX_BROWSE_COLLECTIONS - 1 {
        rig.worker.browse.detail_refs.insert(
            format!("s{n}"),
            DetailRefRecord {
                target: DetailTarget::RecommendationGroup(format!("rec.g{n}")),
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
            &format!("s{n}"),
        )),
        cursor: None,
        refresh: false,
        query: None,
    };
    let mut eviction_retired = Vec::new();
    for n in 0..MAX_BROWSE_COLLECTIONS - 1 {
        let out = rig.browse(120 + n as u32, shelf(n));
        assert!(page_for(&out, 120 + n as u32).is_some(), "shelf {n} opened");
        eviction_retired.extend(retired(&out));
    }
    assert_eq!(rig.worker.browse.collections.len(), MAX_BROWSE_COLLECTIONS);
    assert!(
        rig.worker
            .browse
            .collections
            .contains_key(&BrowseCollectionKey::LibrarySongs),
        "the live feed survives fifteen detail opens"
    );
    assert!(
        eviction_retired.is_empty(),
        "nothing is evicted while the cache is at the sixteen-collection cap"
    );
    assert!(rig.worker.browse.cursors.contains_key(&songs_cursor));

    // The seventeenth collection evicts the least recently used one (the untouched songs feed) with its pending
    // cursor, retiring its host scope so stale rows can no longer play.
    let extra = MAX_BROWSE_COLLECTIONS - 1;
    let out = rig.browse(140, shelf(extra));
    assert!(
        page_for(&out, 140).is_some(),
        "seventeenth collection opened"
    );
    assert_eq!(rig.worker.browse.collections.len(), MAX_BROWSE_COLLECTIONS);
    assert!(
        !rig.worker
            .browse
            .collections
            .contains_key(&BrowseCollectionKey::LibrarySongs),
        "the least recently used collection was evicted past the cap"
    );
    assert_eq!(retired(&out), [songs_scope]);
    assert!(!rig.worker.browse.cursors.contains_key(&songs_cursor));
    let refused_out = rig.browse(
        141,
        AppleBrowseRequest {
            cursor: Some(songs_cursor),
            ..req(AppleBrowseView::LibrarySongs)
        },
    );
    assert_eq!(
        failure_for(&refused_out, 141)
            .expect("evicted cursor refused")
            .4,
        AppleBrowseFailure::InvalidRequest
    );
    let sent_before = rig.browse_sent().len();
    let reread = rig.browse(142, req(AppleBrowseView::LibrarySongs));
    assert!(page_for(&reread, 142).is_some());
    assert!(
        rig.browse_sent().len() > sent_before,
        "evicted first page is fetched again"
    );

    // The shared byte budget still caps every cached page regardless of the larger record counts: give every cached
    // page a large weight and add one more collection; eviction retires scopes until the total is back under budget.
    {
        let browse = &mut rig.worker.browse;
        let mut total = 0usize;
        for collection in browse.collections.values_mut() {
            for page in collection.pages.iter_mut() {
                page.bytes = 80_000;
            }
            collection.bytes = 80_000 * collection.pages.len();
            total += collection.bytes;
        }
        browse.total_bytes = total;
        assert!(total > BROWSE_CACHE_BYTES);
    }
    rig.worker.browse.detail_refs.insert(
        format!("s{extra}1"),
        DetailRefRecord {
            target: DetailTarget::RecommendationGroup(format!("rec.g{extra}1")),
            generation,
            owner: BrowseCollectionKey::Recommendations,
            owner_scope: 0,
        },
    );
    let out = rig.browse(
        143,
        AppleBrowseRequest {
            view: AppleBrowseView::Recommendations,
            detail: Some(detail_ref(
                ResourceNamespace::Catalog,
                ResourceKind::Shelf,
                &format!("s{extra}1"),
            )),
            cursor: None,
            refresh: false,
            query: None,
        },
    );
    assert!(page_for(&out, 143).is_some());
    assert!(rig.worker.browse.total_bytes <= BROWSE_CACHE_BYTES);
    assert!(rig.worker.browse.collections.len() <= MAX_BROWSE_COLLECTIONS);
    assert!(
        !retired(&out).is_empty(),
        "byte eviction retired page scopes"
    );
}

#[test]
fn refreshing_distinct_collections_stays_within_the_sixteen_collection_cap() {
    let mut rig = new_rig(&[]);
    quick_browse(&mut rig);
    let generation = sign_in_browse(&mut rig);
    for n in 0..MAX_BROWSE_COLLECTIONS + 1 {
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
    let mut retired_scopes = Vec::new();
    for n in 0..MAX_BROWSE_COLLECTIONS + 1 {
        let id = 740 + n as u32;
        let request = AppleBrowseRequest {
            view: AppleBrowseView::Recommendations,
            detail: Some(detail_ref(
                ResourceNamespace::Catalog,
                ResourceKind::Shelf,
                &format!("q{n}"),
            )),
            cursor: None,
            refresh: true,
            query: None,
        };
        let out = rig.browse(id, request);
        let _ = page_for(&out, id).unwrap_or_else(|| panic!("refresh {n} failed: {out:?}"));
        retired_scopes.extend(retired(&out));
    }
    assert_eq!(
        rig.worker.browse.collections.len(),
        MAX_BROWSE_COLLECTIONS,
        "seventeen distinct refreshes keep at most sixteen collections"
    );
    assert!(
        rig.worker
            .browse
            .collections
            .contains_key(&BrowseCollectionKey::RecommendationShelf("rec.q16".into()))
    );
    assert!(
        !rig.worker
            .browse
            .collections
            .contains_key(&BrowseCollectionKey::RecommendationShelf("rec.q0".into())),
        "the least recently used collection was evicted for the new refresh"
    );
    assert!(
        !retired_scopes.is_empty(),
        "the eviction retired the evicted page scope"
    );
}
