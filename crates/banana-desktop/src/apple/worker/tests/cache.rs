use super::*;
use crate::apple::worker::browse_pages;

#[test]
fn the_library_songs_keep_two_thousand_rows_and_then_drop_the_oldest_page() {
    let mut rig = new_rig(&[]);
    quick_browse(&mut rig);
    sign_in_browse(&mut rig);
    let limit = browse_pages::page_limit(&BrowseCollectionKey::LibrarySongs);
    assert_eq!(limit * BROWSE_PAGE_ROWS, 2_000);
    assert_eq!(
        browse_pages::page_limit(&BrowseCollectionKey::LibraryAlbums),
        MAX_BROWSE_PAGES_PER_COLLECTION
    );
    let songs = |cursor: Option<String>| AppleBrowseRequest {
        cursor,
        ..req(AppleBrowseView::LibrarySongs)
    };
    let offsets = |rig: &Rig| -> Vec<u32> {
        rig.worker.browse.collections[&BrowseCollectionKey::LibrarySongs]
            .pages
            .iter()
            .map(|page| page.offset)
            .collect()
    };

    let (mut cursor, mut scopes) = (None, Vec::new());
    for n in 0..limit as u32 {
        let out = rig.browse(1000 + n, songs(cursor.take()));
        assert!(retired(&out).is_empty(), "page {n} drops no other page");
        let page = page_for(&out, 1000 + n).unwrap_or_else(|| panic!("page {n} failed: {out:?}"));
        scopes.push(page.2);
        cursor = page.5;
    }
    assert_eq!(offsets(&rig).len(), limit);
    let live_cursor = cursor.expect("cursor from the last kept page");
    assert!(rig.worker.browse.cursors.contains_key(&live_cursor));
    // The first page is still cached too: a warm visit serves it without a new upstream read.
    let sent_before = rig.browse_sent().len();
    let cached = page_for(&rig.browse(1900, songs(None)), 1900).expect("cached first page");
    assert_eq!(cached.2, scopes[0]);
    assert_eq!(rig.browse_sent().len(), sent_before);

    // One page more fits only by dropping page one and retiring its host scope.
    let out = rig.browse(1901, songs(Some(live_cursor.clone())));
    let page = page_for(&out, 1901).expect("one page more");
    assert_eq!(retired(&out), [scopes[0]], "only the oldest page goes");
    assert!(page.5.is_none(), "the fixture's last page");
    let kept = offsets(&rig);
    assert_eq!((kept.len(), kept[0], kept[limit - 1]), (limit, 25, 2_000));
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
    // The library songs have a page limit of their own and are not counted.
    let songs = rig.worker.browse.collections[&BrowseCollectionKey::LibrarySongs].bytes;
    assert!(rig.worker.browse.total_bytes - songs <= BROWSE_CACHE_BYTES);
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
