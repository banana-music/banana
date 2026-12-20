use crate::{
    art::{ArtKey, ArtKind, ArtSource, serve_art},
    config::test_pick_folder,
    core_thread::{CoreEvent, CoreHandle, CoreMsg, RequestGate, SCAN_REQUEST_DEBOUNCE},
    library_host::{self, LibraryRequest},
    library_worker::*,
};
use banana_audio::PathResolver;
use banana_core::ids::LocalId;
use banana_host::{HostMode, Router, ShellRequest};
use banana_ipc::{Inbound, LibMode, Outbound, ScanStatus, Skipped};
use banana_library::{ArtIndex, PathIndex, ScanCache, ScanOptions, ScanOutput, scan};
use banana_playback::{FakePlaybackEngine, FakeScript};
use banana_store::{LibraryRoots, MemoryPrefsBackend, Preferences, load_roots, roots_backend};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

const WAIT: Duration = Duration::from_secs(10);

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("banana-lib-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn art_dir(&self) -> PathBuf {
        self.0.join(ART_DIR_NAME)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn fixtures_good() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../banana-library/tests/fixtures/good")
}

fn real_scan(art_dir: &Path) -> ScanOutput {
    scan(
        &[fixtures_good()],
        &ScanCache::default(),
        art_dir,
        &AtomicBool::new(false),
        |_| {},
    )
}

// ---- A scanner the tests steer -------------------------------------------

enum Step {
    /// Return `output` at once.
    Finish,
    /// Wait for the cancel flag, then return a cancelled, partial output.
    Block,
    /// Report this many progress ticks, then return `output`.
    Ticks(u32),
    Panic,
}

struct FakeScanner {
    steps: Mutex<VecDeque<Step>>,
    output: ScanOutput,
    calls: Mutex<Vec<Vec<PathBuf>>>,
    /// The choices each scan was started with, in order.
    options: Mutex<Vec<ScanOptions>>,
    started: Mutex<mpsc::Sender<()>>,
}

impl FakeScanner {
    fn new(steps: Vec<Step>, output: ScanOutput) -> (Arc<Self>, mpsc::Receiver<()>) {
        let (tx, rx) = mpsc::channel();
        let scanner = Arc::new(Self {
            steps: Mutex::new(steps.into()),
            output,
            calls: Mutex::default(),
            options: Mutex::default(),
            started: Mutex::new(tx),
        });
        (scanner, rx)
    }

    fn calls(&self) -> Vec<Vec<PathBuf>> {
        self.calls.lock().unwrap().clone()
    }

    fn options(&self) -> Vec<ScanOptions> {
        self.options.lock().unwrap().clone()
    }
}

impl Scanner for FakeScanner {
    fn scan_with(
        &self,
        roots: &[PathBuf],
        previous: &ScanCache,
        art_dir: &Path,
        cancel: &AtomicBool,
        options: ScanOptions,
        progress: &mut dyn FnMut(u32),
    ) -> ScanOutput {
        self.options.lock().unwrap().push(options);
        self.scan(roots, previous, art_dir, cancel, progress)
    }

    fn scan(
        &self,
        roots: &[PathBuf],
        _previous: &ScanCache,
        _art_dir: &Path,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u32),
    ) -> ScanOutput {
        self.calls.lock().unwrap().push(roots.to_vec());
        let _ = self.started.lock().unwrap().send(());
        let step = self
            .steps
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Step::Finish);
        match step {
            Step::Finish => self.output.clone(),
            Step::Ticks(count) => {
                for found in 1..=count {
                    progress(found);
                }
                self.output.clone()
            }
            Step::Block => {
                let deadline = Instant::now() + WAIT;
                while !cancel.load(Ordering::Acquire) && Instant::now() < deadline {
                    thread::sleep(Duration::from_millis(1));
                }
                ScanOutput {
                    cancelled: true,
                    ..ScanOutput::default()
                }
            }
            Step::Panic => panic!("scripted scan panic"),
        }
    }
}

fn worker_with(
    scanner: Arc<dyn Scanner>,
    scratch: &Scratch,
) -> (LibraryWorker, mpsc::Receiver<WorkerEvent>) {
    let (tx, rx) = mpsc::channel();
    let worker = LibraryWorker::spawn(
        scanner,
        scratch.0.clone(),
        scratch.art_dir(),
        move |event| tx.send(event).is_ok(),
    )
    .unwrap();
    (worker, rx)
}

fn no_more(rx: &mpsc::Receiver<WorkerEvent>) {
    assert!(
        rx.recv_timeout(Duration::from_millis(300)).is_err(),
        "no further events expected"
    );
}

// ---- Throttle and worker --------------------------------------------------

#[test]
fn progress_is_let_through_once_per_interval() {
    let start = Instant::now();
    let mut throttle = Throttle::new(PROGRESS_INTERVAL);
    assert_eq!(PROGRESS_INTERVAL, Duration::from_millis(250));
    assert!(throttle.admit(start), "the first report goes out at once");
    assert!(!throttle.admit(start));
    assert!(!throttle.admit(start + Duration::from_millis(249)));
    assert!(throttle.admit(start + Duration::from_millis(250)));
    assert!(!throttle.admit(start + Duration::from_millis(499)));
    assert!(throttle.admit(start + Duration::from_millis(500)));
    // A clock that steps back never lets a report through early.
    assert!(!throttle.admit(start));
}

#[test]
fn a_rescan_cancels_the_running_scan_and_only_the_newest_reports() {
    let scratch = Scratch::new("rescan");
    let (scanner, started) =
        FakeScanner::new(vec![Step::Block, Step::Finish], ScanOutput::default());
    let (worker, events) = worker_with(scanner.clone(), &scratch);

    let first = worker.start(vec![PathBuf::from("C:\\one")], ScanCache::default());
    started.recv_timeout(WAIT).unwrap();
    let second = worker.start(vec![PathBuf::from("C:\\two")], ScanCache::default());
    assert_eq!((first, second), (1, 2));

    match events.recv_timeout(WAIT).unwrap() {
        WorkerEvent::Done { generation, output } => {
            assert_eq!(generation, 2);
            assert!(!output.cancelled);
        }
        other => panic!("unexpected {other:?}"),
    }
    // The cancelled first scan is stale and never reported.
    no_more(&events);
    assert_eq!(
        scanner.calls(),
        vec![
            vec![PathBuf::from("C:\\one")],
            vec![PathBuf::from("C:\\two")]
        ]
    );
}

#[test]
fn an_explicit_cancel_still_reports_the_cancelled_scan() {
    let scratch = Scratch::new("cancel");
    let (scanner, started) = FakeScanner::new(vec![Step::Block], ScanOutput::default());
    let (worker, events) = worker_with(scanner, &scratch);
    let generation = worker.start(vec![PathBuf::from("C:\\one")], ScanCache::default());
    started.recv_timeout(WAIT).unwrap();
    worker.cancel();
    match events.recv_timeout(WAIT).unwrap() {
        WorkerEvent::Done {
            generation: reported,
            output,
        } => {
            assert_eq!(reported, generation);
            assert!(output.cancelled);
        }
        other => panic!("unexpected {other:?}"),
    }
    // A cancelled scan writes no cache.
    assert!(!scratch.0.join("library-cache.json").exists());
}

#[test]
fn a_burst_of_progress_becomes_one_report_and_the_cache_is_saved_before_done() {
    let scratch = Scratch::new("progress");
    let (scanner, _started) = FakeScanner::new(vec![Step::Ticks(500)], ScanOutput::default());
    let (worker, events) = worker_with(scanner, &scratch);
    let generation = worker.start(vec![PathBuf::from("C:\\one")], ScanCache::default());

    match events.recv_timeout(WAIT).unwrap() {
        WorkerEvent::Progress {
            generation: reported,
            found,
        } => assert_eq!((reported, found), (generation, 1)),
        other => panic!("unexpected {other:?}"),
    }
    match events.recv_timeout(WAIT).unwrap() {
        WorkerEvent::Done { output, .. } => assert!(!output.cancelled),
        other => panic!("unexpected {other:?}"),
    }
    assert!(scratch.0.join("library-cache.json").is_file());
    no_more(&events);
}

#[test]
fn a_panicking_scan_is_contained_and_the_worker_keeps_working() {
    let scratch = Scratch::new("panic");
    let (scanner, _started) =
        FakeScanner::new(vec![Step::Panic, Step::Finish], ScanOutput::default());
    let (worker, events) = worker_with(scanner, &scratch);

    worker.start(vec![PathBuf::from("C:\\one")], ScanCache::default());
    assert!(
        matches!(
            events.recv_timeout(WAIT).unwrap(),
            WorkerEvent::Failed { generation: 1 }
        ),
        "a panic is reported as a failure and keeps the old library"
    );
    worker.start(vec![PathBuf::from("C:\\one")], ScanCache::default());
    match events.recv_timeout(WAIT).unwrap() {
        WorkerEvent::Done { output, .. } => assert!(!output.cancelled),
        other => panic!("unexpected {other:?}"),
    }
}

// ---- Indexes: artwork and audio resolve through one object ----------------

#[test]
fn a_real_scan_feeds_the_art_route_and_the_audio_resolver() {
    let scratch = Scratch::new("indexes");
    let out = real_scan(&scratch.art_dir());
    assert!(!out.paths.is_empty(), "the good fixtures scan");
    let ids: Vec<String> = out
        .library
        .songs
        .iter()
        .map(|song| song.id.clone())
        .collect();
    let song_count = out.paths.len();
    let indexes = Indexes::new();
    assert_eq!(indexes.song_count(), 0);

    // Nothing resolves before the first swap.
    let first = LocalId::parse(&ids[0]).unwrap();
    assert!(indexes.resolve(&first).is_none());

    indexes.swap(out.paths, out.art);
    assert_eq!(indexes.song_count(), song_count);
    for id in &ids {
        let path = indexes.resolve(&LocalId::parse(id).unwrap()).unwrap();
        assert!(path.starts_with(fixtures_good().canonicalize().unwrap()) || path.is_file());
    }
    let unknown = LocalId::from_bytes([0xee; 16]);
    assert!(indexes.resolve(&unknown).is_none());

    // A listed image is served with its stored type and a key under the other type is a miss.
    // A file that is on disk but not in the scan index is never served.
    let mut served = 0;
    for entry in fs::read_dir(scratch.art_dir()).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        let (hex, ext) = name.split_once('.').unwrap();
        let (kind, other) = match ext {
            "jpg" => (ArtKind::Jpeg, ArtKind::Png),
            "png" => (ArtKind::Png, ArtKind::Jpeg),
            _ => continue,
        };
        let uri = format!("banana://localhost/art/{hex}.{ext}");
        let key = ArtKey::from_bytes(decode_hex(hex));
        let Some(body) = serve_art(&*indexes, "GET", &uri) else {
            assert!(indexes.lookup(&key, kind).is_none());
            continue;
        };
        assert_eq!(body.bytes, fs::read(&path).unwrap());
        assert_eq!(indexes.lookup(&key, kind).map(|file| file.kind), Some(kind));
        assert!(indexes.lookup(&key, other).is_none());
        served += 1;
    }
    assert!(served > 0, "the fixtures carry embedded covers");
    assert_eq!(indexes.art_count(), served);

    // A route that is not in the scan is a miss, even with a real file name shape.
    let missing = format!("banana://localhost/art/{}.jpg", "0".repeat(32));
    assert!(serve_art(&*indexes, "GET", &missing).is_none());

    // Clearing the table stops the art route at once; songs stay.
    indexes.clear_art();
    assert_eq!(indexes.art_count(), 0);
    assert_eq!(indexes.song_count(), song_count);

    indexes.swap(PathIndex::default(), ArtIndex::default());
    assert!(indexes.resolve(&first).is_none());
}

fn decode_hex(hex: &str) -> [u8; 16] {
    let mut bytes = [0u8; 16];
    for (slot, pair) in bytes.iter_mut().zip(hex.as_bytes().chunks_exact(2)) {
        *slot = u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap();
    }
    bytes
}

// ---- Clearing the art cache ----------------------------------------------

#[test]
fn clearing_the_art_cache_removes_only_files_in_the_art_folder() {
    let scratch = Scratch::new("clear");
    let art = scratch.art_dir();
    fs::create_dir_all(art.join("nested")).unwrap();
    fs::write(art.join("a.jpg"), b"a").unwrap();
    fs::write(art.join("b.png"), b"b").unwrap();
    fs::write(art.join("nested").join("keep.txt"), b"k").unwrap();
    fs::write(scratch.0.join("prefs.json"), b"{}").unwrap();
    fs::write(scratch.0.join("library.json"), b"{}").unwrap();

    clear_art_dir(&art).unwrap();
    assert!(!art.join("a.jpg").exists() && !art.join("b.png").exists());
    assert!(
        art.join("nested").join("keep.txt").exists(),
        "sub-folders are left alone"
    );
    assert!(art.is_dir());
    assert!(scratch.0.join("prefs.json").exists());
    assert!(scratch.0.join("library.json").exists());

    // A missing folder is fine.
    fs::remove_dir_all(&art).unwrap();
    clear_art_dir(&art).unwrap();
}

#[test]
fn only_a_folder_named_art_can_be_cleared() {
    let scratch = Scratch::new("clearname");
    let other = scratch.0.join("music");
    fs::create_dir_all(&other).unwrap();
    fs::write(other.join("song.flac"), b"s").unwrap();
    assert!(clear_art_dir(&other).is_err());
    assert!(clear_art_dir(&scratch.0).is_err());
    assert!(clear_art_dir(Path::new("C:\\")).is_err());
    assert!(other.join("song.flac").exists());
    // A file named `art` is not a folder.
    let file = scratch.0.join("sub").join(ART_DIR_NAME);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, b"x").unwrap();
    assert!(clear_art_dir(&file).is_err());
    assert!(file.exists());
}

// ---- The runtime ----------------------------------------------------------

fn setup(
    scratch: &Scratch,
    roots: &[&str],
    cache: ScanCache,
    scanner: Arc<dyn Scanner>,
) -> (LibrarySetup, Arc<Indexes>) {
    let indexes = Indexes::new();
    let setup = LibrarySetup {
        roots: LibraryRoots {
            schema: 1,
            roots: roots.iter().map(|root| (*root).to_owned()).collect(),
        },
        roots_store: Box::new(roots_backend(scratch.0.join("library.json"))),
        cache,
        data_dir: scratch.0.clone(),
        art_dir: scratch.art_dir(),
        indexes: Arc::clone(&indexes),
        scanner,
        scan_options: ScanOptions::default(),
        engine: Box::new(|_| Box::new(FakePlaybackEngine::new(FakeScript::default()))),
    };
    (setup, indexes)
}

fn saved_roots(scratch: &Scratch) -> Vec<String> {
    load_roots(&roots_backend(scratch.0.join("library.json")))
        .0
        .roots
}

#[test]
fn start_up_installs_the_cached_library_then_rescans_the_saved_folders() {
    let scratch = Scratch::new("startup");
    let first = real_scan(&scratch.art_dir());
    let songs = first.library.songs.len();
    let song_paths = first.paths.len();
    let art = first.art.len();
    let root = fixtures_good().to_str().unwrap().to_owned();

    let (scanner, started) = FakeScanner::new(vec![], ScanOutput::default());
    let (setup, indexes) = setup(&scratch, &[&root], first.cache.clone(), scanner.clone());
    let (tx, events) = mpsc::channel();
    let mut runtime = LibraryRuntime::start(setup, move |event| tx.send(event).is_ok()).unwrap();

    // The cached snapshot is live before any scan result arrives.
    let library = runtime
        .take_initial()
        .expect("the cache matches the saved folders");
    assert_eq!(library.songs.len(), songs);
    assert_eq!(indexes.song_count(), song_paths);
    assert_eq!(indexes.art_count(), art);
    assert!(runtime.take_initial().is_none(), "only once");

    // And a background rescan starts over the saved folders.
    started.recv_timeout(WAIT).unwrap();
    assert!(matches!(
        events.recv_timeout(WAIT).unwrap(),
        WorkerEvent::Done { .. }
    ));
    assert_eq!(scanner.calls(), vec![vec![PathBuf::from(&root)]]);
}

#[test]
fn no_saved_folders_means_no_scan_and_no_initial_library() {
    let scratch = Scratch::new("noroots");
    let (scanner, _started) = FakeScanner::new(vec![], ScanOutput::default());
    let (setup, indexes) = setup(&scratch, &[], ScanCache::default(), scanner.clone());
    let (tx, events) = mpsc::channel();
    let mut runtime = LibraryRuntime::start(setup, move |event| tx.send(event).is_ok()).unwrap();
    assert!(runtime.take_initial().is_none());
    assert_eq!(indexes.song_count(), 0);
    no_more(&events);
    assert!(scanner.calls().is_empty());
}

#[test]
fn adding_and_removing_folders_saves_the_list_and_rescans() {
    let scratch = Scratch::new("roots");
    let (scanner, started) = FakeScanner::new(vec![], ScanOutput::default());
    let (setup, _indexes) = setup(&scratch, &[], ScanCache::default(), scanner.clone());
    let (tx, _events) = mpsc::channel();
    let mut runtime = LibraryRuntime::start(setup, move |event| tx.send(event).is_ok()).unwrap();

    assert_eq!(runtime.add_root("C:\\Music".into()), RootsOutcome::Saved);
    assert_eq!(saved_roots(&scratch), ["C:\\Music"]);
    started.recv_timeout(WAIT).unwrap();

    // A repeat changes nothing and does not rescan.
    assert_eq!(
        runtime.add_root("C:\\Music".into()),
        RootsOutcome::Unchanged
    );
    assert_eq!(runtime.add_root("D:\\More".into()), RootsOutcome::Saved);
    assert_eq!(saved_roots(&scratch), ["C:\\Music", "D:\\More"]);

    assert_eq!(runtime.remove_root(5), RootsOutcome::Unchanged);
    assert_eq!(runtime.remove_root(0), RootsOutcome::Saved);
    assert_eq!(runtime.roots(), ["D:\\More"]);
    assert_eq!(saved_roots(&scratch), ["D:\\More"]);
    assert_eq!(runtime.remove_root(0), RootsOutcome::Saved);
    assert!(saved_roots(&scratch).is_empty());
}

#[test]
fn the_folder_list_stops_at_sixteen() {
    let scratch = Scratch::new("cap");
    let (scanner, _started) = FakeScanner::new(vec![], ScanOutput::default());
    let (setup, _indexes) = setup(&scratch, &[], ScanCache::default(), scanner);
    let (tx, _events) = mpsc::channel();
    let mut runtime = LibraryRuntime::start(setup, move |event| tx.send(event).is_ok()).unwrap();
    for n in 0..16 {
        assert_eq!(
            runtime.add_root(format!("C:\\Music{n}")),
            RootsOutcome::Saved
        );
    }
    assert_eq!(
        runtime.add_root("C:\\One more".into()),
        RootsOutcome::Unchanged
    );
    assert_eq!(runtime.roots().len(), 16);
    assert_eq!(saved_roots(&scratch).len(), 16);
}

#[test]
fn a_failed_write_still_applies_the_list_for_this_run() {
    let scratch = Scratch::new("savefail");
    // `library.json` is a folder, so the atomic write cannot replace it.
    fs::create_dir_all(scratch.0.join("library.json")).unwrap();
    let (scanner, started) = FakeScanner::new(vec![], ScanOutput::default());
    let (setup, _indexes) = setup(&scratch, &[], ScanCache::default(), scanner.clone());
    let (tx, _events) = mpsc::channel();
    let mut runtime = LibraryRuntime::start(setup, move |event| tx.send(event).is_ok()).unwrap();

    assert_eq!(
        runtime.add_root("C:\\Music".into()),
        RootsOutcome::SaveFailed
    );
    assert_eq!(runtime.roots(), ["C:\\Music"]);
    started.recv_timeout(WAIT).unwrap();
    assert_eq!(scanner.calls(), vec![vec![PathBuf::from("C:\\Music")]]);
}

#[test]
fn a_finished_scan_swaps_the_indexes_and_a_cancelled_one_does_not() {
    let scratch = Scratch::new("finish");
    let (scanner, _started) = FakeScanner::new(vec![], ScanOutput::default());
    let (setup, indexes) = setup(&scratch, &[], ScanCache::default(), scanner);
    let (tx, _events) = mpsc::channel();
    let mut runtime = LibraryRuntime::start(setup, move |event| tx.send(event).is_ok()).unwrap();

    let mut cancelled = real_scan(&scratch.art_dir());
    let songs = cancelled.library.songs.len();
    let full = cancelled.clone();
    cancelled.cancelled = true;
    assert!(matches!(
        runtime.finish_scan(cancelled),
        ScanResult::Cancelled
    ));
    assert_eq!(indexes.song_count(), 0, "the previous library stays");

    match runtime.finish_scan(full) {
        ScanResult::Ready { library, .. } => assert_eq!(library.songs.len(), songs),
        ScanResult::Cancelled => panic!("a complete scan is applied"),
    }
    assert!(indexes.song_count() > 0);
}

#[test]
fn clearing_the_art_cache_empties_the_table_deletes_files_and_rescans() {
    let scratch = Scratch::new("clearruntime");
    let first = real_scan(&scratch.art_dir());
    let root = fixtures_good().to_str().unwrap().to_owned();
    let (scanner, started) = FakeScanner::new(vec![], ScanOutput::default());
    let (setup, indexes) = setup(&scratch, &[&root], first.cache, scanner.clone());
    let (tx, _events) = mpsc::channel();
    let mut runtime = LibraryRuntime::start(setup, move |event| tx.send(event).is_ok()).unwrap();
    started.recv_timeout(WAIT).unwrap();
    assert!(indexes.art_count() > 0);
    fs::write(scratch.0.join("prefs.json"), b"{}").unwrap();

    runtime.clear_art().unwrap();
    assert_eq!(indexes.art_count(), 0);
    assert_eq!(fs::read_dir(scratch.art_dir()).unwrap().count(), 0);
    assert!(scratch.0.join("prefs.json").exists());
    started.recv_timeout(WAIT).unwrap();
    assert_eq!(scanner.calls().len(), 2, "a rescan rebuilds the art");
}

// ---- On the core thread ---------------------------------------------------

fn start_core(
    scratch: &Scratch,
    roots: &[&str],
    cache: ScanCache,
    scanner: Arc<dyn Scanner>,
) -> (
    CoreHandle,
    thread::JoinHandle<()>,
    mpsc::Receiver<CoreEvent>,
    Arc<Indexes>,
) {
    let (library, indexes) = setup(scratch, roots, cache, scanner);
    let (events_tx, events) = mpsc::channel();
    let (core, worker) = CoreHandle::spawn_with_library(
        HostMode::Demo,
        Preferences::default(),
        Box::new(MemoryPrefsBackend::default()),
        Some(library),
        move |event| events_tx.send(event).is_ok(),
        |_| {},
    )
    .unwrap();
    (core, worker, events, indexes)
}

/// The next folder-picker request, skipping deliveries.
fn next_pick(events: &mpsc::Receiver<CoreEvent>) -> Vec<String> {
    loop {
        if let CoreEvent::PickFolder { roots } = events.recv_timeout(WAIT).unwrap() {
            return roots;
        }
    }
}

/// The first settings snapshot, from here on, that `wanted` accepts.
fn wait_settings(
    events: &mpsc::Receiver<CoreEvent>,
    wanted: impl Fn(&banana_ipc::SettingsSnapshot) -> bool,
) -> banana_ipc::SettingsSnapshot {
    loop {
        if let CoreEvent::Deliver(messages) = events.recv_timeout(WAIT).unwrap() {
            for message in messages {
                if let Outbound::Settings(settings) = message
                    && wanted(&settings)
                {
                    return settings;
                }
            }
        }
    }
}

fn count_picks(events: &mpsc::Receiver<CoreEvent>, window: Duration) -> usize {
    let deadline = Instant::now() + window;
    let mut picks = 0;
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        match events.recv_timeout(left) {
            Ok(CoreEvent::PickFolder { .. }) => picks += 1,
            Ok(_) => {}
            Err(_) => break,
        }
    }
    picks
}

fn ui_frame(op: &str, payload: Value) -> CoreMsg {
    let body =
        serde_json::to_vec(&json!({"v": 1, "id": 9, "sender": "ui", "op": op, "payload": payload}))
            .unwrap();
    let mut frame = u32::try_from(body.len()).unwrap().to_le_bytes().to_vec();
    frame.extend_from_slice(&body);
    CoreMsg::Frame(banana_ipc::Sender::Ui, frame)
}

#[test]
fn the_core_thread_runs_the_folder_lifecycle() {
    let scratch = Scratch::new("core");
    let out = real_scan(&scratch.art_dir());
    let expected_songs = out.paths.len();
    let expected_skipped = out.skipped;
    let (scanner, _started) = FakeScanner::new(vec![], out);
    let (core, worker, events, indexes) =
        start_core(&scratch, &[], ScanCache::default(), scanner.clone());

    // No saved folders: the host starts in Demo and the page asks for the picker.
    core.send(CoreMsg::Library(LibraryRequest::PickFolder))
        .unwrap();
    assert!(next_pick(&events).is_empty());
    core.send(CoreMsg::PickerClosed).unwrap();

    // The main thread validated a pick: the host switches to Local, shows the
    // scan, and the finished scan fills the indexes and publishes Idle.
    let root = fixtures_good().to_str().unwrap().to_owned();
    core.send(CoreMsg::RootAdded(root.clone())).unwrap();
    let scanning = wait_settings(&events, |settings| {
        settings.mode == LibMode::Local && settings.folders.len() == 1
    });
    assert_eq!(scanning.folders[0].as_str(), root);
    let idle = wait_settings(
        &events,
        |settings| matches!(settings.scan, ScanStatus::Idle { songs, .. } if songs > 0),
    );
    assert_eq!(
        idle.scan,
        ScanStatus::Idle {
            songs: u32::try_from(expected_songs).unwrap(),
            skipped: expected_skipped
        }
    );
    assert_eq!(indexes.song_count(), expected_songs);
    assert!(indexes.art_count() > 0);
    assert_eq!(saved_roots(&scratch), std::slice::from_ref(&root));
    assert!(scratch.0.join("library-cache.json").is_file());

    // The picker now sees the saved list.
    core.send(CoreMsg::Library(LibraryRequest::PickFolder))
        .unwrap();
    assert_eq!(next_pick(&events), [root]);
    core.send(CoreMsg::PickerClosed).unwrap();

    // Clear the art cache: files and table go, a rescan refills them.
    core.send(CoreMsg::Library(LibraryRequest::ClearArtCache))
        .unwrap();
    wait_until(|| scanner.calls().len() >= 2);
    wait_until(|| indexes.art_count() > 0);

    // Remove the last folder: the list is saved empty and the host returns to Demo.
    core.send(CoreMsg::Library(LibraryRequest::RemoveFolder(0)))
        .unwrap();
    let demo = wait_settings(&events, |settings| settings.mode == LibMode::Demo);
    assert!(demo.folders.is_empty());
    wait_until(|| saved_roots(&scratch).is_empty());

    core.shutdown().unwrap();
    worker.join().unwrap();
}

#[test]
fn page_requests_reach_the_shell_and_repeats_are_dropped() {
    let scratch = Scratch::new("pagerequests");
    let root = fixtures_good().to_str().unwrap().to_owned();
    let (scanner, started) = FakeScanner::new(vec![], ScanOutput::default());
    let (core, worker, events, _indexes) =
        start_core(&scratch, &[&root], ScanCache::default(), scanner.clone());
    started.recv_timeout(WAIT).unwrap(); // the start-up rescan

    // Saved folders start the host in Local mode with a scan showing.
    let settings = wait_settings(&events, |_| true);
    assert_eq!(settings.mode, LibMode::Local);

    // addFolder asks for the picker once, however often the page asks.
    for _ in 0..3 {
        core.send(ui_frame("addFolder", json!({}))).unwrap();
    }
    assert_eq!(next_pick(&events), std::slice::from_ref(&root));
    assert_eq!(count_picks(&events, Duration::from_millis(300)), 0);
    // After the dialog closes the next request is served.
    core.send(CoreMsg::PickerClosed).unwrap();
    core.send(ui_frame("addFolder", json!({}))).unwrap();
    assert_eq!(next_pick(&events), [root]);
    core.send(CoreMsg::PickerClosed).unwrap();

    // Two rescans in a burst start one scan.
    core.send(ui_frame("rescan", json!({}))).unwrap();
    core.send(ui_frame("rescan", json!({}))).unwrap();
    started.recv_timeout(WAIT).unwrap();
    assert!(started.recv_timeout(Duration::from_millis(300)).is_err());
    assert_eq!(scanner.calls().len(), 2);

    // Two cache clears in a burst start one scan as well.
    core.send(ui_frame("clearArtCache", json!({}))).unwrap();
    core.send(ui_frame("clearArtCache", json!({}))).unwrap();
    started.recv_timeout(WAIT).unwrap();
    assert!(started.recv_timeout(Duration::from_millis(300)).is_err());
    assert_eq!(scanner.calls().len(), 3);

    // An index that is not in the list is refused by the host and changes nothing.
    core.send(ui_frame("removeFolder", json!({"index": 5})))
        .unwrap();
    loop {
        match events.recv_timeout(WAIT).unwrap() {
            CoreEvent::Deliver(messages)
                if messages.iter().any(|message| {
                    matches!(
                        message,
                        Outbound::Error {
                            code: banana_ipc::IpcError::Bounds
                        }
                    )
                }) =>
            {
                break;
            }
            _ => {}
        }
    }
    assert_eq!(saved_roots(&scratch).len(), 0, "nothing was ever saved");

    core.shutdown().unwrap();
    worker.join().unwrap();
}

#[test]
fn without_a_library_the_new_messages_do_nothing() {
    let (events_tx, events) = mpsc::channel();
    let (core, worker) = CoreHandle::spawn(
        HostMode::Demo,
        move |event| events_tx.send(event).is_ok(),
        |_| {},
    )
    .unwrap();
    core.send(CoreMsg::RootAdded("C:\\Music".into())).unwrap();
    core.send(CoreMsg::Library(LibraryRequest::PickFolder))
        .unwrap();
    core.send(CoreMsg::Library(LibraryRequest::ClearArtCache))
        .unwrap();
    core.send(CoreMsg::PickerClosed).unwrap();
    assert!(events.recv_timeout(Duration::from_millis(400)).is_err());
    core.shutdown().unwrap();
    worker.join().unwrap();
}

fn wait_until(mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !condition() {
        assert!(Instant::now() < deadline, "timed out");
        thread::sleep(Duration::from_millis(5));
    }
}

// ---- The artwork choice ---------------------------------------------------

#[test]
fn the_runtime_starts_every_scan_with_the_artwork_choice_it_was_given() {
    let scratch = Scratch::new("artchoice");
    let root = fixtures_good().to_str().unwrap().to_owned();
    let (scanner, started) = FakeScanner::new(vec![], ScanOutput::default());
    let (mut setup, _indexes) = setup(&scratch, &[&root], ScanCache::default(), scanner.clone());
    setup.scan_options = ScanOptions {
        prefer_embedded: false,
    };
    let (tx, events) = mpsc::channel();
    let runtime = LibraryRuntime::start(setup, move |event| tx.send(event).is_ok()).unwrap();
    started.recv_timeout(WAIT).unwrap();
    assert!(matches!(
        events.recv_timeout(WAIT).unwrap(),
        WorkerEvent::Done { .. }
    ));
    let mut runtime = runtime;
    runtime.rescan();
    started.recv_timeout(WAIT).unwrap();
    runtime.set_scan_options(ScanOptions {
        prefer_embedded: true,
    });
    assert_eq!(
        scanner.options().len(),
        2,
        "setting the choice starts no scan by itself"
    );
    runtime.rescan();
    started.recv_timeout(WAIT).unwrap();
    assert_eq!(
        scanner
            .options()
            .iter()
            .map(|options| options.prefer_embedded)
            .collect::<Vec<_>>(),
        [false, false, true]
    );
}

#[test]
fn changing_the_artwork_choice_in_the_page_scans_again_with_the_new_choice_even_in_a_burst() {
    let scratch = Scratch::new("artcore");
    let root = fixtures_good().to_str().unwrap().to_owned();
    let (scanner, started) = FakeScanner::new(vec![], ScanOutput::default());
    let (core, worker, events, _indexes) =
        start_core(&scratch, &[&root], ScanCache::default(), scanner.clone());
    started.recv_timeout(WAIT).unwrap(); // the start-up scan: the cover inside the file first
    let settings = wait_settings(&events, |_| true);
    assert!(settings.prefer_embedded);
    let choice = |value: bool| {
        ui_frame(
            "setSetting",
            json!({"key": "preferEmbedded", "value": value}),
        )
    };
    // Off, then straight back on: both changes scan, because a scan must never use an older choice than the page shows.
    core.send(choice(false)).unwrap();
    started.recv_timeout(WAIT).unwrap();
    core.send(choice(true)).unwrap();
    started.recv_timeout(WAIT).unwrap();
    assert_eq!(
        scanner
            .options()
            .iter()
            .map(|options| options.prefer_embedded)
            .collect::<Vec<_>>(),
        [true, false, true]
    );
    // The same value again changes nothing and scans nothing.
    core.send(choice(true)).unwrap();
    assert!(started.recv_timeout(Duration::from_millis(300)).is_err());
    core.shutdown().unwrap();
    worker.join().unwrap();
}

// ---- The request gate -----------------------------------------------------

#[test]
fn an_artwork_rescan_is_never_dropped_as_a_repeat() {
    let start = Instant::now();
    let mut gate = RequestGate::default();
    assert!(gate.admit(LibraryRequest::Rescan, start));
    assert!(gate.admit(LibraryRequest::RescanArtwork, start));
    assert!(gate.admit(LibraryRequest::RescanArtwork, start));
    // It does not arm the debounce for the page's own Rescan button either.
    let mut gate = RequestGate::default();
    assert!(gate.admit(LibraryRequest::RescanArtwork, start));
    assert!(gate.admit(LibraryRequest::Rescan, start));
}

#[test]
fn the_gate_lets_one_dialog_through_until_it_closes() {
    let now = Instant::now();
    let mut gate = RequestGate::default();
    assert!(gate.admit(LibraryRequest::PickFolder, now));
    assert!(!gate.admit(LibraryRequest::PickFolder, now));
    assert!(!gate.admit(LibraryRequest::PickFolder, now + Duration::from_secs(60)));
    gate.picker_closed();
    assert!(gate.admit(LibraryRequest::PickFolder, now));
}

#[test]
fn the_gate_debounces_rescans_and_cache_clears() {
    let start = Instant::now();
    let mut gate = RequestGate::default();
    assert_eq!(SCAN_REQUEST_DEBOUNCE, Duration::from_secs(1));
    assert!(gate.admit(LibraryRequest::Rescan, start));
    assert!(!gate.admit(LibraryRequest::Rescan, start));
    assert!(!gate.admit(LibraryRequest::Rescan, start + Duration::from_millis(999)));
    assert!(gate.admit(LibraryRequest::Rescan, start + SCAN_REQUEST_DEBOUNCE));

    let mut gate = RequestGate::default();
    assert!(gate.admit(LibraryRequest::ClearArtCache, start));
    assert!(!gate.admit(
        LibraryRequest::ClearArtCache,
        start + Duration::from_millis(500)
    ));
    // A clear also rescans, so a rescan right behind it is a repeat.
    assert!(!gate.admit(LibraryRequest::Rescan, start + Duration::from_millis(500)));
    assert!(gate.admit(LibraryRequest::ClearArtCache, start + SCAN_REQUEST_DEBOUNCE));

    // A clear straight after a plain rescan is still served.
    let mut gate = RequestGate::default();
    assert!(gate.admit(LibraryRequest::Rescan, start));
    assert!(gate.admit(LibraryRequest::ClearArtCache, start));
    // Removing a folder is never dropped.
    assert!(gate.admit(LibraryRequest::RemoveFolder(0), start));
    assert!(gate.admit(LibraryRequest::RemoveFolder(0), start));
}

// ---- The host adapter -----------------------------------------------------

fn engine() -> Box<dyn banana_playback::PlaybackEngine + Send> {
    Box::new(FakePlaybackEngine::new(FakeScript::default()))
}

fn settings_in(messages: &[Outbound]) -> Vec<&banana_ipc::SettingsSnapshot> {
    messages
        .iter()
        .filter_map(|message| match message {
            Outbound::Settings(settings) => Some(settings),
            _ => None,
        })
        .collect()
}

#[test]
fn no_saved_folders_start_in_demo_and_the_first_folder_switches_to_local() {
    let mut router = library_host::build_router(engine(), &[], None);
    assert_eq!(router.mode(), HostMode::Demo);

    let messages = library_host::roots_changed(&mut router, &["C:\\Music".to_owned()]);
    assert_eq!(router.mode(), HostMode::Local);
    assert!(messages.iter().any(|m| matches!(m, Outbound::Snapshot(_))));
    let settings = settings_in(&messages);
    assert_eq!(settings.len(), 1);
    assert_eq!(settings[0].mode, LibMode::Local);
    assert_eq!(settings[0].folders[0].as_str(), "C:\\Music");

    // The last folder removed returns to Demo.
    let messages = library_host::roots_changed(&mut router, &[]);
    assert_eq!(router.mode(), HostMode::Demo);
    assert_eq!(settings_in(&messages)[0].mode, LibMode::Demo);
    assert!(settings_in(&messages)[0].folders.is_empty());
}

#[test]
fn saved_folders_start_in_local_with_a_scan_showing() {
    let scratch = Scratch::new("hostlocal");
    let out = real_scan(&scratch.art_dir());
    let roots = ["C:\\Music".to_owned()];
    let router = library_host::build_router(engine(), &roots, Some(out.library));
    assert_eq!(router.mode(), HostMode::Local);
    let settings = router.settings_snapshot();
    assert_eq!(settings.mode, LibMode::Local);
    assert_eq!(settings.folders[0].as_str(), "C:\\Music");
    assert_eq!(settings.scan, ScanStatus::Scanning { found: 0 });

    // Saved folders and no cache: Local over an empty library until the scan ends.
    let router = library_host::build_router(engine(), &roots, None);
    assert_eq!(router.mode(), HostMode::Local);
}

#[test]
fn a_finished_scan_installs_the_library_then_publishes_idle() {
    let scratch = Scratch::new("hostscan");
    let out = real_scan(&scratch.art_dir());
    let songs = u32::try_from(out.library.songs.len()).unwrap();
    let skipped = Skipped {
        unsupported: 2,
        unreadable: 1,
        over_cap: 0,
    };
    let mut router = library_host::build_router(engine(), &["C:\\Music".to_owned()], None);

    let messages = library_host::scan_done(&mut router, out.library, skipped);
    let settings = settings_in(&messages);
    assert_eq!(settings.len(), 1);
    assert_eq!(settings[0].scan, ScanStatus::Idle { songs, skipped });

    // The page pulling on Idle reads the new library.
    let pulled = router.relay(Inbound::RequestLibrary);
    match pulled.first() {
        Some(Outbound::LibraryBegin { demo, counts, .. }) => {
            assert!(!demo);
            assert_eq!(counts.songs, songs);
        }
        other => panic!("expected the library to begin, got {other:?}"),
    }
}

#[test]
fn progress_idle_and_failure_publish_the_scan_status() {
    let mut router = library_host::build_router(engine(), &["C:\\Music".to_owned()], None);
    let status = |messages: &[Outbound]| settings_in(messages)[0].scan;
    assert_eq!(
        status(&library_host::scan_progress(&mut router, 1_234)),
        ScanStatus::Scanning { found: 1_234 }
    );
    assert_eq!(
        status(&library_host::scan_failed(&mut router)),
        ScanStatus::Failed
    );
    let skipped = Skipped {
        unsupported: 0,
        unreadable: 3,
        over_cap: 0,
    };
    assert_eq!(
        status(&library_host::scan_idle(&mut router, 7, skipped)),
        ScanStatus::Idle { songs: 7, skipped }
    );
}

#[test]
fn shell_requests_become_library_requests_in_order() {
    assert_eq!(
        LibraryRequest::from(ShellRequest::PickFolder),
        LibraryRequest::PickFolder
    );
    assert_eq!(
        LibraryRequest::from(ShellRequest::RemoveRoot(3)),
        LibraryRequest::RemoveFolder(3)
    );
    assert_eq!(
        LibraryRequest::from(ShellRequest::Rescan),
        LibraryRequest::Rescan
    );
    assert_eq!(
        LibraryRequest::from(ShellRequest::ClearArtCache),
        LibraryRequest::ClearArtCache
    );

    let mut router: Router = library_host::build_router(engine(), &["C:\\Music".to_owned()], None);
    let _ = router.relay(Inbound::AddFolder);
    let _ = router.relay(Inbound::RemoveFolder { index: 0 });
    let _ = router.relay(Inbound::Rescan);
    let _ = router.relay(Inbound::ClearArtCache);
    assert_eq!(
        library_host::take_requests(&mut router),
        [
            LibraryRequest::PickFolder,
            LibraryRequest::RemoveFolder(0),
            LibraryRequest::Rescan,
            LibraryRequest::ClearArtCache,
        ]
    );
    // Taken once.
    assert!(library_host::take_requests(&mut router).is_empty());
}

// ---- The test picker ------------------------------------------------------

#[test]
fn the_test_picker_override_needs_a_cdp_test_build_and_an_absolute_path() {
    let absolute = std::env::temp_dir();
    let value = absolute.as_os_str();
    assert_eq!(test_pick_folder(Some(value), true), Some(absolute.clone()));
    assert_eq!(test_pick_folder(Some(value), false), None);
    assert_eq!(test_pick_folder(Some(OsStr::new("Music")), true), None);
    assert_eq!(test_pick_folder(Some(OsStr::new("")), true), None);
    assert_eq!(test_pick_folder(None, true), None);
}

// ---- The Apple side on the core thread ------------------------------------

/// Stands in for the Apple worker: says whether the helper starts, reports a status at once, records the requests.
struct FakeApple {
    local: bool,
    requests: mpsc::Sender<Vec<banana_host::AppleRequest>>,
}

impl crate::core_thread::AppleSide for FakeApple {
    fn wants_local(&self) -> bool {
        self.local
    }

    fn send(&mut self, requests: Vec<banana_host::AppleRequest>) {
        let _ = self.requests.send(requests);
    }
}

fn start_core_with_apple(
    scratch: &Scratch,
    local: bool,
) -> (
    CoreHandle,
    thread::JoinHandle<()>,
    mpsc::Receiver<CoreEvent>,
    mpsc::Receiver<Vec<banana_host::AppleRequest>>,
) {
    start_core_with_apple_prefs(scratch, local, Preferences::default())
}

fn start_core_with_apple_prefs(
    scratch: &Scratch,
    local: bool,
    prefs: Preferences,
) -> (
    CoreHandle,
    thread::JoinHandle<()>,
    mpsc::Receiver<CoreEvent>,
    mpsc::Receiver<Vec<banana_host::AppleRequest>>,
) {
    let out = real_scan(&scratch.art_dir());
    let (scanner, _started) = FakeScanner::new(vec![], out);
    let (library, _) = setup(scratch, &[], ScanCache::default(), scanner);
    let (events_tx, events) = mpsc::channel();
    let (requests_tx, requests) = mpsc::channel();
    let start: crate::core_thread::AppleStart = Box::new(move |core: mpsc::Sender<CoreMsg>| {
        let _ = core.send(CoreMsg::Apple(banana_host::AppleEvent::Status {
            state: banana_ipc::AppleState::Connected,
            reason: None,
        }));
        let _ = core.send(CoreMsg::AppleLog("apple-helper: a local line".into()));
        Box::new(FakeApple {
            local,
            requests: requests_tx,
        }) as Box<dyn crate::core_thread::AppleSide>
    });
    let (core, worker) = CoreHandle::spawn_desktop_with_apple(
        HostMode::Demo,
        prefs,
        Box::new(MemoryPrefsBackend::default()),
        Some(library),
        None,
        Some(start),
        move |event| events_tx.send(event).is_ok(),
        |_| {},
    )
    .unwrap();
    (core, worker, events, requests)
}

#[test]
fn startup_seeds_the_apple_worker_with_the_saved_volume_and_mute() {
    use banana_core::player::PlayerCommand;
    let scratch = Scratch::new("apple-volume");
    let prefs = Preferences {
        volume: 25,
        muted: true,
        ..Preferences::default()
    };
    let (core, worker, _events, requests) = start_core_with_apple_prefs(&scratch, true, prefs);
    let sent = requests.recv_timeout(WAIT).unwrap();
    assert_eq!(
        sent.first(),
        Some(&banana_host::AppleRequest::Player(
            PlayerCommand::SetVolume {
                percent: 25,
                muted: true
            }
        )),
        "the saved level is seeded before any play request: {sent:?}"
    );
    core.shutdown().unwrap();
    worker.join().unwrap();
}

/// Every page message delivered within `window`.
fn delivered(events: &mpsc::Receiver<CoreEvent>, window: Duration) -> Vec<Outbound> {
    let deadline = Instant::now() + window;
    let mut messages = Vec::new();
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        match events.recv_timeout(left) {
            Ok(CoreEvent::Deliver(batch)) => messages.extend(batch),
            Ok(_) => {}
            Err(_) => break,
        }
    }
    messages
}

#[test]
fn with_the_apple_helper_starting_the_app_is_local_without_folders_and_requests_reach_the_worker() {
    let scratch = Scratch::new("apple-local");
    let (core, worker, events, requests) = start_core_with_apple(&scratch, true);
    // Wait for the connected status within WAIT rather than for a fixed window: on a loaded machine the Apple worker
    // can take longer than a few hundred milliseconds to report. Keep listening for a short settle window after the
    // status so a local log line that leaked just behind it is still caught, all within the same bound.
    let deadline = Instant::now() + WAIT;
    let mut messages = Vec::new();
    let mut quiet_until: Option<Instant> = None;
    loop {
        let until = quiet_until.map_or(deadline, |quiet| quiet.min(deadline));
        let Some(left) = until.checked_duration_since(Instant::now()) else {
            break;
        };
        match events.recv_timeout(left) {
            Ok(CoreEvent::Deliver(batch)) => {
                messages.extend(batch);
                if quiet_until.is_none()
                    && messages.iter().any(|m| {
                        matches!(
                            m,
                            Outbound::AppleStatus {
                                state: banana_ipc::AppleState::Connected,
                                ..
                            }
                        )
                    })
                {
                    quiet_until = Some(Instant::now() + Duration::from_millis(200));
                }
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    assert!(
        messages.iter().any(|m| matches!(
            m,
            Outbound::AppleStatus {
                state: banana_ipc::AppleState::Connected,
                ..
            }
        )),
        "the route is on: {messages:?}"
    );
    // The local log line never reaches the page.
    assert!(!format!("{messages:?}").contains("a local line"));
    // The Apple route starts by seeding the saved volume and mute, before any playback request reaches the worker.
    let saved = Preferences::default();
    let seeded = requests.recv_timeout(WAIT).unwrap();
    assert_eq!(
        seeded,
        [banana_host::AppleRequest::Player(
            banana_core::player::PlayerCommand::SetVolume {
                percent: saved.volume,
                muted: saved.muted
            }
        )]
    );
    core.send(ui_frame("appleRetry", json!({}))).unwrap();
    let sent = requests.recv_timeout(WAIT).unwrap();
    assert_eq!(sent, [banana_host::AppleRequest::Retry]);
    core.shutdown().unwrap();
    worker.join().unwrap();
}

#[test]
fn without_the_apple_helper_and_without_folders_the_app_stays_in_demo_with_no_apple_route() {
    let scratch = Scratch::new("apple-demo");
    let (core, worker, events, requests) = start_core_with_apple(&scratch, false);
    let messages = delivered(&events, Duration::from_millis(500));
    assert!(
        !messages
            .iter()
            .any(|m| matches!(m, Outbound::AppleStatus { .. })),
        "{messages:?}"
    );
    core.send(ui_frame("appleRetry", json!({}))).unwrap();
    let reply = delivered(&events, Duration::from_millis(300));
    assert!(
        reply.iter().any(|m| matches!(m, Outbound::Error { .. })),
        "refused while the route is off: {reply:?}"
    );
    assert!(requests.try_recv().is_err());
    core.shutdown().unwrap();
    worker.join().unwrap();
}

// ---- The equalizer and loudness choices on the core thread ----------------

use banana_core::sound::{EqPreset, Loudness, Normalization, SoundSettings};
use banana_playback::{EngineError, EngineKind, PlaybackEngine};
use banana_store::{PrefsBackend, load_prefs};

#[derive(Clone, Default)]
struct SoundLog(Arc<Mutex<Vec<SoundSettings>>>);

/// An engine that shapes sound like the native one and writes down what it is told.
struct ShapingEngine(SoundLog);

impl PlaybackEngine for ShapingEngine {
    fn kind(&self) -> EngineKind {
        EngineKind::Native
    }

    fn apply(&mut self, _command: &banana_core::player::PlayerCommand) -> Result<(), EngineError> {
        Ok(())
    }

    fn drain_reports(&mut self) -> Vec<banana_core::player::PlayerReport> {
        Vec::new()
    }

    fn set_sound(&mut self, sound: &SoundSettings) {
        self.0.0.lock().unwrap().push(*sound);
    }

    fn shapes_sound(&self) -> bool {
        true
    }

    fn loudness(&self) -> Loudness {
        Loudness::default()
    }
}

/// One prefs file shared by two runs of the core, like a restart.
#[derive(Clone, Default)]
struct SharedPrefs(Arc<Mutex<Option<Vec<u8>>>>);

impl PrefsBackend for SharedPrefs {
    fn read(&self) -> std::io::Result<Option<Vec<u8>>> {
        Ok(self.0.lock().unwrap().clone())
    }

    fn write_atomic(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        *self.0.lock().unwrap() = Some(bytes.to_vec());
        Ok(())
    }
}

fn start_sound_core(
    scratch: &Scratch,
    prefs: Preferences,
    store: SharedPrefs,
    log: SoundLog,
) -> (
    CoreHandle,
    thread::JoinHandle<()>,
    mpsc::Receiver<CoreEvent>,
) {
    let root = fixtures_good().to_str().unwrap().to_owned();
    let (scanner, _started) = FakeScanner::new(vec![], ScanOutput::default());
    let (mut library, _) = setup(scratch, &[&root], ScanCache::default(), scanner);
    library.engine = Box::new(move |_| Box::new(ShapingEngine(log)));
    let (events_tx, events) = mpsc::channel();
    let (core, worker) = CoreHandle::spawn_with_library(
        HostMode::Demo,
        prefs,
        Box::new(store),
        Some(library),
        move |event| events_tx.send(event).is_ok(),
        |_| {},
    )
    .unwrap();
    (core, worker, events)
}

#[test]
fn the_sound_choices_reach_the_engine_are_saved_and_come_back_after_a_restart() {
    let scratch = Scratch::new("sound-restart");
    let store = SharedPrefs::default();
    let log = SoundLog::default();
    let (core, worker, events) =
        start_sound_core(&scratch, Preferences::default(), store.clone(), log.clone());
    core.send(ui_frame(
        "setSound",
        json!({"eqOn": true, "preset": "jazz", "normalization": "album", "crossfade": true, "crossfadeSecs": 4}),
    ))
    .unwrap();
    let settings = wait_settings(&events, |s| s.sound.eq_on);
    assert!(settings.sound.available);
    assert_eq!(settings.sound.preset, EqPreset::Jazz);
    assert_eq!(settings.sound.normalization, Normalization::Album);
    assert!(settings.sound.crossfade);
    assert_eq!(settings.sound.crossfade_secs, 4);
    core.shutdown().unwrap();
    worker.join().unwrap();

    let chosen = SoundSettings {
        eq_on: true,
        preset: EqPreset::Jazz,
        custom: [0; 10],
        normalization: Normalization::Album,
        crossfade: true,
        crossfade_secs: 4,
    };
    assert_eq!(log.0.lock().unwrap().last().copied(), Some(chosen));
    let (saved, warning) = load_prefs(&store);
    assert_eq!(warning, None);
    assert_eq!(saved.sound, chosen);

    // A new run loads the file, hands it to a new engine and shows it to the page.
    let second_scratch = Scratch::new("sound-restart-2");
    let second_log = SoundLog::default();
    let (core, worker, events) =
        start_sound_core(&second_scratch, saved, store.clone(), second_log.clone());
    core.send(ui_frame("requestSettings", json!({}))).unwrap();
    let settings = wait_settings(&events, |s| s.sound.available);
    assert_eq!(settings.sound.preset, EqPreset::Jazz);
    assert_eq!(settings.sound.normalization, Normalization::Album);
    assert!(settings.sound.eq_on);
    core.shutdown().unwrap();
    worker.join().unwrap();
    assert_eq!(second_log.0.lock().unwrap().last().copied(), Some(chosen));
}

#[test]
fn the_demo_refuses_the_sound_choices_and_saves_nothing() {
    let (core, worker, events, _indexes) = {
        let scratch = Scratch::new("sound-demo");
        let (scanner, _started) = FakeScanner::new(vec![], ScanOutput::default());
        start_core(&scratch, &[], ScanCache::default(), scanner)
    };
    core.send(ui_frame("setSound", json!({"eqOn": true})))
        .unwrap();
    let settings = wait_settings(&events, |_| true);
    assert!(!settings.sound.available);
    assert!(!settings.sound.eq_on);
    core.shutdown().unwrap();
    worker.join().unwrap();
}
