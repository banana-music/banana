//! What Banana's window does for the add-ons, with the real core and a window and pages that only the test sees.

use super::*;
use crate::{
    addons::{AddonProcess, Launched, Launcher},
    config::INITIAL_URL,
    core_thread::{AppleSide, AppleStart, CoreEvent},
    library_worker::{ART_DIR_NAME, DiskScanner, Indexes, LibrarySetup, SavedCache},
};
use banana_addon::{Discovered, MANIFEST_FILE};
use banana_core::player::{PlayerCommand, PlayerReport};
use banana_host::{AppleRequest, HostMode};
use banana_ipc::Sender;
use banana_library::{ScanCache, ScanOptions};
use banana_playback::{EngineError, EngineKind, FakePlaybackEngine, FakeScript, PlaybackEngine};
use banana_store::{LibraryRoots, MemoryPrefsBackend, Preferences, PrefsBackend};
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
};

/// How long a test waits for another thread, which can be slow on a busy Mac.
const PATIENCE: Duration = Duration::from_secs(60);

struct FakePage;

impl Page for FakePage {
    fn run(&self, _: &str) {}
    fn ask(&self, _: &str, _: impl Fn(String) + Send + 'static) {}
    fn address(&self) -> Option<String> {
        Some(INITIAL_URL.to_owned())
    }
    fn show(&self, _: bool) {}
    fn focus_here(&self) {}
    fn paint(&self, _: Frame) -> wry::Result<()> {
        Ok(())
    }
}

/// What a test sees of the window.
#[derive(Default)]
struct Screen {
    shown: Cell<bool>,
    /// The number of the page that was made last.
    page: Cell<u64>,
    links: RefCell<Vec<String>>,
    sign_ins: RefCell<Vec<String>>,
    /// When the window went at the end of Banana.
    left: Cell<Option<Instant>>,
}

/// The one window of these tests.
#[derive(PartialEq)]
struct Main;

impl From<WindowId> for Main {
    fn from(_: WindowId) -> Self {
        Self
    }
}

impl Window for Rc<Screen> {
    type Page = FakePage;
    type Id = Main;

    fn id(&self) -> Main {
        Main
    }
    fn mini_id(&self) -> Option<Main> {
        None
    }
    fn is_mini(&self) -> bool {
        false
    }
    fn apply(&mut self, _: &FakePage, mode: WindowMode, _: bool) -> Result<(), &'static str> {
        assert!(!mode.mini, "no test asks for the mini player");
        Ok(())
    }
    fn remember_place(&mut self) {}
    fn make_page(&self, generation: u64, _: bool, _: Frame) -> wry::Result<FakePage> {
        self.page.set(generation);
        Ok(FakePage)
    }
    fn show(&self, shown: bool) {
        self.shown.set(shown);
    }
    fn leave(&self) {
        self.left.set(Some(Instant::now()));
    }
    fn restore(&self) {}
    fn focus(&self) {}
    fn paint(&self, _: Frame) {}
    fn is_minimized(&self) -> bool {
        false
    }
    fn is_focused(&self) -> bool {
        false
    }
    fn is_full_screen(&self) -> bool {
        false
    }
    fn leave_full_screen(&self) {}
    fn is_resizable(&self) -> bool {
        true
    }
    fn set_resizable(&self, _: bool) {}
    fn pick_folder(&self, _: Vec<String>, _: impl Fn() + Send + Sync + 'static) -> FolderPicker {
        unreachable!("no test asks for a folder")
    }
    fn pick_soloist(&self, _: impl Fn() + Send + Sync + 'static) -> FolderPicker {
        unreachable!("no test asks for Soloist")
    }
    fn open_soloist_page(&mut self, _: SoloistPage) -> io::Result<()> {
        unreachable!("no test asks for Soloist")
    }
    fn open_link(&mut self, link: &str) -> io::Result<()> {
        self.links.borrow_mut().push(link.to_owned());
        Ok(())
    }
    fn open_sign_in(&mut self, address: &str) -> io::Result<()> {
        self.sign_ins.borrow_mut().push(address.to_owned());
        Ok(())
    }
    fn open_themes_folder(&mut self) -> io::Result<()> {
        unreachable!("no test asks for the themes")
    }
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let (process, next) = (std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let dir = std::env::temp_dir().join(format!("banana-window-addons-{process}-{next}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A library without folders in `dir`, and `engine` for its files.
fn library_with(dir: &Scratch, engine: impl PlaybackEngine + Send + 'static) -> LibrarySetup {
    LibrarySetup {
        roots: LibraryRoots::default(),
        roots_store: Box::new(MemoryPrefsBackend::default()),
        cache: SavedCache::Read(ScanCache::default()),
        data_dir: dir.0.clone(),
        art_dir: dir.0.join(ART_DIR_NAME),
        indexes: Indexes::new(),
        scanner: Arc::new(DiskScanner),
        scan_options: ScanOptions::default(),
        engine: Box::new(move |_| Box::new(engine)),
    }
}

/// Banana's loop as `mac.rs` runs it.
struct Run {
    life: Lifecycle<Rc<Screen>>,
    screen: Rc<Screen>,
    events: mpsc::Receiver<UserEvent>,
    last_id: u32,
    core: CoreHandle,
    /// Closed once the thread of the core has ended.
    ended: mpsc::Receiver<()>,
    _scratch: Scratch,
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = self.core.shutdown();
        let _ = self.ended.recv();
    }
}

impl Run {
    /// Banana after its first turn, with a page that is still loading.
    fn with(change: impl FnOnce(&mut Start<Rc<Screen>>)) -> Self {
        Self::with_engine(FakePlaybackEngine::new(FakeScript::default()), change)
    }

    fn with_engine(
        engine: impl PlaybackEngine + Send + 'static,
        change: impl FnOnce(&mut Start<Rc<Screen>>),
    ) -> Self {
        let scratch = Scratch::new();
        let (sender, events) = mpsc::channel();
        let from_core = sender.clone();
        let (runs, ended) = mpsc::channel::<()>();
        let library = library_with(&scratch, engine);
        let (core, worker) = CoreHandle::spawn_with_library(
            HostMode::Demo,
            Preferences::default(),
            Box::new(MemoryPrefsBackend::default()),
            Some(library),
            move |event| match event {
                CoreEvent::Deliver(messages) => {
                    from_core.send(UserEvent::Deliver(messages)).is_ok()
                }
                _ => true,
            },
            move |_| {
                let _ = &runs;
            },
        )
        .unwrap();
        let screen = Rc::<Screen>::default();
        let diag = DiagLog::new(&scratch.0);
        let mut start = Start {
            window: Rc::clone(&screen),
            frame: Frame::Dark,
            keep_playing_when_closed: true,
            takes_focus: true,
            settings_reset: false,
            folders_reset: false,
            core: core.clone(),
            worker: Some(worker),
            addons: None,
            start_log: StartLog::new(diag.clone()),
            diag,
            late: None,
            send: Arc::new(move |event| {
                let _ = sender.send(event);
            }),
            now_ms: Box::new(|| 0),
        };
        change(&mut start);
        let mut run = Self {
            life: Lifecycle::new(start),
            screen,
            events,
            last_id: 0,
            core,
            ended,
            _scratch: scratch,
        };
        run.life.turn(Event::NewEvents(StartCause::Init));
        run
    }

    fn hear(&mut self, event: UserEvent) {
        self.life.turn(Event::UserEvent(event));
    }

    /// The page in the window loads and listens.
    fn page_comes(&mut self) {
        let generation = self.screen.page.get();
        self.hear(UserEvent::PageListens { generation });
        self.hear(UserEvent::PageLoad {
            generation,
            finished: true,
        });
        self.settle();
    }

    fn send(&mut self, op: &str, payload: Value) {
        self.last_id += 1;
        let message =
            json!({"v": 1, "id": self.last_id, "sender": "ui", "op": op, "payload": payload});
        let body = message.to_string();
        let mut frame = u32::try_from(body.len()).unwrap().to_le_bytes().to_vec();
        frame.extend_from_slice(body.as_bytes());
        self.core.send(CoreMsg::Frame(Sender::Ui, frame)).unwrap();
    }

    /// Runs the loop until the core has answered everything.
    fn settle(&mut self) {
        // What is here already comes first, because the core may hear of it.
        while let Ok(event) = self.events.try_recv() {
            self.hear(event);
        }
        // It works through its messages in order, so the answer to this one is the last.
        self.send("search", json!({"query": "x"}));
        let last = self.last_id;
        loop {
            let event = self.events.recv_timeout(PATIENCE).unwrap();
            let answer = |message: &Outbound| matches!(message, Outbound::SearchResults { query_id, .. } if *query_id == last);
            let done =
                matches!(&event, UserEvent::Deliver(messages) if messages.iter().any(answer));
            self.hear(event);
            if done {
                return;
            }
        }
    }
}

/// The saved choices of the add-ons, which are read when the core starts them.
struct Choices(Arc<AtomicUsize>);

impl PrefsBackend for Choices {
    fn read(&self) -> io::Result<Option<Vec<u8>>> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Ok(None)
    }

    fn write_atomic(&mut self, _: &[u8]) -> io::Result<()> {
        Ok(())
    }
}

struct NoPrograms;

impl Launcher for NoPrograms {
    fn launch(&mut self, _: &Discovered, _: &Path, _: bool) -> io::Result<Launched> {
        unreachable!("no add-on is installed")
    }

    fn remove_sandbox(&mut self, _: &str) -> io::Result<()> {
        unreachable!("no add-on is installed")
    }
}

/// A run whose add-ons count in `read` how often they were started.
fn counted(folder: &Path, read: &Arc<AtomicUsize>) -> Run {
    Run::with(|start| {
        start.addons = Some(Box::new(Addons::with_store(
            folder.join("addons"),
            Box::new(Choices(Arc::clone(read))),
            Box::new(NoPrograms),
            start.core.addon_sink(),
        )));
    })
}

#[test]
fn the_add_ons_start_once_when_the_first_page_is_there_and_listens() {
    let loads = || UserEvent::PageLoad {
        generation: 0,
        finished: true,
    };
    let listens = || UserEvent::PageListens { generation: 0 };
    for signs in [[loads(), listens()], [listens(), loads()]] {
        let (folder, read) = (Scratch::new(), Arc::new(AtomicUsize::new(0)));
        let mut run = counted(&folder.0, &read);
        let mut starts = vec![];
        for sign in signs {
            run.settle();
            starts.push(read.load(Ordering::Relaxed));
            run.hear(sign);
        }
        run.settle();
        starts.push(read.load(Ordering::Relaxed));
        assert_eq!(starts, [0, 0, 1]);

        // The same ones go on when the page dies and another one comes.
        run.hear(UserEvent::PageProcessEnded { generation: 0 });
        run.life.turn(Event::NewEvents(StartCause::Poll));
        assert_eq!(run.screen.page.get(), 1);
        run.page_comes();
        assert_eq!(read.load(Ordering::Relaxed), 1);
    }
}

/// The listener closes the window at once and its page comes later. The music has the add-ons all the same.
#[test]
fn the_add_ons_start_also_when_the_window_closed_before_its_page_came() {
    let (folder, read) = (Scratch::new(), Arc::new(AtomicUsize::new(0)));
    let mut run = counted(&folder.0, &read);
    run.hear(UserEvent::PageLate);
    run.life.window_event(&Main, &WindowEvent::CloseRequested);
    run.settle();
    assert!(!run.screen.shown.get());
    assert_eq!(read.load(Ordering::Relaxed), 0);
    run.page_comes();
    assert!(!run.screen.shown.get());
    assert_eq!(read.load(Ordering::Relaxed), 1);
}

#[test]
fn the_address_of_a_sign_in_goes_its_own_way_to_the_browser() {
    let mut run = Run::with(|_| {});
    let address = "https://sign-in.example.com/pair?code=ABCD-1234";
    run.hear(UserEvent::OpenSignIn(address.to_owned()));
    assert_eq!(*run.screen.sign_ins.borrow(), [address]);
    assert!(run.screen.links.borrow().is_empty());
}

/// An add-on that hears nothing and ends only by force. Its output is open as long as it runs.
struct Deaf(Arc<AtomicBool>);

struct DeafProcess(Option<io::PipeWriter>, Arc<AtomicBool>);

impl Launcher for Deaf {
    fn launch(&mut self, _: &Discovered, _: &Path, _: bool) -> io::Result<Launched> {
        let (stdout, open) = io::pipe()?;
        self.0.store(true, Ordering::Relaxed);
        Ok(Launched {
            stdin: Box::new(io::sink()),
            stdout: Box::new(stdout),
            stderr: Box::new(io::empty()),
            process: Box::new(DeafProcess(Some(open), Arc::clone(&self.0))),
        })
    }

    fn remove_sandbox(&mut self, _: &str) -> io::Result<()> {
        Ok(())
    }
}

impl AddonProcess for DeafProcess {
    fn exited(&mut self) -> bool {
        self.0.is_none()
    }

    fn kill(&mut self) {
        self.0 = None;
        self.1.store(false, Ordering::Relaxed);
    }
}

/// Banana with that add-on turned on, whether the add-on runs, and the folder of it in `dir`.
fn with_a_deaf_add_on(
    dir: &Scratch,
    engine: impl PlaybackEngine + Send + 'static,
) -> (Run, Arc<AtomicBool>, PathBuf) {
    let runs = Arc::new(AtomicBool::new(false));
    let folder = dir.0.join("addons").join("deaf");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("program"), "deaf").unwrap();
    let manifest = json!({
        "schema": 1, "id": "deaf", "name": "Deaf", "version": "0.1.0", "kind": "provider", "disclaimer": "None.",
        "provider": {"source": "deaf", "executable": "program", "capabilities": ["search"]}
    });
    fs::write(folder.join(MANIFEST_FILE), manifest.to_string()).unwrap();
    let mut run = Run::with_engine(engine, |start| {
        start.addons = Some(Box::new(Addons::with_store(
            dir.0.join("addons"),
            Box::new(MemoryPrefsBackend::default()),
            Box::new(Deaf(Arc::clone(&runs))),
            start.core.addon_sink(),
        )));
    });
    run.page_comes();
    run.send("setAddonEnabled", json!({"id": "deaf", "enabled": true}));
    run.settle();
    assert!(runs.load(Ordering::Relaxed) && folder.exists());
    (run, runs, folder)
}

/// Its folder is deleted once its process is gone, and `LoopDestroyed` is the last thing that Banana does.
#[test]
fn an_add_on_uninstalled_just_before_the_end_is_gone_when_banana_is() {
    let dir = Scratch::new();
    let engine = FakePlaybackEngine::new(FakeScript::default());
    let (mut run, _, folder) = with_a_deaf_add_on(&dir, engine);
    run.send("uninstallAddon", json!({"id": "deaf"}));
    run.life.turn(Event::LoopDestroyed);
    assert!(!folder.exists());
}

/// An engine whose output takes long to give back, and whether that is done.
struct SlowOutput(FakePlaybackEngine, Arc<AtomicBool>);

impl PlaybackEngine for SlowOutput {
    fn kind(&self) -> EngineKind {
        self.0.kind()
    }

    fn apply(&mut self, command: &PlayerCommand) -> Result<(), EngineError> {
        self.0.apply(command)
    }

    fn drain_reports(&mut self) -> Vec<PlayerReport> {
        self.0.drain_reports()
    }
}

impl Drop for SlowOutput {
    fn drop(&mut self) {
        // As long as the real engine waits at most (`QUIT_WAIT`).
        thread::sleep(Duration::from_millis(2_500));
        self.1.store(true, Ordering::Release);
    }
}

/// A Mac's output keeps the format of the last song when Banana ends before it is given back. One after the other, a slow
/// output and an add-on that does not end by itself would take longer than Banana waits.
#[test]
fn an_add_on_that_hangs_does_not_keep_the_output_from_being_given_back() {
    let ends = |tell: fn(&mut Run)| {
        let (dir, back) = (Scratch::new(), Arc::new(AtomicBool::new(false)));
        let fake = FakePlaybackEngine::new(FakeScript::default());
        let (mut run, runs, _) = with_a_deaf_add_on(&dir, SlowOutput(fake, Arc::clone(&back)));
        assert!(!back.load(Ordering::Acquire));
        tell(&mut run);
        run.life.turn(Event::LoopDestroyed);
        assert!(back.load(Ordering::Acquire), "the output is given back");
        assert!(!runs.load(Ordering::Relaxed), "the add-on is ended");
    };
    thread::scope(|scope| {
        // Cmd+Q, the Dock and a log out: only the end of the loop comes.
        scope.spawn(|| ends(|_| {}));
        // The menu bar: the core saves and ends by itself.
        scope.spawn(|| {
            ends(|run| {
                run.core.quit().unwrap();
                run.hear(UserEvent::Quit);
            });
        });
        // The window is told to end, and the core hears it from there.
        scope.spawn(|| ends(|run| run.hear(UserEvent::Quit)));
    });
}

/// An engine whose output is given back only once the Apple side is gone, and whether it was gone in time.
struct OutputAfterApple(FakePlaybackEngine, mpsc::Receiver<()>, Arc<AtomicBool>);

impl PlaybackEngine for OutputAfterApple {
    fn kind(&self) -> EngineKind {
        self.0.kind()
    }

    fn apply(&mut self, command: &PlayerCommand) -> Result<(), EngineError> {
        self.0.apply(command)
    }

    fn drain_reports(&mut self) -> Vec<PlayerReport> {
        self.0.drain_reports()
    }
}

impl Drop for OutputAfterApple {
    fn drop(&mut self) {
        let gone = self.1.recv_timeout(PATIENCE) == Err(mpsc::RecvTimeoutError::Disconnected);
        self.2.store(gone, Ordering::Release);
    }
}

/// The Apple side, which tells its helper to end when it is dropped. That closes the channel here.
struct AppleUntilTheEnd(#[expect(dead_code, reason = "only its end counts")] mpsc::Sender<()>);

impl AppleSide for AppleUntilTheEnd {
    fn wants_local(&self) -> bool {
        false
    }

    fn send(&mut self, _: Vec<AppleRequest>) {}
}

/// As on Windows, the helper hears of the end before the output is closed, so a slow output does not use up its time.
#[test]
fn the_apple_side_is_told_to_end_while_the_output_is_given_back() {
    let (dir, told) = (Scratch::new(), Arc::new(AtomicBool::new(false)));
    let (apple, gone) = mpsc::channel();
    let fake = FakePlaybackEngine::new(FakeScript::default());
    let engine = OutputAfterApple(fake, gone, Arc::clone(&told));
    let start: AppleStart =
        Box::new(move |_, _| Box::new(AppleUntilTheEnd(apple)) as Box<dyn AppleSide>);
    let (core, worker) = CoreHandle::spawn_desktop_with_apple(
        HostMode::Demo,
        Preferences::default(),
        Box::new(MemoryPrefsBackend::default()),
        Some(library_with(&dir, engine)),
        None,
        Some(start),
        |_| true,
        |_| {},
    )
    .unwrap();
    core.shutdown().unwrap();
    worker.join().unwrap();
    // Also says that the core waited for the engine.
    assert!(told.load(Ordering::Acquire), "the Apple side is told first");
}

/// Whatever holds the core up: macOS would show Banana as not responding, and only force would end it.
#[test]
fn banana_ends_also_when_its_core_does_not() {
    let (stuck, waits) = mpsc::channel::<()>();
    let mut run = Run::with(|start| {
        start.worker = Some(thread::spawn(move || {
            let _ = waits.recv();
        }));
    });
    run.page_comes();
    let start = Instant::now();
    run.life.turn(Event::LoopDestroyed);
    assert!(start.elapsed() >= CORE_END_LIMIT);
    // Nobody looks at a window that no longer answers for that long.
    let left = run.screen.left.get().unwrap();
    assert!(left - start < CORE_END_LIMIT / 2);
    drop(stuck);
}
