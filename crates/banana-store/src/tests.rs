use crate::likes::LocalLikes;
use crate::prefs::{
    LibrarySyncChoice, MAX_PREFS_BYTES, MemoryPrefsBackend, Preferences, PrefsBackend,
    PrefsWarning, load_prefs, save_prefs,
};
use crate::search::SearchIndex;
use banana_core::account::{AccountScoped, WipeReason};
use banana_core::ids::{AccountId, CatalogId, TrackIdentity};
use banana_core::track::{PlainText, TrackMeta};
use std::time::Instant;

fn account(name: &str) -> AccountId {
    AccountId::new(name).expect("valid account id")
}

fn track(identity: &str, title: &str, artist: &str, album: Option<&str>) -> TrackMeta {
    TrackMeta {
        identity: TrackIdentity::Catalog(CatalogId::new(identity).expect("valid catalog id")),
        library_id: None,
        title: PlainText::sanitize(title),
        artist: PlainText::sanitize(artist),
        album: album.map(PlainText::sanitize),
        duration_ms: Some(180_000),
    }
}

struct FailingBackend;

impl PrefsBackend for FailingBackend {
    fn read(&self) -> std::io::Result<Option<Vec<u8>>> {
        Err(std::io::Error::other("disk unreadable"))
    }

    fn write_atomic(&mut self, _bytes: &[u8]) -> std::io::Result<()> {
        Err(std::io::Error::other("disk read only"))
    }
}

#[test]
fn preferences_defaults_match_contract() {
    let p = Preferences::default();
    assert_eq!(p.schema, 1);
    assert_eq!(p.volume, 70);
    assert!(!p.muted);
    assert_eq!(p.library_sync, LibrarySyncChoice::Ask);
    assert!(!p.tour_dismissed);
    assert!(p.close_to_tray);
    assert_eq!(MAX_PREFS_BYTES, 16_384);
}

#[test]
fn empty_backend_returns_defaults_without_warning() {
    let backend = MemoryPrefsBackend::default();
    let (prefs, warning) = load_prefs(&backend);
    assert_eq!(prefs, Preferences::default());
    assert_eq!(warning, None);
}

#[test]
fn save_then_load_round_trips() {
    let mut backend = MemoryPrefsBackend::default();
    let prefs = Preferences {
        schema: 1,
        volume: 42,
        muted: true,
        library_sync: LibrarySyncChoice::Skipped,
        tour_dismissed: true,
        close_to_tray: false,
    };
    save_prefs(&mut backend, &prefs).expect("save works");
    let (loaded, warning) = load_prefs(&backend);
    assert_eq!(loaded, prefs);
    assert_eq!(warning, None);
}

#[test]
fn legacy_partial_json_fills_missing_fields_with_defaults() {
    let mut backend = MemoryPrefsBackend::default();
    backend
        .write_atomic(br#"{"volume":55,"muted":true}"#)
        .expect("write works");
    let (loaded, warning) = load_prefs(&backend);
    assert_eq!(warning, None);
    assert_eq!(loaded.volume, 55);
    assert!(loaded.muted);
    assert_eq!(loaded.schema, 1);
    assert!(loaded.close_to_tray);
    assert_eq!(loaded.library_sync, LibrarySyncChoice::Ask);
}

#[test]
fn unknown_fields_are_ignored_on_load_and_dropped_on_save() {
    let mut backend = MemoryPrefsBackend::default();
    backend
        .write_atomic(
            br#"{"schema":1,"volume":80,"muted":false,"librarySync":"enabled","tourDismissed":true,"closeToTray":false,"accountId":"acct-1","token":"secret-value","queue":["a","b"]}"#,
        )
        .expect("write works");
    let (loaded, warning) = load_prefs(&backend);
    assert_eq!(warning, None);
    assert_eq!(loaded.library_sync, LibrarySyncChoice::Enabled);
    assert_eq!(loaded.volume, 80);

    save_prefs(&mut backend, &loaded).expect("save works");
    let raw =
        String::from_utf8(backend.read().expect("read works").expect("bytes exist")).expect("utf8");
    assert!(raw.contains("\"schema\":1"));
    assert!(raw.contains("\"librarySync\":\"enabled\""));
    assert!(!raw.contains("accountId"));
    assert!(!raw.contains("secret-value"));
    assert!(!raw.contains("queue"));
}

#[test]
fn volume_is_clamped_on_load_and_save() {
    let mut backend = MemoryPrefsBackend::default();
    backend
        .write_atomic(br#"{"schema":1,"volume":250}"#)
        .expect("write works");
    let (loaded, warning) = load_prefs(&backend);
    assert_eq!(warning, None);
    assert_eq!(loaded.volume, 100);

    let hot = Preferences {
        volume: 255,
        ..Preferences::default()
    };
    save_prefs(&mut backend, &hot).expect("save works");
    let raw =
        String::from_utf8(backend.read().expect("read works").expect("bytes exist")).expect("utf8");
    assert!(raw.contains("\"volume\":100"));
    let (reloaded, warning) = load_prefs(&backend);
    assert_eq!(warning, None);
    assert_eq!(reloaded.volume, 100);
}

#[test]
fn oversize_invalid_or_future_schema_resets_to_defaults() {
    let mut backend = MemoryPrefsBackend::default();
    let oversize = vec![b' '; MAX_PREFS_BYTES + 1];
    backend.write_atomic(&oversize).expect("write works");
    let (prefs, warning) = load_prefs(&backend);
    assert_eq!(prefs, Preferences::default());
    assert_eq!(warning, Some(PrefsWarning::ResetToDefaults));

    backend.write_atomic(b"{ not json").expect("write works");
    let (prefs, warning) = load_prefs(&backend);
    assert_eq!(prefs, Preferences::default());
    assert_eq!(warning, Some(PrefsWarning::ResetToDefaults));

    backend
        .write_atomic(br#"{"schema":2,"volume":10,"muted":true}"#)
        .expect("write works");
    let (prefs, warning) = load_prefs(&backend);
    assert_eq!(prefs, Preferences::default());
    assert_eq!(warning, Some(PrefsWarning::ResetToDefaults));

    backend
        .write_atomic(br#"{"schema":1,"volume":"loud"}"#)
        .expect("write works");
    let (prefs, warning) = load_prefs(&backend);
    assert_eq!(prefs, Preferences::default());
    assert_eq!(warning, Some(PrefsWarning::ResetToDefaults));
}

#[test]
fn read_failure_resets_to_defaults_and_write_failure_propagates() {
    let failing = FailingBackend;
    let (prefs, warning) = load_prefs(&failing);
    assert_eq!(prefs, Preferences::default());
    assert_eq!(warning, Some(PrefsWarning::ResetToDefaults));

    let mut failing = FailingBackend;
    assert!(save_prefs(&mut failing, &Preferences::default()).is_err());
}

#[test]
fn search_matches_token_prefixes_not_substrings() {
    let me = account("me");
    let mut index = SearchIndex::new(me.clone());
    let tracks = vec![
        track("c1", "Harbor", "North Hall", Some("Shoreline")),
        track("c2", "Harbor (Live)", "North Hall", Some("Live at Dusk")),
        track("c3", "Northbound", "Oren Grey", Some("Distance")),
        track("c4", "Low Tide", "North Hall", Some("Shoreline")),
    ];
    assert_eq!(index.insert_batch(&me, &tracks), 4);
    assert_eq!(index.len(), 4);
    assert!(!index.is_empty());

    let harbor = index.search("Harbor", 10);
    assert_eq!(harbor.len(), 2);
    assert_eq!(harbor[0].doc.index(), 0);
    assert_eq!(harbor[0].track.title.as_str(), "Harbor");
    assert_eq!(harbor[1].track.title.as_str(), "Harbor (Live)");

    // Token prefix: "nort" finds North / Northbound / Northbound's artist etc.
    let nort = index.search("nort", 10);
    assert!(nort.iter().any(|h| h.track.title.as_str() == "Northbound"));
    // Not substring search: "orth" finds nothing.
    assert!(index.search("orth", 10).is_empty());

    // "North Hall" requires both tokens.
    let north_hall = index.search("north hall", 10);
    let titles: Vec<&str> = north_hall.iter().map(|h| h.track.title.as_str()).collect();
    assert!(titles.contains(&"Harbor"));
    assert!(titles.contains(&"Low Tide"));
    assert!(titles.contains(&"Harbor (Live)"));
    assert!(!titles.contains(&"Northbound"));

    // Album tokens match too.
    let shore = index.search("shore", 10);
    assert_eq!(shore.len(), 2);
}

#[test]
fn search_scores_title_over_artist_over_album_with_exact_bonus() {
    let me = account("me");
    let mut index = SearchIndex::new(me.clone());
    let tracks = vec![
        track("c1", "Harborlight", "Someone", None),
        track("c2", "Other Song", "Harbor Band", Some("Elsewhere")),
        track("c3", "Another Song", "Nobody", Some("Harbor")),
        track("c4", "Harbor", "Nobody", None),
    ];
    assert_eq!(index.insert_batch(&me, &tracks), 4);
    let hits = index.search("harbor", 10);
    let titles: Vec<&str> = hits.iter().map(|h| h.track.title.as_str()).collect();
    assert_eq!(
        titles,
        vec!["Harbor", "Harborlight", "Other Song", "Another Song"]
    );
    assert_eq!(hits[0].score, 4, "title exact: 3 + 1");
    assert_eq!(hits[1].score, 3, "title prefix");
    assert_eq!(hits[2].score, 3, "artist exact: 2 + 1");
    assert_eq!(hits[3].score, 2, "album exact: 1 + 1");
}

#[test]
fn search_ties_keep_insertion_order_and_limit_applies() {
    let me = account("me");
    let mut index = SearchIndex::new(me.clone());
    let tracks = vec![
        track("c1", "Echo", "One", None),
        track("c2", "Echo", "Two", None),
        track("c3", "Echo", "Three", None),
    ];
    assert_eq!(index.insert_batch(&me, &tracks), 3);
    let all = index.search("echo", 10);
    assert_eq!(all.len(), 3);
    assert_eq!(all[0].doc.index(), 0);
    assert_eq!(all[1].doc.index(), 1);
    assert_eq!(all[2].doc.index(), 2);
    let limited = index.search("echo", 2);
    assert_eq!(limited.len(), 2);
    assert_eq!(limited[0].doc.index(), 0);
    assert_eq!(index.search("echo", 0).len(), 0);
}

#[test]
fn search_ignores_empty_punctuation_queries_and_extra_tokens() {
    let me = account("me");
    let mut index = SearchIndex::new(me.clone());
    let tracks = vec![track(
        "c1",
        "Harbor Lights",
        "North Hall",
        Some("Shoreline"),
    )];
    assert_eq!(index.insert_batch(&me, &tracks), 1);
    assert!(index.search("", 10).is_empty());
    assert!(index.search("   ... ---", 10).is_empty());
    // Nine tokens: only the first eight count, so a ninth mismatch does not exclude.
    let hits = index.search("harbor lights north hall shoreline shor harb lig ZZZZZ", 10);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].score, 4 + 4 + 3 + 3 + 2 + 1 + 3 + 3);
}

#[test]
fn insert_handles_duplicates_account_scope_and_wipe() {
    let me = account("me");
    let other = account("other");
    let mut index = SearchIndex::new(me.clone());
    let first = vec![
        track("dup", "Harbor", "North Hall", None),
        track("dup", "Harbor Copy", "North Hall", None),
        track("c2", "Blue Hour", "Mira Vale", None),
    ];
    assert_eq!(index.insert_batch(&me, &first), 2);
    // Duplicate identity across batches is still indexed once.
    assert_eq!(
        index.insert_batch(&me, &[track("dup", "Again", "Someone", None)]),
        0
    );
    assert_eq!(index.len(), 2);
    // Another account is ignored.
    assert_eq!(
        index.insert_batch(&other, &[track("c9", "Harbor", "X", None)]),
        0
    );
    assert_eq!(index.len(), 2);
    let hits = index.search("harbor", 10);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].track.identity, first[0].identity);

    index.wipe_account_state(WipeReason::SignOut);
    assert!(index.is_empty());
    assert_eq!(index.len(), 0);
    assert!(index.search("harbor", 10).is_empty());
    // After a wipe the same identity can be indexed again.
    assert_eq!(
        index.insert_batch(&me, &[track("dup", "Harbor Reborn", "X", None)]),
        1
    );
}

#[test]
fn indexing_caps_at_max_docs_without_panic() {
    let me = account("me");
    let mut index = SearchIndex::new(me.clone());
    let mut indexed = 0usize;
    let mut next = 0usize;
    while next < SearchIndex::MAX_DOCS + 50 {
        let batch: Vec<TrackMeta> = (next..(next + 10_000).min(SearchIndex::MAX_DOCS + 50))
            .map(|i| TrackMeta {
                identity: TrackIdentity::Catalog(
                    CatalogId::new(format!("cap{i}")).expect("valid catalog id"),
                ),
                library_id: None,
                title: PlainText::sanitize(&format!("Track {i}")),
                artist: PlainText::sanitize("Bulk Artist"),
                album: None,
                duration_ms: None,
            })
            .collect();
        next += 10_000;
        indexed += index.insert_batch(&me, &batch);
    }
    assert_eq!(indexed, SearchIndex::MAX_DOCS);
    assert_eq!(index.len(), SearchIndex::MAX_DOCS);
    assert!(!index.search("track 99999", 5).is_empty());
}

fn synthetic_track(i: usize) -> TrackMeta {
    const WORDS: [&str; 24] = [
        "harbor",
        "north",
        "hall",
        "shoreline",
        "velvet",
        "sky",
        "golden",
        "hour",
        "night",
        "drive",
        "sunday",
        "slow",
        "blue",
        "light",
        "orbit",
        "first",
        "soft",
        "focus",
        "echo",
        "tide",
        "distance",
        "bloom",
        "ember",
        "quiet",
    ];
    let title = format!(
        "{} {} song {i}",
        WORDS[i % WORDS.len()],
        WORDS[(i * 7 + 3) % WORDS.len()]
    );
    let artist = format!("Artist {} {}", i % 997, WORDS[(i * 5) % WORDS.len()]);
    let album = Some(format!(
        "Album {} {}",
        i % 389,
        WORDS[(i * 11) % WORDS.len()]
    ));
    TrackMeta {
        identity: TrackIdentity::Catalog(CatalogId::new(format!("bench{i}")).expect("valid id")),
        library_id: None,
        title: PlainText::sanitize(&title),
        artist: PlainText::sanitize(&artist),
        album: album.as_deref().map(PlainText::sanitize),
        duration_ms: Some(200_000),
    }
}

#[test]
#[ignore = "release benchmark: cargo test --release -p banana-store -- --ignored"]
fn search_benchmark_50k_tracks_100_queries_p95_under_50ms() {
    let me = account("bench");
    let mut index = SearchIndex::new(me.clone());
    let tracks: Vec<TrackMeta> = (0..50_000).map(synthetic_track).collect();
    let start_build = Instant::now();
    let indexed = index.insert_batch(&me, &tracks);
    let build_ms = start_build.elapsed().as_millis();
    assert_eq!(indexed, 50_000);

    const WORDS: [&str; 24] = [
        "harbor", "north", "hall", "shore", "velvet", "sky", "gold", "hour", "night", "drive",
        "sunday", "slow", "blue", "light", "orbit", "first", "soft", "focus", "echo", "tide",
        "distance", "bloom", "ember", "quiet",
    ];
    let queries: Vec<String> = (0..100)
        .map(|q| {
            let w1 = WORDS[q % WORDS.len()];
            let artist = (q * 37) % 997;
            format!("{w1} artist {artist}")
        })
        .collect();
    assert_eq!(queries.len(), 100);

    let mut durations_us: Vec<u128> = Vec::with_capacity(queries.len());
    let mut total_hits = 0usize;
    for query in &queries {
        let start = Instant::now();
        let hits = index.search(query, 20);
        durations_us.push(start.elapsed().as_micros());
        total_hits += hits.len();
    }
    durations_us.sort_unstable();
    let p95_index = (durations_us.len() * 95).div_ceil(100).saturating_sub(1);
    let p95_us = durations_us[p95_index];
    let p95_ms = p95_us as f64 / 1000.0;
    assert!(total_hits > 0, "benchmark queries should hit some tracks");
    assert!(build_ms < 60_000, "index build took {build_ms} ms");
    assert!(
        p95_ms < 50.0,
        "p95 search latency {p95_ms:.3} ms exceeds 50 ms (build {build_ms} ms, total hits {total_hits})"
    );
}

#[test]
fn local_likes_toggle_contains_and_wipe() {
    let mut likes = LocalLikes::default();
    let catalog = TrackIdentity::Catalog(CatalogId::new("c1").expect("valid id"));
    assert!(!likes.contains(&catalog));
    assert!(likes.toggle(&catalog));
    assert!(likes.contains(&catalog));
    assert!(!likes.toggle(&catalog));
    assert!(!likes.contains(&catalog));
    let _ = likes.toggle(&catalog);
    likes.wipe_account_state(WipeReason::SignOut);
    assert!(!likes.contains(&catalog));
}
