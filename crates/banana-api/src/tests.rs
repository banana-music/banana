use crate::editorial::editorial_to_plain;
use crate::loader::{LibraryLoader, LoaderAction, LoaderState};
use crate::mock::MockAppleCatalog;
use crate::storefront::{StorefrontChange, StorefrontTracker};
use crate::{ApiError, AppleCatalog, AppleLibrary, Page, PageCursor};
use banana_core::account::{AccountScoped, WipeReason};
use banana_core::ids::{AccountId, CatalogId, LibraryId, SourceId, StorefrontId, TrackIdentity};
use banana_core::track::{PlainText, SourceKind, SourceRef, TrackMeta};

fn account(name: &str) -> AccountId {
    AccountId::new(name).expect("valid account id")
}

fn storefront(name: &str) -> StorefrontId {
    StorefrontId::new(name).expect("valid storefront id")
}

fn cursor(path: &str) -> PageCursor {
    PageCursor::new(path).expect("valid cursor")
}

#[test]
fn cursor_requires_v1_prefix_and_byte_limit() {
    assert!(PageCursor::new("/v1/catalog/us/songs?offset=25").is_ok());
    assert_eq!(
        PageCursor::new("/v2/catalog").unwrap_err(),
        ApiError::Decode
    );
    assert_eq!(
        PageCursor::new("https://api.music.apple.com/v1/me").unwrap_err(),
        ApiError::Decode
    );
    assert_eq!(PageCursor::new("").unwrap_err(), ApiError::Decode);
    let exact = format!("/v1/{}", "a".repeat(508));
    assert_eq!(exact.len(), 512);
    assert!(PageCursor::new(&exact).is_ok());
    let too_long = format!("/v1/{}", "a".repeat(509));
    assert_eq!(PageCursor::new(&too_long).unwrap_err(), ApiError::Decode);
    assert_eq!(cursor("/v1/x").as_str(), "/v1/x");
}

#[test]
fn error_display_is_static_and_payload_free() {
    assert_eq!(
        ApiError::RateLimited {
            retry_after_ms: Some(1234)
        }
        .to_string(),
        "rate limited"
    );
    assert_eq!(ApiError::Server { status: 503 }.to_string(), "server error");
    assert_eq!(
        ApiError::MissingIdentity.to_string(),
        "item has neither catalog nor library id"
    );
    assert_eq!(ApiError::Unauthorized.to_string(), "not authorized");
    assert_eq!(ApiError::Forbidden.to_string(), "forbidden");
    assert_eq!(ApiError::NotFound.to_string(), "not found");
    assert_eq!(
        ApiError::Decode.to_string(),
        "response could not be decoded"
    );
    assert_eq!(ApiError::Offline.to_string(), "offline");
    assert_eq!(ApiError::Cancelled.to_string(), "cancelled");
}

#[test]
fn demo_catalog_has_nine_songs_and_three_collections() {
    let mock = MockAppleCatalog::demo();
    assert_eq!(
        mock.storefront().expect("storefront works"),
        storefront("us")
    );
    assert_eq!(mock.catalog_songs().len(), 9);
    let refs = mock.collection_refs();
    assert_eq!(refs.len(), 3);
    assert_eq!(refs[0].title.as_str(), "Golden Hour");
    assert_eq!(refs[1].title.as_str(), "Night Drive");
    assert_eq!(refs[2].title.as_str(), "Sunday Slow");

    let sf = storefront("us");
    let golden = mock
        .collection_tracks(&sf, &refs[0], None)
        .expect("collection works");
    assert_eq!(golden.items.len(), 9);
    assert!(golden.next.is_none());
    let night = mock
        .collection_tracks(&sf, &refs[1], None)
        .expect("collection works");
    assert_eq!(night.items.len(), 4);
    assert_eq!(night.items[0].title.as_str(), "In Orbit");
    let sunday = mock
        .collection_tracks(&sf, &refs[2], None)
        .expect("collection works");
    assert_eq!(sunday.items.len(), 4);
    assert_eq!(sunday.items[0].title.as_str(), "Soft Focus");

    let unknown = SourceRef {
        kind: SourceKind::Playlist,
        id: SourceId::new("pl.missing").expect("valid id"),
        title: PlainText::sanitize("Missing"),
    };
    assert_eq!(
        mock.collection_tracks(&sf, &unknown, None).unwrap_err(),
        ApiError::NotFound
    );
    assert_eq!(
        mock.collection_tracks(&storefront("br"), &refs[0], None)
            .unwrap_err(),
        ApiError::NotFound
    );
}

#[test]
fn demo_search_finds_harbor_and_pages_results() {
    let mock = MockAppleCatalog::demo();
    let sf = storefront("us");
    let page = mock
        .search_songs(&sf, "Harbor", 10, 0)
        .expect("search works");
    let titles: Vec<&str> = page.items.iter().map(|t| t.title.as_str()).collect();
    assert_eq!(titles, vec!["Harbor (Live)", "Harbor"]);
    assert!(page.next.is_none());

    let first = mock
        .search_songs(&sf, "North Hall", 1, 0)
        .expect("search works");
    assert_eq!(first.items.len(), 1);
    assert!(first.next.is_some());
    let rest = mock
        .search_songs(&sf, "North Hall", 10, 1)
        .expect("search works");
    assert_eq!(rest.items.len(), 2);
    assert!(rest.next.is_none());

    let none = mock
        .search_songs(&sf, "zzzz-no-match", 10, 0)
        .expect("search works");
    assert!(none.items.is_empty());
}

#[test]
fn demo_library_has_special_tracks_and_generated_pages() {
    let mock = MockAppleCatalog::demo();
    assert_eq!(mock.library_len(), 50_003);
    let page = mock.library_songs(None, 100).expect("library works");
    assert_eq!(page.items.len(), 100);
    assert!(page.next.is_some());

    let upload = &page.items[0];
    assert_eq!(
        upload.identity,
        TrackIdentity::LibraryUpload(upload.library_id.clone().expect("library id"))
    );
    assert_eq!(upload.title.as_str(), "Basement Tape (Upload)");

    let mapped = &page.items[1];
    assert!(matches!(mapped.identity, TrackIdentity::Catalog(_)));
    assert_eq!(
        mapped.identity,
        mock.catalog_songs()[0].identity,
        "library item that maps to the catalog shares the catalog identity"
    );

    let literal = &page.items[2];
    assert_eq!(literal.title.as_str(), "Say \"Hi\" & <Wave>");

    let generated = &page.items[3];
    assert_eq!(generated.title.as_str(), "Generated Song 00000");

    // Walk every page and make sure the count matches and cursors stay valid.
    let mut total = page.items.len();
    let mut next = page.next.clone();
    let mut guard = 0;
    while let Some(c) = next {
        let p = mock
            .library_songs(Some(&c), 100)
            .expect("library page works");
        total += p.items.len();
        next = p.next;
        guard += 1;
        assert!(guard < 1000);
    }
    assert_eq!(total, 50_003);
}

#[test]
fn fingerprint_is_stable_hex_or_none_when_empty() {
    let empty = MockAppleCatalog::default();
    assert_eq!(empty.library_fingerprint().expect("works"), None);
    assert_eq!(empty.library_len(), 0);

    let a = MockAppleCatalog::demo();
    let b = MockAppleCatalog::demo();
    let fa = a
        .library_fingerprint()
        .expect("works")
        .expect("non-empty library has a fingerprint");
    let fb = b
        .library_fingerprint()
        .expect("works")
        .expect("non-empty library has a fingerprint");
    assert_eq!(fa, fb);
    assert_eq!(fa.len(), 16);
    assert!(
        fa.chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    );
}

fn library_track(catalog: &str, library: Option<&str>) -> TrackMeta {
    TrackMeta {
        identity: TrackIdentity::Catalog(CatalogId::new(catalog).expect("valid catalog id")),
        library_id: library.map(|id| LibraryId::new(id).expect("valid library id")),
        title: PlainText::sanitize("Shared Title"),
        artist: PlainText::sanitize("Shared Artist"),
        album: Some(PlainText::sanitize("Shared Album")),
        duration_ms: Some(180_000),
    }
}

#[test]
fn fingerprint_hashes_library_ids_not_catalog_identities() {
    let library = |ids: [&str; 2]| {
        MockAppleCatalog::with_library(vec![
            library_track("c001", Some(ids[0])),
            library_track("c002", Some(ids[1])),
        ])
    };
    let first = library(["i.alpha1", "i.alpha2"])
        .library_fingerprint()
        .expect("works")
        .expect("non-empty library has a fingerprint");
    let same = library(["i.alpha1", "i.alpha2"])
        .library_fingerprint()
        .expect("works")
        .expect("non-empty library has a fingerprint");
    let different = library(["i.beta01", "i.beta02"])
        .library_fingerprint()
        .expect("works")
        .expect("non-empty library has a fingerprint");
    assert_eq!(first, same);
    assert_ne!(first, different);
    assert_eq!(first.len(), 16);
}

#[test]
fn fail_next_returns_scripted_error_then_recovers() {
    let mut mock = MockAppleCatalog::demo();
    let sf = storefront("us");
    mock.fail_next(ApiError::Server { status: 503 });
    mock.fail_next(ApiError::RateLimited {
        retry_after_ms: Some(2_000),
    });
    assert_eq!(
        mock.storefront().unwrap_err(),
        ApiError::Server { status: 503 }
    );
    assert_eq!(
        mock.search_songs(&sf, "Harbor", 5, 0).unwrap_err(),
        ApiError::RateLimited {
            retry_after_ms: Some(2_000)
        }
    );
    assert!(mock.storefront().is_ok());
    assert!(mock.library_songs(None, 10).is_ok());
}

#[test]
fn editorial_notes_strip_tags_decode_entities_and_collapse_space() {
    assert_eq!(
        editorial_to_plain("<p>Hello <b>world</b></p>").as_str(),
        "Hello world"
    );
    assert_eq!(
        editorial_to_plain("Rock &amp; Roll &lt;Live&gt; &quot;now&quot; &#39;here&#39;").as_str(),
        "Rock & Roll <Live> \"now\" 'here'"
    );
    assert_eq!(editorial_to_plain("a&nbsp;&nbsp;b\n\t c").as_str(), "a b c");
    assert_eq!(editorial_to_plain("&#65;&#x42;&#X43;").as_str(), "ABC");
    assert_eq!(
        editorial_to_plain("<div>one</div>\n\n<div>two</div>").as_str(),
        "one two"
    );
    assert_eq!(
        editorial_to_plain("  spaced   out  ").as_str(),
        "spaced out"
    );
}

#[test]
fn literal_titles_are_never_treated_as_html() {
    let title = PlainText::sanitize("Rock & Roll <Live>");
    assert_eq!(title.as_str(), "Rock & Roll <Live>");
    let title = PlainText::sanitize("Say \"Hi\" & <Wave>");
    assert_eq!(title.as_str(), "Say \"Hi\" & <Wave>");
    // Even if a stray tag-looking title passed through editorial cleanup it would
    // be mangled, which is why titles only ever use PlainText::sanitize.
    assert_eq!(
        editorial_to_plain("Rock & Roll <Live>").as_str(),
        "Rock & Roll"
    );
}

#[test]
fn storefront_tracker_reports_first_unchanged_and_changed() {
    let mut tracker = StorefrontTracker::default();
    assert_eq!(tracker.current(), None);
    assert_eq!(
        tracker.observe(storefront("us")),
        StorefrontChange::First(storefront("us"))
    );
    assert_eq!(tracker.current(), Some(&storefront("us")));
    assert_eq!(
        tracker.observe(storefront("us")),
        StorefrontChange::Unchanged
    );
    let changed = tracker.observe(storefront("br"));
    assert_eq!(
        changed,
        StorefrontChange::Changed {
            from: storefront("us"),
            to: storefront("br"),
        }
    );
    assert_eq!(tracker.current(), Some(&storefront("br")));
    tracker.wipe_account_state(WipeReason::AccountChanged);
    assert_eq!(tracker.current(), None);
    assert_eq!(
        tracker.observe(storefront("us")),
        StorefrontChange::First(storefront("us"))
    );
}

fn fetch_cursor(action: LoaderAction) -> (Option<PageCursor>, u16) {
    match action {
        LoaderAction::Fetch { cursor, limit } => (cursor, limit),
        other => panic!("expected Fetch, got {other:?}"),
    }
}

#[test]
fn loader_pages_to_done_and_never_has_two_fetches_in_flight() {
    let me = account("me");
    let mut loader = LibraryLoader::new(me.clone());
    assert_eq!(loader.state(), &LoaderState::Idle);
    assert_eq!(loader.poll(0), LoaderAction::Nothing);

    loader.start();
    assert_eq!(loader.state(), &LoaderState::Running);
    let (cursor0, limit) = fetch_cursor(loader.poll(0));
    assert!(cursor0.is_none());
    assert_eq!(limit, LibraryLoader::PAGE_LIMIT);
    assert_eq!(
        loader.poll(0),
        LoaderAction::Nothing,
        "second poll while a fetch is in flight"
    );

    let page = Page {
        items: Vec::new(),
        next: Some(cursor("/v1/mock/library/songs?offset=100")),
    };
    assert!(loader.on_page(&me, Ok(page), 10).is_some());
    let (cursor1, _) = fetch_cursor(loader.poll(10));
    assert_eq!(cursor1, Some(cursor("/v1/mock/library/songs?offset=100")));

    let last = Page {
        items: Vec::new(),
        next: None,
    };
    assert!(loader.on_page(&me, Ok(last), 20).is_some());
    assert_eq!(loader.state(), &LoaderState::Done);
    assert_eq!(loader.poll(30), LoaderAction::Nothing);
}

#[test]
fn loader_discards_pages_for_another_account() {
    let me = account("me");
    let other = account("other");
    let mut loader = LibraryLoader::new(me.clone());
    loader.start();
    let _ = loader.poll(0);
    let stale = Page {
        items: Vec::new(),
        next: None,
    };
    assert!(loader.on_page(&other, Ok(stale), 5).is_none());
    assert_eq!(loader.state(), &LoaderState::Running);
    assert_eq!(loader.loaded(), 0);
    // The original account's fetch is still in flight, so no second Fetch starts.
    assert_eq!(loader.poll(6), LoaderAction::Nothing);
    // A late page for the original account still resolves that fetch.
    let page = Page {
        items: Vec::new(),
        next: None,
    };
    assert!(loader.on_page(&me, Ok(page), 7).is_some());
    assert_eq!(loader.state(), &LoaderState::Done);
}

#[test]
fn loader_rate_limit_uses_retry_after_capped_at_five_minutes() {
    let me = account("me");
    let mut loader = LibraryLoader::new(me.clone());
    loader.start();
    let _ = loader.poll(0);
    assert!(
        loader
            .on_page(
                &me,
                Err(ApiError::RateLimited {
                    retry_after_ms: Some(999_999)
                }),
                1_000
            )
            .is_none()
    );
    assert_eq!(loader.state(), &LoaderState::Backoff { until_ms: 301_000 });
    assert_eq!(
        loader.poll(300_999),
        LoaderAction::WaitUntil { now_ms: 301_000 }
    );
    let (_, _) = fetch_cursor(loader.poll(301_000));

    // Without retry_after_ms it falls back to the exponential schedule.
    let mut loader = LibraryLoader::new(me.clone());
    loader.start();
    let _ = loader.poll(0);
    let _ = loader.on_page(
        &me,
        Err(ApiError::RateLimited {
            retry_after_ms: None,
        }),
        5_000,
    );
    assert_eq!(loader.state(), &LoaderState::Backoff { until_ms: 6_000 });
}

#[test]
fn loader_server_backoff_doubles_without_jitter_then_fails() {
    let me = account("me");
    let mut loader = LibraryLoader::new(me.clone());
    loader.start();
    let mut now = 0u64;
    let expected = [1_000u64, 2_000, 4_000, 8_000, 16_000, 32_000];
    for delay in expected {
        let _ = loader.poll(now);
        let _ = loader.on_page(&me, Err(ApiError::Server { status: 503 }), now);
        assert_eq!(
            loader.state(),
            &LoaderState::Backoff {
                until_ms: now + delay
            }
        );
        now += delay;
    }
    let _ = loader.poll(now);
    let _ = loader.on_page(&me, Err(ApiError::Server { status: 500 }), now);
    assert_eq!(
        loader.state(),
        &LoaderState::Failed(ApiError::Server { status: 500 })
    );
    assert_eq!(loader.poll(now + 100_000), LoaderAction::Nothing);
}

#[test]
fn loader_auth_failures_do_not_retry() {
    for error in [ApiError::Unauthorized, ApiError::Forbidden] {
        let me = account("me");
        let mut loader = LibraryLoader::new(me.clone());
        loader.start();
        let _ = loader.poll(0);
        let _ = loader.on_page(&me, Err(error), 0);
        assert_eq!(loader.state(), &LoaderState::Failed(error));
    }
}

#[test]
fn loader_pause_resume_cancel_and_wipe() {
    let me = account("me");
    let mut loader = LibraryLoader::new(me.clone());
    loader.start();
    let _ = loader.poll(0);
    let page = Page {
        items: Vec::new(),
        next: None,
    };
    let _ = loader.on_page(&me, Ok(page), 1);
    assert_eq!(loader.state(), &LoaderState::Done);

    loader.start();
    let _ = loader.poll(2);
    loader.pause();
    assert_eq!(loader.state(), &LoaderState::Paused);
    assert_eq!(loader.poll(3), LoaderAction::Nothing);
    loader.resume();
    assert_eq!(loader.state(), &LoaderState::Running);

    loader.cancel();
    assert_eq!(loader.state(), &LoaderState::Cancelled);
    assert_eq!(loader.poll(4), LoaderAction::Nothing);

    loader.start();
    assert_eq!(loader.state(), &LoaderState::Running);
    loader.wipe_account_state(WipeReason::SignOut);
    assert_eq!(loader.state(), &LoaderState::Cancelled);
}

#[test]
fn loader_pause_resume_preserves_backoff_deadline() {
    let me = account("me");
    let mut loader = LibraryLoader::new(me.clone());
    loader.start();
    let _ = loader.poll(0);
    let _ = loader.on_page(
        &me,
        Err(ApiError::RateLimited {
            retry_after_ms: Some(5_000),
        }),
        0,
    );
    assert_eq!(loader.state(), &LoaderState::Backoff { until_ms: 5_000 });

    loader.pause();
    assert_eq!(loader.state(), &LoaderState::Paused);
    assert_eq!(loader.poll(1_000), LoaderAction::Nothing);
    loader.resume();
    assert_eq!(loader.state(), &LoaderState::Backoff { until_ms: 5_000 });
    assert_eq!(
        loader.poll(1_000),
        LoaderAction::WaitUntil { now_ms: 5_000 }
    );
    let (_, limit) = fetch_cursor(loader.poll(5_000));
    assert_eq!(limit, LibraryLoader::PAGE_LIMIT);
    assert_eq!(loader.state(), &LoaderState::Running);

    // A pause with no saved deadline still resumes straight to Running.
    loader.pause();
    loader.resume();
    assert_eq!(loader.state(), &LoaderState::Running);

    // cancel clears any saved backoff deadline before the next start.
    let _ = loader.on_page(&me, Err(ApiError::Server { status: 503 }), 6_000);
    assert_eq!(loader.state(), &LoaderState::Backoff { until_ms: 8_000 });
    loader.pause();
    loader.cancel();
    loader.start();
    loader.pause();
    loader.resume();
    assert_eq!(loader.state(), &LoaderState::Running);
}

#[test]
fn loader_paused_during_request_waits_for_resume_after_retryable_error() {
    let me = account("me");
    for (error, deadline) in [
        (
            ApiError::RateLimited {
                retry_after_ms: Some(5_000),
            },
            5_100,
        ),
        (ApiError::Server { status: 503 }, 1_100),
    ] {
        let mut loader = LibraryLoader::new(me.clone());
        loader.start();
        fetch_cursor(loader.poll(0));
        loader.pause();
        assert!(loader.on_page(&me, Err(error), 100).is_none());
        assert_eq!(loader.state(), &LoaderState::Paused);
        assert_eq!(loader.poll(deadline), LoaderAction::Nothing);

        loader.resume();
        assert_eq!(loader.state(), &LoaderState::Backoff { until_ms: deadline });
        fetch_cursor(loader.poll(deadline));
    }
}

#[test]
fn loader_retry_counter_resets_after_a_good_page() {
    let me = account("me");
    let mut loader = LibraryLoader::new(me.clone());
    loader.start();
    let _ = loader.poll(0);
    let _ = loader.on_page(&me, Err(ApiError::Server { status: 500 }), 0);
    assert_eq!(loader.state(), &LoaderState::Backoff { until_ms: 1_000 });
    let _ = loader.poll(1_000);
    let _ = loader.on_page(
        &me,
        Ok(Page {
            items: Vec::new(),
            next: Some(cursor("/v1/mock/library/songs?offset=100")),
        }),
        1_000,
    );
    let _ = loader.poll(1_000);
    let _ = loader.on_page(&me, Err(ApiError::Server { status: 502 }), 2_000);
    assert_eq!(loader.state(), &LoaderState::Backoff { until_ms: 3_000 });
}
