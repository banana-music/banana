//! Banana's window on macOS and the page in it: when the window is shown, what the page is told, when it is asked whether
//! it still runs, and when Banana ends. Neither of the two can open in a unit test, so both are behind a trait here.
//! `mac.rs` has the real ones and passes every event of its loop to [`Lifecycle`].

use crate::{
    addons::Addons,
    bridge::{
        Probe, ProbeAction, SLOW_ANSWER_MS, UnseenPage, WindowMode, guard_delivery_script,
        is_delivery_url,
    },
    core_thread::{CoreHandle, CoreMsg},
    diag_log::DiagLog,
    mac_folder::FolderPicker,
    mac_soundcloud::SoundCloudEvent,
    mac_soundcloud_signin::SignInEvent,
    shell::{EXIT_FATAL, StartupError},
    start_watch::{StartLog, StartWatch},
};
use banana_ipc::{Outbound, SoloistPage, to_ui_script};
use banana_os::{Frame, MediaKey};
use std::{
    fmt,
    io::{self, Write},
    sync::Arc,
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime},
};
use tao::{
    event::{Event, StartCause, WindowEvent},
    event_loop::ControlFlow,
    window::WindowId,
};
use wry::WebView;

/// How often the page is asked whether it still runs, the same as on Windows. SoundCloud's player too, while it plays.
pub(crate) const BEAT_MS: u64 = 2_000;
/// How long the last save may hold up the end of Banana, the same as on Windows.
const LAST_SAVE_LIMIT: Duration = Duration::from_secs(3);
/// How long the core may hold it up after that. An add-on that does not end by itself takes it one or two seconds.
const CORE_END_LIMIT: Duration = Duration::from_secs(3);
/// How long the website and a Mash may take after the save to hear that Banana ends, the same as on Windows.
const LAST_WORD_LIMIT: Duration = Duration::from_secs(2);

#[derive(Debug)]
pub enum UserEvent {
    /// The core's messages for the page.
    Deliver(Vec<Outbound>),
    /// The Banana account's status for its page script, as JSON.
    #[cfg(feature = "accounts")]
    Account(String),
    /// Listen together's status for its panel, as JSON.
    #[cfg(feature = "listen-together")]
    Listen(String),
    PageLoad {
        generation: u64,
        finished: bool,
    },
    /// The page takes the core's messages from here on.
    PageListens {
        generation: u64,
    },
    /// The page answered the watch. `page` is what it says of itself: `visible`, `hidden` (covered, minimized or closed) or
    /// `unknown`.
    ProbeCallback {
        generation: u64,
        page: &'static str,
    },
    /// The process of the page of `generation` is gone.
    PageProcessEnded {
        generation: u64,
    },
    /// The page has not loaded in the time a start may take.
    PageLate,
    /// The page switched its theme; paint the window to match.
    WindowTheme(Frame),
    /// The page went into its mini player or left it, or changed whether that stays above other windows.
    WindowMode(WindowMode),
    /// The page asked for a folder. Carries the saved folders to check the pick against.
    PickFolder(Vec<String>),
    /// The folder dialog closed; the picker has the answer.
    FolderDialogClosed,
    /// The page asked for Soloist's download.
    PickSoloist,
    /// The listener asked for one of Spotify's two pages for Soloist.
    OpenSoloistPage(SoloistPage),
    /// The listener asked for the folder of their own color themes.
    OpenThemesFolder,
    /// A checked page link or the release page of a newer Banana.
    OpenLink(String),
    /// The address where the listener signs in to an add-on. They pressed Open link for it, or it is Last.fm's or Spotify's
    /// own.
    OpenSignIn(String),
    /// For the SoundCloud player, or from it (mac_soundcloud.rs).
    SoundCloud(SoundCloudEvent),
    /// For the sign-in window of SoundCloud, or from it (mac_soundcloud_signin.rs).
    SoundCloudSignIn(SignInEvent),
    /// The keyboard, the headphones or Control Center asked for this.
    MediaKey(MediaKey),
    /// The bar in Control Center was moved to this place in the song, in milliseconds.
    MediaSeek(u32),
    /// Banana was opened again, by a click in the Dock for example.
    Show,
    /// The settings that count outside the page: what closing the window does, and the media keys.
    Settings {
        keep_playing_when_closed: bool,
        media_keys: bool,
    },
    Quit,
}

/// The page, as far as [`Lifecycle`] needs it.
pub trait Page {
    fn run(&self, script: &str);
    /// Runs `question` and passes on what comes of it, as JSON.
    fn ask(&self, question: &str, answer: impl Fn(String) + Send + 'static);
    /// Where the page is. `None` when it cannot say.
    fn address(&self) -> Option<String>;
    fn show(&self, shown: bool);
    /// Puts the keyboard in the page.
    fn focus_here(&self);
    /// Paints what is behind the page.
    fn paint(&self, frame: Frame) -> wry::Result<()>;
}

impl Page for WebView {
    fn run(&self, script: &str) {
        let _ = self.evaluate_script(script);
    }

    fn ask(&self, question: &str, answer: impl Fn(String) + Send + 'static) {
        let _ = self.evaluate_script_with_callback(question, answer);
    }

    fn address(&self) -> Option<String> {
        self.url().ok()
    }

    fn show(&self, shown: bool) {
        let _ = self.set_visible(shown);
    }

    fn focus_here(&self) {
        let _ = self.focus();
    }

    fn paint(&self, frame: Frame) -> wry::Result<()> {
        self.set_background_color(frame.background())
    }
}

/// The window, as far as [`Lifecycle`] needs it, and the one of the mini player. What is shown, restored, focused and asked
/// how it stands is the one that has the page. Only the main window can be in full screen.
pub trait Window {
    type Page: Page;
    /// What tells one window from another. A test has its own, because only tao can make a [`WindowId`].
    type Id: PartialEq + From<WindowId>;

    fn id(&self) -> Self::Id;
    /// The mini player's window, once there is one.
    fn mini_id(&self) -> Option<Self::Id>;
    /// Whether that one has the page.
    fn is_mini(&self) -> bool;
    /// Moves the page to the window that `mode` asks for, and shows that one instead of the other when `shown`. When that
    /// fails, the page stays where it is.
    fn apply(
        &mut self,
        page: &Self::Page,
        mode: WindowMode,
        shown: bool,
    ) -> Result<(), &'static str>;
    /// Banana ends. An open mini player keeps its place for the next start.
    fn remember_place(&mut self);
    /// Makes the page of `generation`. `focused` says whether Banana may come to the front with it.
    fn make_page(&self, generation: u64, focused: bool, frame: Frame) -> wry::Result<Self::Page>;
    fn show(&self, shown: bool);
    /// Takes the window off the screen at the end of Banana, where the loop makes no other turn that would do it.
    fn leave(&self);
    /// Takes the window out of the Dock again.
    fn restore(&self);
    /// Puts the window and Banana in front.
    fn focus(&self);
    fn paint(&self, frame: Frame);
    fn is_minimized(&self) -> bool;
    fn is_focused(&self) -> bool;
    fn is_full_screen(&self) -> bool;
    fn leave_full_screen(&self);
    fn is_resizable(&self) -> bool;
    fn set_resizable(&self, resizable: bool);
    /// Opens the folder dialog. `closed` runs when it has an answer.
    fn pick_folder(
        &self,
        roots: Vec<String>,
        closed: impl Fn() + Send + Sync + 'static,
    ) -> FolderPicker;
    /// Opens the dialog for Soloist's download. `closed` runs when it has an answer.
    fn pick_soloist(&self, closed: impl Fn() + Send + Sync + 'static) -> FolderPicker;
    /// Opens a link in the listener's browser.
    fn open_link(&mut self, link: &str) -> io::Result<()>;
    /// The same for one of Spotify's two pages for Soloist.
    fn open_soloist_page(&mut self, page: SoloistPage) -> io::Result<()>;
    /// The same for the address of a sign-in, which an add-on chose and which is checked in its own way.
    fn open_sign_in(&mut self, address: &str) -> io::Result<()>;
    /// Shows the themes folder in the Finder.
    fn open_themes_folder(&mut self) -> io::Result<()>;
}

/// What the loop does after a turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// It sleeps until something happens.
    Wait,
    /// It sleeps no longer than to this time, in milliseconds from the start.
    WakeAt(u64),
    /// Banana ends with this exit code.
    Exit(u8),
}

impl Next {
    /// The same for tao. `clock` is the start.
    pub fn control_flow(self, clock: Instant) -> ControlFlow {
        match self {
            Self::Wait => ControlFlow::Wait,
            Self::WakeAt(ms) => ControlFlow::WaitUntil(clock + Duration::from_millis(ms)),
            Self::Exit(code) => ControlFlow::ExitWithCode(code.into()),
        }
    }

    /// The same, but it sleeps no longer than to `ms`, when another part of Banana asks for that.
    pub fn no_later_than(self, ms: Option<u64>) -> Self {
        match (self, ms) {
            (Self::Wait, Some(ms)) => Self::WakeAt(ms),
            (Self::WakeAt(first), Some(ms)) => Self::WakeAt(first.min(ms)),
            (next, _) => next,
        }
    }
}

/// What [`Lifecycle`] starts with.
pub struct Start<W> {
    pub window: W,
    /// The theme until the page says its own.
    pub frame: Frame,
    pub keep_playing_when_closed: bool,
    /// Whether Banana comes to the front when it starts and when it is opened again.
    pub takes_focus: bool,
    /// The settings could not be read. The page is told once it listens: what comes before that is lost.
    pub settings_reset: bool,
    /// The same for the list of music folders.
    pub folders_reset: bool,
    pub core: CoreHandle,
    /// The core's thread, which Banana waits for at its end.
    pub worker: Option<JoinHandle<()>>,
    /// The add-ons, for the core. They start once the window has its page and that listens, so nothing waits for them and what
    /// they say reaches the page.
    pub addons: Option<Box<Addons>>,
    pub diag: DiagLog,
    pub start_log: StartLog,
    /// Dropped when the page has loaded. When it is late the window shows without it, so there is something to close.
    pub late: Option<StartWatch>,
    /// Brings an event back in a later turn of the loop, from any thread.
    pub send: Arc<dyn Fn(UserEvent) + Send + Sync>,
    /// The milliseconds since the start.
    pub now_ms: Box<dyn Fn() -> u64>,
}

impl<W> fmt::Debug for Start<W> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Start").finish_non_exhaustive()
    }
}

/// The window, the page in it and what is known of both. It is told everything that happens in the loop and does what
/// that asks for.
pub struct Lifecycle<W: Window> {
    // Dropped before the window it is in. `None` only until a new page is made.
    page: Option<W::Page>,
    window: W,
    place: Place,
    /// The window was asked to leave full screen, and is not out yet.
    leaving: bool,
    /// What the page asked for last. The page moves once the main window is out of full screen.
    mode: WindowMode,
    /// Set while nobody can see the page: its window is closed or minimized.
    unseen: Option<UnseenPage>,
    watch: Watch,
    /// The page's theme, so a page that is made anew starts in the right color.
    frame: Frame,
    /// The page has loaded and is not loading again.
    loaded: bool,
    /// The page takes messages. In WebKit it can have loaded some time before that.
    listens: bool,
    /// A page that has to be made anew waits ([`ProbeAction::Held`]), so the log says so once.
    held: bool,
    /// Not even the first page could be made.
    no_page: bool,
    settings_reset: bool,
    folders_reset: bool,
    /// The open folder dialog.
    dialog: Option<FolderPicker>,
    /// The dialog for Soloist's download. The core asks for each of the two on its own.
    soloist_dialog: Option<FolderPicker>,
    takes_focus: bool,
    keep_playing_when_closed: bool,
    core: CoreHandle,
    worker: Option<JoinHandle<()>>,
    /// The add-ons until the core has them.
    addons: Option<Box<Addons>>,
    diag: DiagLog,
    start_log: StartLog,
    late: Option<StartWatch>,
    send: Arc<dyn Fn(UserEvent) + Send + Sync>,
    now_ms: Box<dyn Fn() -> u64>,
}

impl<W: Window> fmt::Debug for Lifecycle<W> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Lifecycle")
            .field("place", &self.place)
            .field("watch", &self.watch)
            .finish_non_exhaustive()
    }
}

impl<W: Window> Lifecycle<W> {
    pub fn new(start: Start<W>) -> Self {
        Self {
            page: None,
            window: start.window,
            place: Place::default(),
            leaving: false,
            mode: WindowMode::FULL,
            unseen: None,
            watch: Watch::default(),
            frame: start.frame,
            loaded: false,
            listens: false,
            held: false,
            no_page: false,
            settings_reset: start.settings_reset,
            folders_reset: start.folders_reset,
            dialog: None,
            soloist_dialog: None,
            takes_focus: start.takes_focus,
            keep_playing_when_closed: start.keep_playing_when_closed,
            core: start.core,
            worker: start.worker,
            addons: start.addons,
            diag: start.diag,
            start_log: start.start_log,
            late: start.late,
            send: start.send,
            now_ms: start.now_ms,
        }
    }

    /// One turn of the loop.
    pub fn turn(&mut self, event: Event<'_, UserEvent>) -> Next {
        let mut exit = None;
        match event {
            // Not before the loop: macOS lets go of what it borrowed at the end of each turn, and there is none before the
            // first. The first page would then stay for good when a new one takes its place, and a stuck one would keep
            // the processor busy.
            Event::NewEvents(StartCause::Init) => exit = self.make_first_page(),
            Event::NewEvents(_) => exit = self.beat(),
            Event::UserEvent(event) => exit = self.hear(event),
            Event::WindowEvent {
                window_id, event, ..
            } => exit = self.window_event(&window_id.into(), &event),
            Event::Reopen { .. } => self.dock_clicked(),
            #[cfg(feature = "listen-together")]
            Event::Opened { urls } => self.links_opened(&urls),
            // The one place for the last save: this comes once on every way out. With Quit in the menu and in the Dock and
            // at a log out macOS ends the process right after it, and nothing below `run_return` runs.
            Event::LoopDestroyed => {
                // The mini player's place is read while its window is still there.
                self.window.remember_place();
                // It no longer answers. In full screen it stays, because macOS would keep its empty space.
                if !self.leaving
                    && self.place != Place::LeavingFullScreen
                    && !self.window.is_full_screen()
                {
                    self.window.leave();
                }
                let saved = self.core.save_and_stop(LAST_SAVE_LIMIT);
                if !saved {
                    log("the last save did not finish in time");
                }
                let told_until = Instant::now() + LAST_WORD_LIMIT;
                self.core_ends();
                // No wait at all when there was nobody to tell.
                self.core
                    .wait_told(told_until.saturating_duration_since(Instant::now()));
            }
            _ => {}
        }
        match (exit, self.watch.next_ms) {
            (Some(code), _) => Next::Exit(code),
            (None, Some(next_ms)) => Next::WakeAt(next_ms),
            (None, None) => Next::Wait,
        }
    }

    /// Waits until the core has closed the add-ons and deleted one that was just uninstalled, which would be back at the
    /// next start. It is not joined without a limit: whatever holds it up, Banana ends.
    fn core_ends(&mut self) {
        let Some(worker) = self.worker.take() else {
            return;
        };
        let until = Instant::now() + CORE_END_LIMIT;
        while !worker.is_finished() {
            if Instant::now() >= until {
                log("the core thread did not end in time");
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
        if worker.join().is_err() {
            log("the core thread ended with an error");
        }
    }

    /// The end of Banana after the loop, which gave back `status`. `show` tells the listener why, and waits for them.
    pub fn end(self, status: i32, show: impl FnOnce(&str)) -> Result<u8, StartupError> {
        if self.no_page {
            // Not "web view": that one's message is about WebView2.
            return Err(StartupError::Setup("web page"));
        }
        if status == i32::from(EXIT_FATAL) {
            // The message waits, so the empty window goes first.
            self.window.show(false);
            show("Banana stopped because its web view kept failing. Start Banana again.");
        }
        Ok(u8::try_from(status).unwrap_or(1))
    }

    /// The page, for a scripted run, and whether it has loaded.
    #[cfg(feature = "cdp-test")]
    pub fn page(&self) -> Option<(&W::Page, bool)> {
        self.page.as_ref().map(|page| (page, self.loaded))
    }

    /// The window, for what only the loop can do with it.
    pub fn window_mut(&mut self) -> &mut W {
        &mut self.window
    }

    fn make_first_page(&mut self) -> Option<u8> {
        self.start_log.step("web view");
        match self.make_page(self.watch.probe.generation(), self.takes_focus) {
            Ok(()) => {
                self.start_log.step("page");
                self.watch.resume((self.now_ms)(), true);
                None
            }
            Err(error) => {
                log(&format!("web view failed: {error}"));
                self.start_log.failed("web view", "");
                self.no_page = true;
                Some(0)
            }
        }
    }

    /// Makes the page of `generation`, at the start and every time the one before it failed. That one is let go first: two
    /// at once would both write to the core. What it still had to say comes with its own number and no longer counts.
    fn make_page(&mut self, generation: u64, focused: bool) -> wry::Result<()> {
        drop(self.page.take());
        // What waited for that one is not for the new one, which nobody sees either.
        if let Some(unseen) = &mut self.unseen {
            *unseen = UnseenPage::default();
        }
        let page = self.window.make_page(generation, focused, self.frame)?;
        // The keyboard is in the page whenever the window has it. This does not bring Banana to the front.
        page.focus_here();
        self.page = Some(page);
        Ok(())
    }

    /// Asks the page whether it still runs, or makes a new one, when that is due.
    fn beat(&mut self) -> Option<u8> {
        self.follow_full_screen();
        let now_ms = (self.now_ms)();
        if !self.watch.is_due(now_ms) {
            return None;
        }
        // tao does not say when the window is minimized or comes back from there.
        self.follow_window();
        self.watch.probe.in_sight(self.unseen.is_none());
        match self.watch.beat(now_ms, self.place == Place::Hidden) {
            ProbeAction::Send(generation) => {
                self.held = false;
                self.ask_page(generation);
            }
            ProbeAction::Rebuild {
                generation,
                count,
                reason,
            } => {
                self.held = false;
                (self.loaded, self.listens) = (false, false);
                let why = reason.describe();
                self.note(&format!("webview rebuild count={count} {why}"));
                // Without the focus, which may be in another app.
                if let Err(error) = self.make_page(generation, false) {
                    log(&format!("web view failed: {error}"));
                    // No page can be made at all: that is the one failure Banana stops for.
                    self.note(&format!("webview rebuild failed count={count}, exiting"));
                    return Some(EXIT_FATAL);
                }
                self.watch.probe.expect_load(now_ms);
            }
            ProbeAction::Held {
                generation,
                until_ms,
                reason,
            } => {
                // Three came close together. The music plays on, and the next one waits.
                if !self.held {
                    self.held = true;
                    let wait_ms = until_ms.saturating_sub(now_ms);
                    let why = reason.describe();
                    self.note(&format!("webview rebuild held wait_ms={wait_ms} {why}"));
                }
                self.ask_page(generation);
            }
        }
        None
    }

    fn hear(&mut self, event: UserEvent) -> Option<u8> {
        match event {
            UserEvent::Deliver(messages) if self.listens => self.deliver(&messages),
            // One of these two from before the page listens is lost, and its script asks for it again.
            #[cfg(feature = "accounts")]
            UserEvent::Account(status) if self.listens => {
                self.run_in_page(&format!(
                    "window.__bananaAccount && window.__bananaAccount({status})"
                ));
            }
            #[cfg(feature = "listen-together")]
            UserEvent::Listen(status) if self.listens => {
                self.run_in_page(&format!(
                    "window.__bananaListen && window.__bananaListen({status})"
                ));
            }
            UserEvent::PageLoad {
                generation,
                finished,
            } if generation == self.watch.probe.generation() => {
                self.loaded = finished;
                if finished {
                    self.page_loaded(generation);
                } else {
                    // It starts in full, also when the one before it was in its mini player.
                    self.follow_mode(WindowMode::FULL);
                }
            }
            UserEvent::PageListens { generation }
                if generation == self.watch.probe.generation() =>
            {
                self.page_listens();
            }
            UserEvent::ProbeCallback { generation, page } => {
                if let Some(waited_ms) = self.watch.probe.callback(generation, (self.now_ms)())
                    && waited_ms >= SLOW_ANSWER_MS
                {
                    self.note(&format!(
                        "webview slow answer waited_ms={waited_ms} page={page}"
                    ));
                }
            }
            UserEvent::PageProcessEnded { generation } => {
                let current = self.watch.page_ended(generation, (self.now_ms)());
                if current {
                    (self.loaded, self.listens) = (false, false);
                }
                // The same line as on Windows. macOS does not say how the process ended.
                self.note(&format!(
                    "webview process failed kind=render_exited exit_code=none current={current}"
                ));
            }
            UserEvent::PageLate if !self.loaded => {
                if self.place.start_is_over() {
                    self.window.show(true);
                    self.note("webview page late, window shown without it");
                }
            }
            UserEvent::WindowTheme(frame) => self.paint(frame),
            UserEvent::WindowMode(mode) => self.follow_mode(mode),
            // One dialog at a time. The core asks for the next one only after the answer to this one.
            UserEvent::PickFolder(roots) if self.dialog.is_none() => {
                let send = Arc::clone(&self.send);
                let closed = move || send(UserEvent::FolderDialogClosed);
                self.dialog = Some(self.window.pick_folder(roots, closed));
            }
            UserEvent::PickSoloist if self.soloist_dialog.is_none() => {
                let send = Arc::clone(&self.send);
                let closed = move || send(UserEvent::FolderDialogClosed);
                self.soloist_dialog = Some(self.window.pick_soloist(closed));
            }
            UserEvent::FolderDialogClosed => self.folder_dialog_closed(),
            UserEvent::OpenSoloistPage(page) => {
                if let Err(error) = self.window.open_soloist_page(page) {
                    log(&format!("link open failed: {error}"));
                }
            }
            UserEvent::OpenThemesFolder => {
                if let Err(error) = self.window.open_themes_folder() {
                    log(&format!("themes folder open failed: {error}"));
                }
            }
            UserEvent::OpenLink(link) => {
                if let Err(error) = self.window.open_link(&link) {
                    log(&format!("link open failed: {error}"));
                }
            }
            UserEvent::OpenSignIn(address) => {
                // Without the address: it can have the code in it.
                if let Err(error) = self.window.open_sign_in(&address) {
                    log(&format!("sign-in link open failed: {error}"));
                }
            }
            UserEvent::Show => {
                if self.place.reopen() {
                    self.bring_back();
                }
            }
            UserEvent::Settings {
                keep_playing_when_closed,
                ..
            } => self.keep_playing_when_closed = keep_playing_when_closed,
            UserEvent::Quit => return Some(0),
            // From a page that is gone or does not listen yet, or for the media controls or SoundCloud (mac.rs).
            _ => {}
        }
        None
    }

    /// `window` is the one that `event` is about. tao tells of every window, also of those that SoundCloud's player and
    /// the sign-in to it have.
    fn window_event(&mut self, window: &W::Id, event: &WindowEvent<'_>) -> Option<u8> {
        let mini = self.window.mini_id().is_some_and(|id| id == *window);
        if !mini && *window != self.window.id() {
            return None;
        }
        match event {
            // As on Windows it ends the mini player and not more, also while the main window still leaves full screen for it.
            WindowEvent::CloseRequested if self.mode.mini => {
                self.follow_mode(WindowMode::FULL);
                if !self.window.is_mini() {
                    self.tell_mode(false);
                }
            }
            // The rest is about the main window alone.
            WindowEvent::CloseRequested | WindowEvent::Resized(_) | WindowEvent::Moved(_)
                if mini => {}
            WindowEvent::CloseRequested => {
                let _ = self.core.window_closed();
                if !self.keep_playing_when_closed {
                    // Take the normal quit path without waiting to leave full screen.
                    return self.hear(UserEvent::Quit);
                }
                match self
                    .place
                    .close(self.leaving || self.window.is_full_screen())
                {
                    Closing::GoesAway => self.put_away(),
                    Closing::LeavesFullScreen => self.leave_full_screen(),
                    Closing::Nothing => {}
                }
            }
            WindowEvent::Resized(_) => {
                self.follow_full_screen();
                // tao puts the keyboard in its own view whenever it changes the style of the window, as at the end of full
                // screen, and only the size after that says so. No key would reach the page until a click in it.
                if let Some(page) = &self.page {
                    page.focus_here();
                }
            }
            // It mostly comes with one that is minimized or back from there, and sooner than the next beat.
            WindowEvent::Focused(_) => {
                self.follow_full_screen();
                self.follow_window();
            }
            WindowEvent::Moved(_) => self.follow_full_screen(),
            _ => {}
        }
        None
    }

    /// tao has no event for the end of this. It holds the change to the style back until then, so a window that can no longer be
    /// resized is out of full screen. It is asked only once: from the first time on tao says that the window is out, and
    /// would no longer hold the change back.
    fn leave_full_screen(&mut self) {
        if !std::mem::replace(&mut self.leaving, true) {
            self.window.set_resizable(false);
            self.window.leave_full_screen();
        }
    }

    /// Does what waited for the window to be out of full screen, once it is. The new size mostly says so, but none comes when
    /// macOS gave up on the way in, so everything else that happens looks too.
    fn follow_full_screen(&mut self) {
        if !self.leaving || self.window.is_resizable() {
            return;
        }
        self.window.set_resizable(true);
        self.leaving = false;
        if self.place.left_full_screen() {
            self.put_away();
        }
        self.follow_mode(self.mode);
        // The change to the style took the keyboard.
        if let Some(page) = &self.page {
            page.focus_here();
        }
    }

    /// Moves the page to the window that it asks for. macOS keeps the empty space of a window that goes away in full screen, so
    /// the main window leaves that first, and the page moves after it.
    fn follow_mode(&mut self, mode: WindowMode) {
        self.mode = mode;
        if self.leaving {
            return;
        }
        if mode.mini && !self.window.is_mini() && self.window.is_full_screen() {
            self.leave_full_screen();
            return;
        }
        let Some(page) = &self.page else {
            return;
        };
        // The new window comes up in the page's theme.
        self.window.paint(self.frame);
        let shown = self.place == Place::Shown;
        if let Err(error) = self.window.apply(page, mode, shown) {
            self.note(&format!("mini player failed: {error}"));
            // The page goes back to what its window is.
            self.mode.mini = self.window.is_mini();
            self.tell_mode(self.mode.mini);
        }
        // The other window may stand differently, such as a mini window that was minimized.
        self.follow_window();
    }

    fn tell_mode(&self, mini: bool) {
        let event = if mini { "open-mini" } else { "close-mini" };
        self.run_in_page(&format!(
            "document.dispatchEvent(new Event('banana:{event}'))"
        ));
    }

    /// Notes when nobody can see the page any more, because its window is closed or minimized, and when it is back in sight.
    /// Then it gets the place in the song at once.
    fn follow_window(&mut self) {
        let seen = self.place != Place::Hidden && !self.window.is_minimized();
        if seen == self.unseen.is_none() {
            return;
        }
        let before = std::mem::replace(&mut self.unseen, (!seen).then(UnseenPage::default));
        if self.listens
            && let Some(place) = before.and_then(|page| page.place(Instant::now()))
        {
            self.deliver(&[place]);
        }
    }

    /// Only passes it on. tao runs the loop for this one without its guard against being called again. Showing the window
    /// right here could do just that, and Banana would freeze.
    fn dock_clicked(&self) {
        (self.send)(UserEvent::Show);
    }

    /// macOS opens these links with Banana. One that starts it can come before the first turn of the loop. Any website can
    /// have such a link, so only the last one to a Mash counts, and it just fills the join field, as on Windows. The others do
    /// nothing, and none goes into the log. The window comes up in a later turn, as for the Dock.
    #[cfg(feature = "listen-together")]
    fn links_opened(&self, links: &[impl AsRef<str>]) {
        use crate::listen::ListenMsg;
        use banana_listen::relay::parse_link;

        let mut links = links.iter().map(AsRef::<str>::as_ref);
        if let Some(link) = links.rfind(|link| parse_link(link).is_some()) {
            let _ = self
                .core
                .send(CoreMsg::Listen(ListenMsg::Link(link.to_owned())));
            (self.send)(UserEvent::Show);
        }
    }

    fn page_loaded(&mut self, generation: u64) {
        drop(self.late.take());
        if self.place.start_is_over() {
            self.window.show(true);
        }
        if let Some(load_ms) = self.watch.probe.page_loaded(generation, (self.now_ms)()) {
            self.note(&format!(
                "webview page loaded generation={generation} load_ms={load_ms}"
            ));
        }
        self.start_addons();
    }

    fn page_listens(&mut self) {
        self.listens = true;
        if std::mem::take(&mut self.settings_reset) {
            let _ = self.core.send(CoreMsg::SettingsReset);
        }
        if std::mem::take(&mut self.folders_reset) {
            let _ = self.core.send(CoreMsg::FoldersReset);
        }
        // The core answers with the song that is on.
        let _ = self.core.activate();
        if self.place.is_closed() {
            self.hide_page();
        }
        self.start_addons();
    }

    /// Hands the add-ons to the core, once in a run. The two signs of the page come in any order, so the later one does it.
    fn start_addons(&mut self) {
        if self.loaded
            && self.listens
            && let Some(addons) = self.addons.take()
        {
            let _ = self.core.send(CoreMsg::Addons(addons));
        }
    }

    fn folder_dialog_closed(&mut self) {
        for dialog in [&mut self.dialog, &mut self.soloist_dialog] {
            let Some(answer) = dialog.as_mut().and_then(FolderPicker::poll) else {
                continue;
            };
            *dialog = None;
            for message in answer {
                if let CoreMsg::RootRefused(reason) = &message {
                    log(&format!("folder not added reason={reason:?}"));
                }
                let _ = self.core.send(message);
            }
        }
    }

    /// Asks the page whether it still runs. The answer comes as an event, and none comes from a page that is gone.
    fn ask_page(&self, generation: u64) {
        if let Some(page) = &self.page {
            let send = Arc::clone(&self.send);
            page.ask("document.visibilityState", move |answer| {
                if let Some(page) = page_answer(&answer) {
                    send(UserEvent::ProbeCallback { generation, page });
                }
            });
        }
    }

    /// Takes the window off the screen, and with it the watch: nobody looks at the page now. Banana stays in the Dock.
    fn put_away(&mut self) {
        self.window.show(false);
        self.hide_page();
        self.watch.pause();
        self.follow_window();
    }

    /// Stops the page drawing while nobody can see it, and tells it so, as on Windows.
    fn hide_page(&self) {
        if let Some(page) = &self.page {
            page.show(false);
        }
        self.run_in_page("document.dispatchEvent(new Event('banana:tray-hidden'))");
    }

    /// Puts the window in front again, also out of the Dock when it is minimized, with the keyboard in the page and the
    /// song that is on.
    fn bring_back(&mut self) {
        if let Some(page) = &self.page {
            page.show(true);
            // Before the window is there. In one that comes up without the keyboard in anything, macOS picks the first
            // button of the page for it, and Space would press that.
            page.focus_here();
        }
        self.window.restore();
        self.window.show(true);
        if self.takes_focus {
            self.window.focus();
        }
        self.follow_window();
        self.run_in_page("document.dispatchEvent(new Event('banana:tray-shown'))");
        self.watch.resume((self.now_ms)(), !self.loaded);
        let _ = self.core.activate();
    }

    /// Paints the window and what is behind the page in the page's theme.
    fn paint(&mut self, frame: Frame) {
        self.frame = frame;
        self.window.paint(frame);
        if let Some(page) = &self.page
            && let Err(error) = page.paint(frame)
        {
            log(&format!("page background failed: {error}"));
        }
    }

    /// Hands the core's messages to the page, unless another document is in its place. While nobody can see the page, it does
    /// without the place in the song.
    fn deliver(&mut self, messages: &[Outbound]) {
        let address = self.page.as_ref().and_then(Page::address);
        if !address.is_some_and(|address| is_delivery_url(&address)) {
            log(&format!(
                "webview delivery dropped count={}",
                messages.len()
            ));
            return;
        }
        for message in messages {
            if let Some(unseen) = &mut self.unseen
                && !unseen.gets(message, Instant::now())
            {
                continue;
            }
            if let Ok(Some(script)) = to_ui_script(message) {
                self.run_in_page(&script);
            }
        }
    }

    /// Runs `script` in the page. It checks the address again where it runs, because that can change without a navigation.
    fn run_in_page(&self, script: &str) {
        if let Some(page) = &self.page {
            page.run(&guard_delivery_script(script));
        }
    }

    /// Logs a web view line with how the window stands.
    fn note(&self, line: &str) {
        let shown = if self.place.is_closed() {
            "hidden"
        } else if self.window.is_minimized() {
            "minimized"
        } else {
            "shown"
        };
        let focused = if self.window.is_focused() {
            "yes"
        } else {
            "no"
        };
        log_both(
            &self.diag,
            &format!("{line} window={shown} focused={focused}"),
        );
    }
}

/// Where the window is. While Banana keeps playing when closed, closing only takes the window off the screen, and only the
/// Dock or a link to a Mash brings it back: a page that loads again must not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Place {
    /// Not shown yet. It waits for the page, so nobody sees it empty.
    #[default]
    Waiting,
    Shown,
    /// Closed in full screen, and still on its way out of there.
    LeavingFullScreen,
    Hidden,
}

/// What a window does when it is closed and Banana keeps playing.
#[derive(Debug, PartialEq, Eq)]
enum Closing {
    GoesAway,
    /// macOS keeps the empty space of a window that goes away in full screen, so it leaves that first.
    LeavesFullScreen,
    /// It is leaving already.
    Nothing,
}

impl Place {
    /// The page has loaded, or it is late. True only the first time, when the window comes up for it.
    fn start_is_over(&mut self) -> bool {
        let first = *self == Self::Waiting;
        if first {
            *self = Self::Shown;
        }
        first
    }

    fn close(&mut self, full_screen: bool) -> Closing {
        let (place, closing) = match self {
            Self::LeavingFullScreen => return Closing::Nothing,
            _ if full_screen => (Self::LeavingFullScreen, Closing::LeavesFullScreen),
            _ => (Self::Hidden, Closing::GoesAway),
        };
        *self = place;
        closing
    }

    /// The window is out of full screen. True when it goes away now, unless the Dock has brought it back meanwhile.
    fn left_full_screen(&mut self) -> bool {
        let closed = *self == Self::LeavingFullScreen;
        if closed {
            *self = Self::Hidden;
        }
        closed
    }

    /// Banana was opened again. True when the window comes up now: before its first time it still waits for the page.
    fn reopen(&mut self) -> bool {
        let started = *self != Self::Waiting;
        if started {
            *self = Self::Shown;
        }
        started
    }

    fn is_closed(self) -> bool {
        matches!(self, Self::LeavingFullScreen | Self::Hidden)
    }
}

/// Watches that the page still runs, with the same [`Probe`] as on Windows. Times are in milliseconds from the start.
#[derive(Debug, Default)]
struct Watch {
    probe: Probe,
    /// The next beat. There is none while the window is hidden: nobody looks at the page then.
    next_ms: Option<u64>,
}

impl Watch {
    /// The window is there, or there again. From here the page has its full time to load or to answer.
    fn resume(&mut self, now_ms: u64, loading: bool) {
        // It never stopped, so a click in the Dock does not give a stuck page more time.
        if self.next_ms.is_some() {
            return;
        }
        if loading {
            self.probe.expect_load(now_ms);
        } else {
            // What it was asked before no longer counts.
            let _ = self.probe.callback(self.probe.generation(), now_ms);
        }
        self.next_ms = Some(now_ms + BEAT_MS);
    }

    fn pause(&mut self) {
        self.next_ms = None;
    }

    fn is_due(&self, now_ms: u64) -> bool {
        self.next_ms.is_some_and(|next_ms| now_ms >= next_ms)
    }

    fn beat(&mut self, now_ms: u64, hidden: bool) -> ProbeAction {
        self.next_ms = (!hidden).then_some(now_ms + BEAT_MS);
        self.probe.deadline(now_ms)
    }

    /// The process of the page of `generation` is gone. True when that is the page in the window. It is made anew at once,
    /// also while the window is hidden, so it is ready when the window comes back.
    fn page_ended(&mut self, generation: u64, now_ms: u64) -> bool {
        let current = generation == self.probe.generation();
        if current {
            self.probe.process_exited(generation);
            self.next_ms = Some(now_ms);
        }
        current
    }
}

/// What the page says of itself when the watch asks, as a fixed word for the log. `None` is no answer: wry gives an empty
/// text for a page whose process is gone.
fn page_answer(answer: &str) -> Option<&'static str> {
    match answer {
        "" => None,
        "\"visible\"" => Some("visible"),
        "\"hidden\"" => Some("hidden"),
        _ => Some("unknown"),
    }
}

pub fn log(line: &str) {
    let _ = writeln!(io::stderr().lock(), "{line}");
}

/// Writes a line to stderr and to the log file (diag_log.rs).
pub fn log_both(diag: &DiagLog, line: &str) {
    log(line);
    diag.write(SystemTime::now(), line);
}

#[cfg(test)]
mod addon_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        addons::{Launched, Launcher},
        bridge::{REBUILD_WINDOW_MS, RebuildReason},
        config::INITIAL_URL,
        core_thread::CoreEvent,
        library_worker::{ART_DIR_NAME, DiskScanner, Indexes, LibrarySetup, SavedCache},
        mac_folder::tests::FakeDialog,
        soloist::{LaunchError, Launcher as SoloistLauncher, Process, SpotifyRoute},
    };
    use banana_addon::Discovered;
    use banana_core::ids::EntryId;
    use banana_host::HostMode;
    use banana_ipc::Sender;
    use banana_library::{ScanCache, ScanOptions};
    use banana_playback::{FakePlaybackEngine, FakeScript};
    use banana_store::{LibraryRoots, MemoryPrefsBackend, Preferences, PrefsBackend, load_prefs};
    use serde_json::{Value, json};
    use std::{
        cell::{Cell, RefCell},
        fs,
        path::{Path, PathBuf},
        rc::Rc,
        sync::{
            Mutex,
            atomic::{AtomicUsize, Ordering},
            mpsc::{self, RecvTimeoutError},
        },
        thread::{self, JoinHandle},
    };
    use tao::dpi::PhysicalSize;

    /// How long a test waits for another thread, which can be slow on a busy Mac.
    const PATIENCE: Duration = Duration::from_secs(60);

    /// What the window did at the end of Banana and what the disk got, in the order it happened.
    type Marks = Arc<Mutex<Vec<&'static str>>>;

    /// A page that only keeps the scripts it is given.
    struct ScriptPage(Rc<RefCell<Vec<String>>>);

    impl Page for ScriptPage {
        fn run(&self, script: &str) {
            self.0.borrow_mut().push(script.to_owned());
        }
        fn ask(&self, _: &str, _: impl Fn(String) + Send + 'static) {}
        fn address(&self) -> Option<String> {
            None
        }
        fn show(&self, _: bool) {}
        fn focus_here(&self) {}
        fn paint(&self, _: Frame) -> wry::Result<()> {
            Ok(())
        }
    }

    struct FakeWindow {
        full_screen: bool,
        steps: Marks,
    }

    impl Window for FakeWindow {
        type Page = ScriptPage;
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
        fn apply(&mut self, _: &ScriptPage, _: WindowMode, _: bool) -> Result<(), &'static str> {
            unreachable!("these tests ask for no mini player")
        }
        fn remember_place(&mut self) {
            self.steps.lock().unwrap().push("place");
        }
        fn make_page(&self, _: u64, _: bool, _: Frame) -> wry::Result<Self::Page> {
            unreachable!("these tests put the page there themselves")
        }
        fn show(&self, _: bool) {}
        fn leave(&self) {
            self.steps.lock().unwrap().push("window");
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
            self.full_screen
        }
        fn leave_full_screen(&self) {}
        fn is_resizable(&self) -> bool {
            true
        }
        fn set_resizable(&self, _: bool) {}
        fn pick_folder(
            &self,
            _: Vec<String>,
            _: impl Fn() + Send + Sync + 'static,
        ) -> FolderPicker {
            unreachable!("these tests open no dialog")
        }
        fn pick_soloist(&self, _: impl Fn() + Send + Sync + 'static) -> FolderPicker {
            unreachable!("these tests open no dialog")
        }
        fn open_soloist_page(&mut self, _: SoloistPage) -> io::Result<()> {
            unreachable!("these tests open no link")
        }
        fn open_link(&mut self, _: &str) -> io::Result<()> {
            unreachable!("these tests open no link")
        }
        fn open_sign_in(&mut self, _: &str) -> io::Result<()> {
            unreachable!("the add-ons have tests of their own")
        }
        fn open_themes_folder(&mut self) -> io::Result<()> {
            unreachable!("these tests open no folder")
        }
    }

    struct MarkDisk(Marks);

    impl PrefsBackend for MarkDisk {
        fn read(&self) -> io::Result<Option<Vec<u8>>> {
            Ok(None)
        }
        fn write_atomic(&mut self, _: &[u8]) -> io::Result<()> {
            self.0.lock().unwrap().push("save");
            Ok(())
        }
    }

    struct Bare {
        life: Lifecycle<FakeWindow>,
        // Only the tests of a build with Listen together read these two.
        #[cfg_attr(
            not(all(feature = "listen-together", not(feature = "cdp-test"))),
            allow(dead_code)
        )]
        sent: Arc<Mutex<Vec<String>>>,
        core: CoreHandle,
        #[cfg_attr(
            not(all(feature = "listen-together", not(feature = "cdp-test"))),
            allow(dead_code)
        )]
        said: std::sync::mpsc::Receiver<String>,
        worker: JoinHandle<()>,
        steps: Marks,
    }

    /// A window over a core of its own, without anything on the screen.
    fn bare(full_screen: bool) -> Bare {
        let steps = Marks::default();
        let (tell, said) = std::sync::mpsc::channel();
        let (core, worker) = CoreHandle::spawn_with_prefs(
            HostMode::Demo,
            Preferences::default(),
            Box::new(MarkDisk(Arc::clone(&steps))),
            move |event| {
                #[cfg(feature = "listen-together")]
                if let crate::core_thread::CoreEvent::Listen(status) = event {
                    let _ = tell.send(status);
                }
                #[cfg(not(feature = "listen-together"))]
                let _ = (&tell, event);
                true
            },
            |_| {},
        )
        .unwrap();
        let sent = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&sent);
        let diag = DiagLog::new(&std::env::temp_dir());
        let life = Lifecycle::new(Start {
            window: FakeWindow {
                full_screen,
                steps: Arc::clone(&steps),
            },
            frame: Frame::Dark,
            keep_playing_when_closed: true,
            takes_focus: false,
            settings_reset: false,
            folders_reset: false,
            core: core.clone(),
            worker: None,
            addons: None,
            start_log: StartLog::new(diag.clone()),
            diag,
            late: None,
            send: Arc::new(move |event| kept.lock().unwrap().push(format!("{event:?}"))),
            now_ms: Box::new(|| 0),
        });
        Bare {
            life,
            sent,
            core,
            said,
            worker,
            steps,
        }
    }

    impl Bare {
        fn ends(mut self) -> Vec<&'static str> {
            self.life.turn(Event::LoopDestroyed);
            self.worker.join().unwrap();
            self.steps.lock().unwrap().clone()
        }
    }

    /// A window that no longer answers should not be what the listener looks at while Banana ends. Without its window macOS
    /// would show an empty space in full screen until Banana is gone, so there it stays.
    #[test]
    fn at_the_end_the_window_goes_before_the_save_unless_it_is_in_full_screen() {
        for (full_screen, leaving, first) in [
            (false, false, "window"),
            (true, false, "save"),
            (false, true, "save"),
        ] {
            let mut run = bare(full_screen);
            if leaving {
                run.life.place = Place::LeavingFullScreen;
            }
            let body = serde_json::to_vec(&serde_json::json!({
                "v": 1, "id": 9, "sender": "ui", "op": "setVolume",
                "payload": {"percent": 31, "muted": false},
            }))
            .unwrap();
            let mut frame = u32::try_from(body.len()).unwrap().to_le_bytes().to_vec();
            frame.extend_from_slice(&body);
            run.core
                .send(CoreMsg::Frame(banana_ipc::Sender::Ui, frame))
                .unwrap();
            let steps = run.ends();
            // The mini player's place is read while its window is still there.
            assert_eq!(steps.first(), Some(&"place"), "{steps:?}");
            assert_eq!(steps.get(1), Some(&first), "{steps:?}");
            assert_eq!(steps.contains(&"window"), first == "window");
        }
    }

    /// A status for a script in the page: `script` is what the page runs for it, but only once it listens.
    #[cfg(any(feature = "accounts", feature = "listen-together"))]
    fn is_heard_once_the_page_listens(status: impl Fn() -> UserEvent, script: &str) {
        let mut run = bare(false);
        let scripts = Rc::new(RefCell::new(Vec::new()));
        run.life.page = Some(ScriptPage(Rc::clone(&scripts)));
        run.life.turn(Event::UserEvent(status()));
        assert!(scripts.borrow().is_empty());
        run.life.listens = true;
        run.life.turn(Event::UserEvent(status()));
        let heard = guard_delivery_script(script);
        assert_eq!(scripts.borrow().last(), Some(&heard));
        run.ends();
    }

    #[cfg(feature = "listen-together")]
    #[test]
    fn the_listen_together_panel_hears_its_status_once_the_page_listens() {
        is_heard_once_the_page_listens(
            || UserEvent::Listen(r#"{"state":"off"}"#.into()),
            r#"window.__bananaListen && window.__bananaListen({"state":"off"})"#,
        );
    }

    #[cfg(feature = "accounts")]
    #[test]
    fn the_account_script_hears_its_status_once_the_page_listens() {
        is_heard_once_the_page_listens(
            || UserEvent::Account(r#"{"state":"signedOut"}"#.into()),
            r#"window.__bananaAccount && window.__bananaAccount({"state":"signedOut"})"#,
        );
    }

    /// The links that macOS opens with Banana. A `cdp-test` build has no server for a Mash by itself, so its core takes none.
    #[cfg(all(feature = "listen-together", not(feature = "cdp-test")))]
    #[test]
    fn of_the_links_only_the_last_one_to_a_mash_offers_its_code() {
        use crate::listen::{ListenMsg, PageRequest};

        let mut run = bare(false);
        let mut opens = |links: &[&str]| {
            let urls = links.iter().map(|link| link.parse().unwrap()).collect();
            run.life.turn(Event::Opened { urls });
        };
        opens(&[
            "banana-music://song/k3v9x2m1qa",
            "https://example.com/listen/K7MQ4-XP2RT9",
            "banana-music://listen/K7MQ4-XP2RT9?join=1",
        ]);
        assert!(run.sent.lock().unwrap().is_empty(), "nothing to show for");
        opens(&[
            "banana-music://listen/AAAAA-XP2RT9",
            "banana-music://listen/K7MQ4-XP2RT9",
            "https://example.com/",
        ]);
        assert_eq!(*run.sent.lock().unwrap(), ["Show"]);
        run.core
            .send(CoreMsg::Listen(ListenMsg::Page(PageRequest::Status)))
            .unwrap();
        let mut status = String::new();
        while !status.contains(r#""offer""#) {
            status = run.said.recv_timeout(Duration::from_secs(10)).unwrap();
        }
        assert!(status.contains(r#""code":"K7MQ4-XP2RT9""#), "{status}");
        assert!(
            status.contains(r#""state":"off""#),
            "only the listener joins"
        );
        run.ends();
    }

    struct TestWindow {
        shown: Cell<bool>,
        full_screen: bool,
        steps: Steps,
    }

    /// The one window of this stand-in.
    #[derive(Debug, PartialEq, Eq)]
    struct Main;

    impl From<WindowId> for Main {
        fn from(_: WindowId) -> Self {
            Self
        }
    }

    impl Window for TestWindow {
        type Page = WebView;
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
        fn apply(&mut self, _: &WebView, _: WindowMode, _: bool) -> Result<(), &'static str> {
            unreachable!("this test runs without a page")
        }
        fn remember_place(&mut self) {}

        fn make_page(&self, _: u64, _: bool, _: Frame) -> wry::Result<Self::Page> {
            unreachable!("this test runs without a page")
        }
        fn show(&self, shown: bool) {
            self.shown.set(shown);
        }
        fn leave(&self) {
            self.steps.note("window");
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
            self.full_screen
        }
        fn leave_full_screen(&self) {
            panic!("quit should not wait to leave full screen");
        }
        fn is_resizable(&self) -> bool {
            true
        }
        fn set_resizable(&self, _: bool) {}
        fn pick_folder(
            &self,
            _: Vec<String>,
            _: impl Fn() + Send + Sync + 'static,
        ) -> FolderPicker {
            unreachable!("this test opens no dialog")
        }
        fn pick_soloist(&self, _: impl Fn() + Send + Sync + 'static) -> FolderPicker {
            unreachable!("this test opens no dialog")
        }
        fn open_soloist_page(&mut self, _: SoloistPage) -> io::Result<()> {
            unreachable!("this test opens no link")
        }
        fn open_link(&mut self, _: &str) -> io::Result<()> {
            unreachable!("this test opens no link")
        }
        fn open_sign_in(&mut self, _: &str) -> io::Result<()> {
            unreachable!("the add-ons have tests of their own")
        }
        fn open_themes_folder(&mut self) -> io::Result<()> {
            unreachable!("this test opens no folder")
        }
    }

    #[derive(Clone, Default)]
    struct TestPrefs(Arc<Mutex<Option<Vec<u8>>>>);

    impl PrefsBackend for TestPrefs {
        fn read(&self) -> io::Result<Option<Vec<u8>>> {
            Ok(self.0.lock().unwrap().clone())
        }

        fn write_atomic(&mut self, bytes: &[u8]) -> io::Result<()> {
            *self.0.lock().unwrap() = Some(bytes.to_vec());
            Ok(())
        }
    }

    /// The settings of the core, of which only this one counts for the window.
    fn keep_playing(keep_playing_when_closed: bool) -> UserEvent {
        UserEvent::Settings {
            keep_playing_when_closed,
            media_keys: true,
        }
    }

    fn close_test(
        prefs: Preferences,
        full_screen: bool,
    ) -> (Lifecycle<TestWindow>, JoinHandle<()>, TestPrefs) {
        let saved = TestPrefs::default();
        let (life, worker) = life_with(prefs, saved.clone(), full_screen, Steps::default());
        (life, worker, saved)
    }

    fn life_with(
        prefs: Preferences,
        file: impl PrefsBackend + Send + 'static,
        full_screen: bool,
        steps: Steps,
    ) -> (Lifecycle<TestWindow>, JoinHandle<()>) {
        let keep_playing_when_closed = prefs.close_to_tray;
        let (core, worker) =
            CoreHandle::spawn_with_prefs(HostMode::Demo, prefs, Box::new(file), |_| true, |_| {})
                .unwrap();
        let diag = DiagLog::new(&std::env::temp_dir());
        let life = Lifecycle::new(Start {
            window: TestWindow {
                shown: Cell::new(false),
                full_screen,
                steps,
            },
            frame: Frame::Dark,
            keep_playing_when_closed,
            takes_focus: false,
            settings_reset: false,
            folders_reset: false,
            core,
            worker: None,
            addons: None,
            start_log: StartLog::new(diag.clone()),
            diag,
            late: None,
            send: Arc::new(|_| {}),
            now_ms: Box::new(|| 0),
        });
        (life, worker)
    }

    /// A new volume for the core to save.
    fn change_volume(core: &CoreHandle) {
        let body = br#"{"v":1,"id":1,"sender":"ui","op":"setVolume","payload":{"percent":31,"muted":false}}"#;
        let mut frame = u32::try_from(body.len()).unwrap().to_le_bytes().to_vec();
        frame.extend_from_slice(body);
        core.send(CoreMsg::Frame(Sender::Ui, frame)).unwrap();
    }

    /// Ends Banana with something to save. `leaving` is a window that was asked to leave full screen and is not out yet.
    fn steps_at_the_end(full_screen: bool, leaving: bool) -> Vec<&'static str> {
        let steps = Steps::default();
        let disk = SlowDisk(Arc::default(), steps.clone());
        let (mut life, worker) =
            life_with(Preferences::default(), disk, full_screen, steps.clone());
        (life.place, life.leaving) = (Place::Shown, leaving);
        change_volume(&life.core);
        life.turn(Event::LoopDestroyed);
        worker.join().unwrap();
        steps.taken()
    }

    /// A window that no longer answers should not be what the listener looks at while Banana ends.
    #[test]
    fn at_the_end_the_window_goes_first_and_then_the_save_comes() {
        assert_eq!(steps_at_the_end(false, false), ["window", "save"]);
    }

    /// Without its window macOS would show an empty space there until Banana is gone. tao says that the window is out from the
    /// moment it is asked to leave.
    #[test]
    fn a_window_in_full_screen_stays_to_the_end() {
        for (full_screen, leaving) in [(true, false), (false, true)] {
            assert_eq!(steps_at_the_end(full_screen, leaving), ["save"]);
        }
    }

    #[test]
    fn changing_keep_playing_applies_to_the_next_close() {
        let (mut life, worker, _) = close_test(Preferences::default(), false);
        life.place = Place::Shown;
        life.window.shown.set(true);
        assert_eq!(life.window_event(&Main, &WindowEvent::CloseRequested), None);
        assert_eq!(life.place, Place::Hidden);
        assert!(!life.window.shown.get());

        life.turn(Event::UserEvent(UserEvent::Show));
        assert!(life.window.shown.get());
        life.turn(Event::UserEvent(keep_playing(false)));
        assert_eq!(
            life.window_event(&Main, &WindowEvent::CloseRequested),
            Some(0)
        );

        life.turn(Event::UserEvent(keep_playing(true)));
        assert_eq!(life.window_event(&Main, &WindowEvent::CloseRequested), None);
        assert_eq!(life.place, Place::Hidden);
        life.turn(Event::LoopDestroyed);
        worker.join().unwrap();
    }

    #[test]
    fn the_saved_close_choice_applies_before_the_page_loads() {
        let prefs = Preferences {
            close_to_tray: false,
            ..Preferences::default()
        };
        let (mut life, worker, _) = close_test(prefs, false);
        assert_eq!(life.place, Place::Waiting);
        assert_eq!(
            life.window_event(&Main, &WindowEvent::CloseRequested),
            Some(0)
        );
        life.turn(Event::LoopDestroyed);
        worker.join().unwrap();
    }

    #[test]
    fn closing_without_keep_playing_saves_even_in_full_screen() {
        let prefs = Preferences {
            close_to_tray: false,
            ..Preferences::default()
        };
        let (mut life, worker, saved) = close_test(prefs, true);
        life.place = Place::Shown;
        change_volume(&life.core);
        assert_eq!(
            life.window_event(&Main, &WindowEvent::CloseRequested),
            Some(0)
        );
        assert_eq!(life.place, Place::Shown);
        life.turn(Event::LoopDestroyed);
        worker.join().unwrap();
        assert_eq!(load_prefs(&saved).0.volume, 31);
    }

    #[test]
    fn a_window_that_was_closed_comes_back_only_from_the_dock() {
        let mut place = Place::default();
        assert!(place.start_is_over(), "it comes up when its page is there");
        assert_eq!(place, Place::Shown);
        assert_eq!(place.close(false), Closing::GoesAway);
        assert_eq!(place, Place::Hidden);
        // The page loads again, or a late start is reported.
        assert!(!place.start_is_over());
        assert_eq!(place, Place::Hidden);
        assert!(place.reopen());
        assert_eq!(place, Place::Shown);
        assert!(!place.start_is_over(), "it is on the screen already");
        assert!(place.reopen(), "a click in the Dock brings it to the front");
        assert_eq!(place.close(false), Closing::GoesAway);
    }

    #[test]
    fn a_window_is_not_shown_before_its_page() {
        let mut place = Place::default();
        assert!(!place.reopen());
        assert_eq!(place, Place::Waiting);
        assert!(!place.left_full_screen());
        assert!(place.start_is_over());
    }

    #[test]
    fn a_window_closed_in_full_screen_goes_away_once_it_is_out_of_there() {
        let mut place = Place::Shown;
        assert_eq!(place.close(true), Closing::LeavesFullScreen);
        assert_eq!(place, Place::LeavingFullScreen);
        // tao says that it is no longer in full screen from the moment it is asked to leave.
        for full_screen in [false, true] {
            assert_eq!(place.close(full_screen), Closing::Nothing);
        }
        assert!(!place.start_is_over());
        assert!(place.left_full_screen());
        assert_eq!(place, Place::Hidden);
        assert!(!place.left_full_screen());

        let mut place = Place::LeavingFullScreen;
        assert!(place.reopen());
        assert!(!place.left_full_screen(), "the Dock brought it back");
        assert_eq!(place, Place::Shown);
    }

    #[test]
    fn a_closed_window_is_the_one_that_is_hidden_or_about_to_be() {
        let closed = [
            Place::Waiting,
            Place::Shown,
            Place::LeavingFullScreen,
            Place::Hidden,
        ]
        .map(Place::is_closed);
        assert_eq!(closed, [false, false, true, true]);
    }

    #[test]
    fn an_empty_text_is_no_answer_of_the_page() {
        assert_eq!(page_answer("\"visible\""), Some("visible"));
        assert_eq!(page_answer("\"hidden\""), Some("hidden"));
        // What wry gives for a page whose process is gone.
        assert_eq!(page_answer(""), None);
        // Strange, but only a page that runs can say it. None of it goes to the log as it is.
        for strange in ["\"\"", "null", "\"prerender\"", "visible", "{\"a\":1}", " "] {
            assert_eq!(page_answer(strange), Some("unknown"), "{strange:?}");
        }
    }

    /// A page that has loaded, on the screen, with the first beat due at two seconds.
    fn watched_page() -> Watch {
        let mut watch = Watch::default();
        watch.resume(0, true);
        assert_eq!(watch.probe.page_loaded(0, 300), Some(300));
        watch
    }

    #[test]
    fn the_page_is_asked_every_two_seconds_and_not_while_the_window_is_hidden() {
        let mut watch = watched_page();
        for beat in [2_000, 4_000] {
            assert_eq!(watch.next_ms, Some(beat));
            assert!(!watch.is_due(beat - 1));
            assert!(watch.is_due(beat));
            assert_eq!(watch.beat(beat, false), ProbeAction::Send(0));
            assert_eq!(watch.probe.callback(0, beat + 1), Some(1));
        }
        watch.pause();
        assert_eq!(watch.next_ms, None);
        assert!(!watch.is_due(u64::MAX));
        watch.resume(500_000, false);
        assert_eq!(watch.next_ms, Some(502_000));
    }

    #[test]
    fn a_page_that_does_not_answer_is_made_anew_after_half_a_minute() {
        let mut watch = watched_page();
        for beat in (2_000..32_000).step_by(2_000) {
            assert_eq!(watch.beat(beat, false), ProbeAction::Send(0), "{beat}");
        }
        assert_eq!(
            watch.beat(32_000, false),
            ProbeAction::Rebuild {
                generation: 1,
                count: 1,
                reason: RebuildReason::Unanswered { waited_ms: 30_000 },
            }
        );
        assert_eq!(watch.next_ms, Some(34_000));
    }

    #[test]
    fn a_window_that_comes_back_gives_its_page_the_full_time_again() {
        // The page was asked at two seconds and never answered. The window is away for a moment only.
        let mut watch = watched_page();
        for beat in (2_000..=30_000).step_by(2_000) {
            assert_eq!(watch.beat(beat, false), ProbeAction::Send(0));
        }
        watch.pause();
        watch.resume(31_000, false);
        for beat in (33_000..63_000).step_by(2_000) {
            assert_eq!(watch.beat(beat, false), ProbeAction::Send(0), "{beat}");
        }
        assert!(matches!(
            watch.beat(63_000, false),
            ProbeAction::Rebuild { .. }
        ));

        // The same for a page that is still loading. The first one has a minute for it.
        let mut watch = Watch::default();
        watch.resume(0, true);
        for beat in (2_000..=58_000).step_by(2_000) {
            assert_eq!(watch.beat(beat, false), ProbeAction::Send(0));
        }
        watch.pause();
        watch.resume(59_000, true);
        for beat in (61_000..119_000).step_by(2_000) {
            assert_eq!(watch.beat(beat, false), ProbeAction::Send(0), "{beat}");
        }
        assert!(matches!(
            watch.beat(119_000, false),
            ProbeAction::Rebuild { .. }
        ));
    }

    #[test]
    fn a_click_in_the_dock_gives_a_stuck_page_no_more_time() {
        let mut watch = watched_page();
        for beat in (2_000..32_000).step_by(2_000) {
            assert_eq!(watch.beat(beat, false), ProbeAction::Send(0));
            watch.resume(beat + 500, false);
            assert_eq!(watch.next_ms, Some(beat + 2_000));
        }
        assert!(matches!(
            watch.beat(32_000, false),
            ProbeAction::Rebuild { .. }
        ));
    }

    #[test]
    fn a_page_whose_process_is_gone_is_made_anew_at_once_also_behind_a_hidden_window() {
        for hidden in [false, true] {
            let mut watch = watched_page();
            if hidden {
                watch.pause();
            }
            assert!(watch.page_ended(0, 1_000));
            assert!(watch.is_due(1_000));
            assert_eq!(
                watch.beat(1_000, hidden),
                ProbeAction::Rebuild {
                    generation: 1,
                    count: 1,
                    reason: RebuildReason::ProcessExited,
                }
            );
            // One beat for that, and then the window decides again.
            assert_eq!(watch.next_ms, (!hidden).then_some(3_000));
        }
    }

    #[test]
    fn what_an_older_page_still_says_does_not_count() {
        let mut watch = watched_page();
        assert!(watch.page_ended(0, 1_000));
        let _ = watch.beat(1_000, false);
        watch.probe.expect_load(1_000);
        assert!(!watch.page_ended(0, 1_100));
        assert_eq!(watch.next_ms, Some(3_000));
        assert_eq!(watch.probe.callback(0, 1_200), None);
        assert_eq!(watch.probe.page_loaded(0, 1_300), None);
        assert_eq!(watch.beat(3_000, false), ProbeAction::Send(1));
        assert_eq!(watch.probe.page_loaded(1, 3_100), Some(2_100));
    }

    /// Whether a page answers.
    #[derive(Clone, Copy, Default)]
    enum Health {
        #[default]
        Well,
        Stuck,
        /// Its process is gone.
        Dead,
    }

    type Answer = Box<dyn Fn(String)>;

    /// What a test sees of a page.
    #[derive(Default)]
    struct Sheet {
        generation: u64,
        /// It was allowed to bring Banana to the front.
        focused: bool,
        first_frame: Frame,
        frame: Cell<Frame>,
        address: RefCell<Option<String>>,
        health: Cell<Health>,
        shown: Cell<bool>,
        keyboard: Cell<bool>,
        in_first_button: Cell<bool>,
        /// What ran in it, without the check around it.
        scripts: RefCell<Vec<String>>,
        questions: Cell<usize>,
        /// The answers that a stuck page still owes.
        owed: RefCell<Vec<Answer>>,
        gone: Cell<bool>,
    }

    impl Sheet {
        /// How many of the core's messages with this name it got.
        fn heard(&self, op: &str) -> usize {
            let op = format!("\"op\":\"{op}\"");
            let scripts = self.scripts.borrow();
            scripts.iter().filter(|script| script.contains(&op)).count()
        }

        /// The places in the song that it got, in order.
        fn places(&self) -> Vec<u64> {
            let place = |script: &String| {
                let message = script.strip_prefix("window.__bananaReceive(")?;
                let message: Value = serde_json::from_str(message.strip_suffix(");")?).unwrap();
                (message["op"] == "position")
                    .then(|| message["payload"]["position_ms"].as_u64().unwrap())
            };
            self.scripts.borrow().iter().filter_map(place).collect()
        }

        /// What the window told it of itself, in order.
        fn told(&self) -> Vec<String> {
            let name = |script: &String| {
                let event = script.strip_prefix("document.dispatchEvent(new Event('banana:")?;
                event.strip_suffix("'))").map(str::to_owned)
            };
            self.scripts.borrow().iter().filter_map(name).collect()
        }
    }

    struct FakePage(Rc<Sheet>);

    impl Drop for FakePage {
        fn drop(&mut self) {
            self.0.gone.set(true);
        }
    }

    impl Page for FakePage {
        fn run(&self, script: &str) {
            let checked = format!("if (window.location.href === \"{INITIAL_URL}\") {{ ");
            let script = script.strip_prefix(&checked);
            let script = script.and_then(|script| script.strip_suffix(" }"));
            let script = script.expect("the page checks its address first");
            self.0.scripts.borrow_mut().push(script.to_owned());
        }

        fn ask(&self, question: &str, answer: impl Fn(String) + Send + 'static) {
            self.0.questions.set(self.0.questions.get() + 1);
            match self.0.health.get() {
                Health::Well if question == "document.visibilityState" => {
                    answer("\"visible\"".into());
                }
                Health::Stuck => self.0.owed.borrow_mut().push(Box::new(answer)),
                // wry says this for a question that went wrong too.
                Health::Well | Health::Dead => answer(String::new()),
            }
        }

        fn address(&self) -> Option<String> {
            self.0.address.borrow().clone()
        }

        fn show(&self, shown: bool) {
            self.0.shown.set(shown);
            // What is hidden loses the keyboard, and does not get it back by itself.
            if !shown {
                self.0.keyboard.set(false);
                self.0.in_first_button.set(false);
            }
        }

        fn focus_here(&self) {
            if self.0.shown.get() {
                self.0.keyboard.set(true);
            }
        }

        fn paint(&self, frame: Frame) -> wry::Result<()> {
            self.0.frame.set(frame);
            Ok(())
        }
    }

    /// What a test sees of the window, which keeps the habits of tao's.
    #[derive(Default)]
    struct Screen {
        shown: Cell<bool>,
        minimized: Cell<bool>,
        focused: Cell<bool>,
        frame: Cell<Frame>,
        /// What tao says of full screen. It takes the request for the deed.
        full_screen: Cell<bool>,
        fixed_size: Cell<bool>,
        /// The change to that which tao holds back while the window is in full screen.
        fixed_later: Cell<Option<bool>>,
        /// macOS makes no page any more.
        no_pages: Cell<bool>,
        pages: RefCell<Vec<Rc<Sheet>>>,
        dialogs: RefCell<Vec<(Vec<String>, FakeDialog)>>,
        soloist_dialogs: RefCell<Vec<FakeDialog>>,
        soloist_pages: RefCell<Vec<SoloistPage>>,
        links: RefCell<Vec<String>>,
        sign_ins: RefCell<Vec<String>>,
        /// How often the themes folder was asked for.
        themes_folders: Cell<u32>,
    }

    impl Screen {
        /// The page that was made last.
        fn page(&self) -> Rc<Sheet> {
            Rc::clone(self.pages.borrow().last().unwrap())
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
            assert!(!mode.mini, "the mini player has tests of its own below");
            Ok(())
        }

        fn remember_place(&mut self) {}

        fn make_page(&self, generation: u64, focused: bool, frame: Frame) -> wry::Result<FakePage> {
            let mut pages = self.pages.borrow_mut();
            assert!(pages.iter().all(|page| page.gone.get()), "two at once");
            if self.no_pages.get() {
                return Err(wry::Error::InitScriptError);
            }
            let page = Rc::new(Sheet {
                generation,
                focused,
                first_frame: frame,
                address: RefCell::new(Some(INITIAL_URL.to_owned())),
                shown: Cell::new(true),
                keyboard: Cell::new(focused),
                ..Sheet::default()
            });
            pages.push(Rc::clone(&page));
            Ok(FakePage(page))
        }

        /// When nothing has the keyboard as the window comes up, macOS puts it in the first button of the page.
        fn show(&self, shown: bool) {
            let comes_up = !self.shown.replace(shown) && shown;
            if comes_up
                && let Some(page) = self.pages.borrow().last()
                && page.shown.get()
                && !page.keyboard.replace(true)
            {
                page.in_first_button.set(true);
            }
        }

        fn leave(&self) {
            self.shown.set(false);
        }

        fn restore(&self) {
            self.minimized.set(false);
        }

        fn focus(&self) {
            self.focused.set(true);
        }

        fn paint(&self, frame: Frame) {
            self.frame.set(frame);
        }

        fn is_minimized(&self) -> bool {
            self.minimized.get()
        }

        fn is_focused(&self) -> bool {
            self.focused.get()
        }

        fn is_full_screen(&self) -> bool {
            self.full_screen.get()
        }

        fn leave_full_screen(&self) {
            self.full_screen.set(false);
        }

        fn is_resizable(&self) -> bool {
            !self.fixed_size.get()
        }

        /// tao takes the keyboard with every change of the style.
        fn set_resizable(&self, resizable: bool) {
            if self.full_screen.get() {
                self.fixed_later.set(Some(!resizable));
            } else {
                self.fixed_size.set(!resizable);
                self.page().keyboard.set(false);
            }
        }

        fn pick_folder(
            &self,
            roots: Vec<String>,
            closed: impl Fn() + Send + Sync + 'static,
        ) -> FolderPicker {
            let dialog = FakeDialog::default();
            let open = (roots.clone(), dialog.clone());
            self.dialogs.borrow_mut().push(open);
            FolderPicker::watch(dialog, roots, closed)
        }

        fn pick_soloist(&self, closed: impl Fn() + Send + Sync + 'static) -> FolderPicker {
            let dialog = FakeDialog::default();
            self.soloist_dialogs.borrow_mut().push(dialog.clone());
            FolderPicker::watch_soloist(dialog, closed)
        }

        fn open_link(&mut self, link: &str) -> io::Result<()> {
            self.links.borrow_mut().push(link.to_owned());
            Ok(())
        }

        fn open_soloist_page(&mut self, page: SoloistPage) -> io::Result<()> {
            self.soloist_pages.borrow_mut().push(page);
            Ok(())
        }

        fn open_sign_in(&mut self, address: &str) -> io::Result<()> {
            self.sign_ins.borrow_mut().push(address.to_owned());
            Ok(())
        }

        fn open_themes_folder(&mut self) -> io::Result<()> {
            self.themes_folders.set(self.themes_folders.get() + 1);
            Ok(())
        }
    }

    /// What Banana has done at its end, in order: the save is on the disk, and what a test adds.
    #[derive(Clone, Default)]
    struct Steps(Arc<Mutex<Vec<&'static str>>>);

    impl Steps {
        fn note(&self, step: &'static str) {
            self.0.lock().unwrap().push(step);
        }

        fn taken(&self) -> Vec<&'static str> {
            self.0.lock().unwrap().clone()
        }
    }

    /// The saved settings, on a slow disk.
    #[derive(Clone, Default)]
    struct SlowDisk(Arc<Mutex<Vec<u8>>>, Steps);

    impl PrefsBackend for SlowDisk {
        fn read(&self) -> io::Result<Option<Vec<u8>>> {
            Ok(None)
        }

        fn write_atomic(&mut self, bytes: &[u8]) -> io::Result<()> {
            thread::sleep(Duration::from_millis(100));
            *self.0.lock().unwrap() = bytes.to_owned();
            self.1.note("save");
            Ok(())
        }
    }

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let (process, next) = (std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
            let dir = std::env::temp_dir().join(format!("banana-life-{process}-{next}"));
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

    /// The real core, which ends with the test.
    struct Core(CoreHandle, Option<JoinHandle<()>>);

    impl Drop for Core {
        fn drop(&mut self) {
            let _ = self.0.shutdown();
            let _ = self.1.take().map(JoinHandle::join);
        }
    }

    /// Banana's loop as `mac.rs` runs it, with a window and pages that only a test sees and a clock that it moves.
    struct Run {
        life: Lifecycle<Rc<Screen>>,
        next: Next,
        screen: Rc<Screen>,
        clock: Rc<Cell<u64>>,
        events: mpsc::Receiver<UserEvent>,
        last_id: u32,
        disk: SlowDisk,
        /// What the core waits for between its last save and its last word.
        last_word: Arc<Mutex<Option<mpsc::Receiver<()>>>>,
        core: Core,
        scratch: Scratch,
    }

    impl Run {
        /// Banana after its first turn, with a page that is still loading.
        fn new() -> Self {
            Self::with(|_| {})
        }

        fn with(change: impl FnOnce(&mut Start<Rc<Screen>>)) -> Self {
            let (scratch, disk) = (Scratch::new(), SlowDisk::default());
            let (sender, events) = mpsc::channel();
            let from_core = sender.clone();
            let last_word = Arc::<Mutex<Option<mpsc::Receiver<()>>>>::default();
            let kept = Arc::clone(&last_word);
            let library = LibrarySetup {
                roots: LibraryRoots::default(),
                roots_store: Box::new(MemoryPrefsBackend::default()),
                cache: SavedCache::Read(ScanCache::default()),
                data_dir: scratch.0.clone(),
                art_dir: scratch.0.join(ART_DIR_NAME),
                indexes: Indexes::new(),
                scanner: Arc::new(DiskScanner),
                scan_options: ScanOptions::default(),
                engine: Box::new(|_| Box::new(FakePlaybackEngine::new(FakeScript::default()))),
            };
            let (core, worker) = CoreHandle::spawn_with_library(
                HostMode::Demo,
                Preferences::default(),
                Box::new(disk.clone()),
                Some(library),
                move |event| {
                    let event = match event {
                        CoreEvent::Deliver(messages) => UserEvent::Deliver(messages),
                        CoreEvent::PickFolder { roots } => UserEvent::PickFolder(roots),
                        CoreEvent::PickSoloist => UserEvent::PickSoloist,
                        CoreEvent::OpenSoloistPage(page) => UserEvent::OpenSoloistPage(page),
                        CoreEvent::OpenThemesFolder => UserEvent::OpenThemesFolder,
                        // It has saved by now, and has told nobody yet that Banana ends.
                        CoreEvent::Quit => {
                            let told = kept.lock().unwrap().take();
                            let _ = told.map(|told| told.recv());
                            return true;
                        }
                        _ => return true,
                    };
                    from_core.send(event).is_ok()
                },
                |_| {},
            )
            .unwrap();
            let screen = Rc::<Screen>::default();
            let clock = Rc::<Cell<u64>>::default();
            let (diag, now) = (DiagLog::new(&scratch.0), Rc::clone(&clock));
            let mut start = Start {
                window: Rc::clone(&screen),
                frame: Frame::Dark,
                keep_playing_when_closed: true,
                takes_focus: true,
                settings_reset: false,
                folders_reset: false,
                core: core.clone(),
                worker: None,
                addons: None,
                start_log: StartLog::new(diag.clone()),
                diag,
                late: None,
                send: Arc::new(move |event| {
                    let _ = sender.send(event);
                }),
                now_ms: Box::new(move || now.get()),
            };
            change(&mut start);
            let mut run = Self {
                life: Lifecycle::new(start),
                next: Next::Wait,
                screen,
                clock,
                events,
                last_id: 0,
                disk,
                last_word,
                core: Core(core, Some(worker)),
                scratch,
            };
            run.turn(Event::NewEvents(StartCause::Init));
            run
        }

        fn turn(&mut self, event: Event<'_, UserEvent>) {
            let next = self.life.turn(event);
            // tao keeps to the end once it is told.
            if !matches!(self.next, Next::Exit(_)) {
                self.next = next;
            }
        }

        fn hear(&mut self, event: UserEvent) {
            self.turn(Event::UserEvent(event));
        }

        /// An event of the window, which only tao can put in a whole one, and the end of that round of the loop.
        fn window(&mut self, event: &WindowEvent<'_>) {
            if let Some(code) = self.life.window_event(&Main, event) {
                self.next = Next::Exit(code);
            }
            self.turn(Event::MainEventsCleared);
        }

        fn close(&mut self) {
            self.window(&WindowEvent::CloseRequested);
        }

        fn resized(&mut self) {
            self.window(&WindowEvent::Resized(PhysicalSize::new(1_366, 860)));
        }

        /// The window is out of full screen, and tao gives it its style back.
        fn full_screen_ends(&mut self) {
            let screen = &self.screen;
            screen.full_screen.set(false);
            screen.set_resizable(!screen.fixed_later.take().unwrap_or(false));
            self.resized();
        }

        fn click_in_the_dock(&mut self) {
            self.life.dock_clicked();
            self.settle();
        }

        /// The core says how far the song is, in milliseconds.
        fn song_is_at(&mut self, position_ms: u32) {
            self.hear(UserEvent::Deliver(vec![Outbound::Position {
                entry: EntryId::from_raw(1),
                position_ms,
                age_ms: 0,
            }]));
        }

        /// Banana is asked to end, and somebody has to hear of it. They have once this gives back is dropped.
        fn has_somebody_to_tell(&mut self) -> mpsc::Sender<()> {
            let (telling, told) = mpsc::channel();
            *self.last_word.lock().unwrap() = Some(told);
            self.core.0.quit().unwrap();
            telling
        }

        /// The page in the window loads and listens.
        fn page_comes(&mut self) {
            let generation = self.screen.page().generation;
            for event in [
                UserEvent::PageLoad {
                    generation,
                    finished: false,
                },
                UserEvent::PageListens { generation },
                UserEvent::PageLoad {
                    generation,
                    finished: true,
                },
            ] {
                self.hear(event);
            }
            self.settle();
        }

        /// The process of the page in the window ends, and the loop goes on at once.
        fn page_dies(&mut self) {
            let page = self.screen.page();
            page.health.set(Health::Dead);
            self.hear(UserEvent::PageProcessEnded {
                generation: page.generation,
            });
            self.wait(0);
        }

        /// What the page asks of the core, and all that comes of it.
        fn asks(&mut self, op: &str, payload: Value) {
            self.send(op, payload);
            self.settle();
        }

        fn send(&mut self, op: &str, payload: Value) {
            self.last_id += 1;
            let message =
                json!({"v": 1, "id": self.last_id, "sender": "ui", "op": op, "payload": payload});
            let body = message.to_string();
            let mut frame = u32::try_from(body.len()).unwrap().to_le_bytes().to_vec();
            frame.extend_from_slice(body.as_bytes());
            self.core.0.send(CoreMsg::Frame(Sender::Ui, frame)).unwrap();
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

        /// Lets time go by. Like tao it runs the loop only when it was asked to, and for what comes in meanwhile.
        fn wait(&mut self, ms: u64) {
            let end = self.clock.get() + ms;
            while let Next::WakeAt(at) = self.next
                && at <= end
            {
                self.clock.set(self.clock.get().max(at));
                self.turn(Event::NewEvents(StartCause::Poll));
                assert_ne!(self.next, Next::WakeAt(at), "it never sleeps");
                while let Ok(event) = self.events.try_recv() {
                    self.hear(event);
                }
            }
            self.clock.set(end);
        }

        /// The lines in the log file that start like this, without their time.
        fn log(&self, start: &str) -> Vec<String> {
            let file = DiagLog::new(&self.scratch.0).path();
            let text = fs::read_to_string(file).unwrap_or_default();
            let lines = text.lines().filter_map(|line| line.split_once(' '));
            lines
                .filter(|(_, line)| line.starts_with(start))
                .map(|(_, line)| line.to_owned())
                .collect()
        }
    }

    #[test]
    fn the_window_comes_up_with_its_page_and_the_keyboard_in_it() {
        let (kept, let_go) = mpsc::channel::<()>();
        let mut run = Run::with(|start| {
            start.frame = Frame::Christmas;
            let ask = move || kept.send(()).is_err();
            start.late = StartWatch::spawn(start.diag.clone(), ask, || {});
        });
        let page = run.screen.page();
        assert_eq!((page.generation, page.focused), (0, true));
        assert_eq!(page.first_frame, Frame::Christmas);
        assert!(page.keyboard.get());
        for finished in [false, true] {
            assert!(!run.screen.shown.get());
            assert!(let_go.try_recv() != Err(mpsc::TryRecvError::Disconnected));
            run.clock.set(run.clock.get() + 150);
            run.hear(UserEvent::PageLoad {
                generation: 0,
                finished,
            });
        }
        assert!(run.screen.shown.get());
        // Nobody asks the listener any more whether to go on waiting.
        let waits = let_go.recv_timeout(PATIENCE);
        assert_eq!(waits, Err(RecvTimeoutError::Disconnected));
        assert_eq!(
            run.log("webview"),
            ["webview page loaded generation=0 load_ms=300 window=shown focused=no"]
        );
        assert_eq!(run.log("start step=").len(), 2);
    }

    #[test]
    fn a_page_that_is_late_does_not_keep_the_window_away() {
        let mut run = Run::new();
        run.hear(UserEvent::PageLate);
        assert!(run.screen.shown.get());
        let late = ["webview page late, window shown without it window=shown focused=no"];
        assert_eq!(run.log("webview"), late);
        // It is closed before the page comes, and stays closed.
        run.close();
        run.hear(UserEvent::PageLate);
        run.page_comes();
        run.hear(UserEvent::PageLate);
        assert!(!run.screen.shown.get());
        assert_eq!(run.log("webview page late").len(), 1);
    }

    #[test]
    fn a_page_that_stops_halfway_does_not_keep_the_window_away() {
        let mut run = Run::new();
        run.hear(UserEvent::PageLoad {
            generation: 0,
            finished: false,
        });
        assert!(!run.screen.shown.get());
        run.hear(UserEvent::PageLate);
        assert!(run.screen.shown.get());
    }

    #[test]
    fn a_start_without_a_page_is_an_error_and_main_shows_it() {
        let run = Run::with(|start| start.window.no_pages.set(true));
        assert_eq!(run.next, Next::Exit(0));
        assert_eq!(run.log("start failed step=web view code=none").len(), 1);
        assert_eq!(
            run.life.end(0, |_| panic!("the message comes twice")),
            Err(StartupError::Setup("web page"))
        );
    }

    #[test]
    fn a_page_hears_nothing_before_it_listens_and_then_what_was_lost_and_the_song() {
        let mut run = Run::with(|start| {
            start.settings_reset = true;
            start.folders_reset = true;
        });
        for finished in [false, true] {
            run.hear(UserEvent::PageLoad {
                generation: 0,
                finished,
            });
            run.settle();
            assert!(run.screen.page().scripts.borrow().is_empty());
        }
        run.hear(UserEvent::PageListens { generation: 0 });
        run.settle();
        let page = run.screen.page();
        assert_eq!(page.heard("settingsReset"), 1);
        assert_eq!(page.heard("foldersReset"), 1);
        assert_eq!(page.heard("snapshot"), 1);

        // The next page is told of the song, and of the settings and folders no more.
        run.page_dies();
        run.settle();
        let page = run.screen.page();
        assert_eq!(page.generation, 1);
        assert!(page.scripts.borrow().is_empty());
        run.page_comes();
        assert_eq!(page.heard("settingsReset"), 0);
        assert_eq!(page.heard("foldersReset"), 0);
        assert_eq!(page.heard("snapshot"), 1);
    }

    #[test]
    fn every_message_goes_to_the_page_and_to_no_other_document() {
        let mut run = Run::new();
        run.page_comes();
        let page = run.screen.page();
        let two = || UserEvent::Deliver(vec![Outbound::SettingsReset, Outbound::SettingsReset]);
        run.hear(two());
        assert_eq!(page.heard("settingsReset"), 2);
        for other in [None, Some("about:blank"), Some("https://example.com/")] {
            *page.address.borrow_mut() = other.map(str::to_owned);
            run.hear(two());
            assert_eq!(page.heard("settingsReset"), 2, "{other:?}");
        }
    }

    /// What an older page still says is not about the one in the window.
    #[test]
    fn the_pages_events_carry_its_number() {
        let mut run = Run::new();
        run.page_comes();
        run.page_dies();
        for event in [
            UserEvent::PageListens { generation: 0 },
            UserEvent::PageLoad {
                generation: 0,
                finished: true,
            },
            UserEvent::PageProcessEnded { generation: 0 },
        ] {
            run.hear(event);
        }
        run.settle();
        let page = run.screen.page();
        assert_eq!(page.generation, 1);
        assert!(page.scripts.borrow().is_empty(), "it does not listen yet");
        assert_eq!(run.log("webview page loaded").len(), 1);
        assert_eq!(
            run.log("webview process failed"),
            [true, false].map(|current| format!(
                "webview process failed kind=render_exited exit_code=none current={current} window=shown focused=no"
            ))
        );
        // It still has its half a minute to load, all of it again after the window was away, and is made anew after that.
        run.wait(20_000);
        run.close();
        run.click_in_the_dock();
        for pages in [2, 3] {
            run.wait(29_000);
            assert_eq!(run.screen.pages.borrow().len(), pages);
            run.wait(1_000);
            assert_eq!(run.screen.pages.borrow().len(), pages + 1);
        }
        assert_eq!(
            run.log("webview rebuild").last().unwrap(),
            "webview rebuild count=3 reason=load_timeout waited_ms=30000 window=shown focused=yes"
        );
    }

    #[test]
    fn a_page_that_answers_is_left_alone() {
        let mut run = Run::new();
        run.page_comes();
        run.wait(3_600_000);
        assert_eq!(run.screen.pages.borrow().len(), 1);
        assert_eq!(run.screen.page().questions.get(), 1_800);
        assert_eq!(run.log("webview").len(), 1, "only that it has loaded");
    }

    #[test]
    fn a_page_that_answers_late_stays_and_the_log_says_how_late() {
        let mut run = Run::new();
        run.page_comes();
        let page = run.screen.page();
        page.health.set(Health::Stuck);
        run.wait(9_000);
        for answer in page.owed.take() {
            answer("\"hidden\"".into());
        }
        run.settle();
        page.health.set(Health::Well);
        run.wait(60_000);
        assert_eq!(run.screen.pages.borrow().len(), 1);
        assert_eq!(
            run.log("webview slow"),
            ["webview slow answer waited_ms=7000 page=hidden window=shown focused=no"]
        );
    }

    /// Two pages at once would both write to the core, and a new page must not take the listener out of another app.
    #[test]
    fn the_old_page_goes_before_the_new_one_comes() {
        let mut run = Run::new();
        run.page_comes();
        run.hear(UserEvent::WindowTheme(Frame::Light));
        let old = run.screen.page();
        old.health.set(Health::Stuck);
        run.wait(32_000);
        let new = run.screen.page();
        assert!(old.gone.get() && !new.gone.get());
        assert_eq!((new.generation, new.focused), (1, false));
        assert_eq!(new.first_frame, Frame::Light);
        assert!(new.keyboard.get());
        assert_eq!(
            run.log("webview rebuild"),
            ["webview rebuild count=1 reason=unanswered waited_ms=30000 window=shown focused=no"]
        );
        // The core goes on talking while the new page loads.
        run.settle();
        assert!(new.scripts.borrow().is_empty());
        run.page_comes();
        run.wait(600_000);
        assert_eq!(run.screen.pages.borrow().len(), 2);
    }

    #[test]
    fn a_page_that_dies_behind_a_closed_window_is_made_anew_at_once_and_stays_hidden() {
        let mut run = Run::new();
        run.page_comes();
        run.close();
        run.page_dies();
        let page = run.screen.page();
        assert_eq!(page.generation, 1);
        assert_eq!(run.next, Next::Wait, "nobody looks at it");
        run.page_comes();
        assert!(!run.screen.shown.get() && !page.shown.get());
        assert_eq!(page.told(), ["tray-hidden"]);
        assert_eq!(
            run.log("webview rebuild"),
            ["webview rebuild count=1 reason=process_exited window=hidden focused=no"]
        );
    }

    /// It draws nothing then. Only the last place waits for it, and everything else goes out as always.
    #[test]
    fn the_page_of_a_closed_window_gets_the_place_in_the_song_once_that_is_open_again() {
        let mut run = Run::new();
        run.page_comes();
        let page = run.screen.page();
        run.song_is_at(1_000);
        assert_eq!(page.places(), [1_000]);
        run.close();
        run.song_is_at(2_000);
        run.song_is_at(3_000);
        run.hear(UserEvent::Deliver(vec![Outbound::SettingsReset]));
        assert_eq!(page.places(), [1_000]);
        assert_eq!(page.heard("settingsReset"), 1);
        run.click_in_the_dock();
        assert_eq!(page.places(), [1_000, 3_000]);
        run.song_is_at(4_000);
        run.close();
        run.click_in_the_dock();
        assert_eq!(page.places(), [1_000, 3_000, 4_000], "each comes once");
    }

    /// tao does not say that the window is minimized. The beat finds out, or the keyboard that goes and comes with it.
    #[test]
    fn a_minimized_window_holds_the_place_in_the_song_back_like_a_closed_one() {
        let changes = |run: &mut Run, heard: bool| {
            let minimized = !run.screen.minimized.get();
            run.screen.minimized.set(minimized);
            if heard {
                run.window(&WindowEvent::Focused(!minimized));
            } else {
                run.wait(BEAT_MS);
            }
        };
        for (heard, by_the_dock) in [(false, false), (true, false), (false, true)] {
            let mut run = Run::new();
            run.page_comes();
            let page = run.screen.page();
            changes(&mut run, heard);
            run.song_is_at(1_000);
            run.song_is_at(2_000);
            assert!(page.places().is_empty(), "heard={heard}");
            if by_the_dock {
                run.click_in_the_dock();
            } else {
                changes(&mut run, heard);
            }
            assert_eq!(
                page.places(),
                [2_000],
                "heard={heard} by_the_dock={by_the_dock}"
            );
            run.song_is_at(3_000);
            assert_eq!(page.places(), [2_000, 3_000]);
        }
    }

    #[test]
    fn a_page_made_anew_while_nobody_sees_it_does_without_the_place_too() {
        for minimized in [false, true] {
            let mut run = Run::new();
            run.page_comes();
            if minimized {
                run.screen.minimized.set(true);
                run.wait(BEAT_MS);
            } else {
                run.close();
            }
            run.page_dies();
            run.page_comes();
            let page = run.screen.page();
            assert_eq!(page.generation, 1);
            run.song_is_at(1_000);
            assert!(page.places().is_empty(), "minimized={minimized}");
            run.click_in_the_dock();
            assert_eq!(page.places(), [1_000]);
        }
    }

    /// The new one hears first which song is on.
    #[test]
    fn the_place_that_waited_for_a_page_goes_with_it() {
        for made_anew in [false, true] {
            let mut run = Run::new();
            run.page_comes();
            run.close();
            run.song_is_at(1_000);
            let old = run.screen.page();
            run.hear(UserEvent::PageProcessEnded { generation: 0 });
            if made_anew {
                run.wait(0);
                run.hear(UserEvent::PageListens { generation: 1 });
            }
            run.hear(UserEvent::Show);
            assert!(run.screen.shown.get());
            assert_eq!(run.screen.page().generation, u64::from(made_anew));
            for page in [old, run.screen.page()] {
                assert!(page.places().is_empty(), "made_anew={made_anew}");
            }
        }
    }

    /// Making it anew would lose the place the listener comes back to.
    #[test]
    fn a_page_in_a_minimized_window_has_two_minutes_to_answer_and_half_a_minute_once_it_is_back() {
        for comes_back in [false, true] {
            let mut run = Run::new();
            run.page_comes();
            run.screen.page().health.set(Health::Stuck);
            run.screen.minimized.set(true);
            run.wait(100_000);
            run.screen.minimized.set(!comes_back);
            let (more, limit, stands) = if comes_back {
                (32_000, 30_000, "shown")
            } else {
                (22_000, 120_000, "minimized")
            };
            run.wait(more - 1);
            assert_eq!(run.screen.pages.borrow().len(), 1);
            run.wait(1);
            assert_eq!(run.screen.pages.borrow().len(), 2);
            assert_eq!(
                run.log("webview rebuild"),
                [format!(
                    "webview rebuild count=1 reason=unanswered waited_ms={limit} window={stands} focused=no"
                )]
            );
        }
    }

    #[test]
    fn the_fourth_page_in_ten_minutes_waits_and_the_log_says_so_once() {
        let mut run = Run::new();
        for _ in 0..3 {
            run.page_comes();
            run.page_dies();
        }
        run.page_comes();
        let page = run.screen.page();
        page.health.set(Health::Stuck);
        run.wait(100_000);
        // It is still asked, and the answer ends the wait.
        assert_eq!(page.questions.get(), 50);
        page.owed.take()[0]("\"visible\"".into());
        page.health.set(Health::Well);
        run.wait(100_000);
        assert_eq!(page.questions.get(), 100);
        run.page_dies();
        let heard = page.scripts.borrow().len();
        run.settle();
        assert_eq!(page.scripts.borrow().len(), heard, "it is gone");
        run.wait(REBUILD_WINDOW_MS - 201_000);
        assert_eq!(run.screen.pages.borrow().len(), 4);
        assert_eq!(
            run.log("webview rebuild held"),
            [
                "webview rebuild held wait_ms=568000 reason=unanswered waited_ms=30000 window=shown focused=no",
                "webview rebuild held wait_ms=400000 reason=process_exited window=shown focused=no"
            ]
        );
        run.wait(1_000);
        assert_eq!(run.screen.pages.borrow().len(), 5);
    }

    /// The message waits for the listener, so the empty window goes first.
    #[test]
    fn banana_stops_when_no_page_can_be_made_and_its_last_words_are_those_of_windows() {
        let mut run = Run::new();
        run.page_comes();
        run.screen.no_pages.set(true);
        run.page_dies();
        assert_eq!(run.next, Next::Exit(EXIT_FATAL));
        assert_eq!(
            run.log("webview rebuild failed"),
            ["webview rebuild failed count=1, exiting window=shown focused=no"]
        );
        let mut said = String::new();
        let screen = Rc::clone(&run.screen);
        let code = run.life.end(EXIT_FATAL.into(), |message| {
            assert!(!screen.shown.get());
            message.clone_into(&mut said);
        });
        assert_eq!(code, Ok(EXIT_FATAL));
        assert!(said.contains("web view kept failing"), "{said}");
        assert!(include_str!("main.rs").contains(&format!("\"{said}\"")));
    }

    #[test]
    fn every_other_end_is_silent_and_keeps_its_code() {
        for (status, code) in [(0, 0), (20, 20), (256, 1), (-1, 1)] {
            let end = Run::new().life.end(status, |_| panic!("{status}"));
            assert_eq!(end, Ok(code));
        }
    }

    #[test]
    fn the_window_and_its_page_go_away_and_come_back_together() {
        for takes_focus in [true, false] {
            let mut run = Run::with(|start| start.takes_focus = takes_focus);
            run.page_comes();
            let (screen, page) = (Rc::clone(&run.screen), run.screen.page());
            assert_eq!(page.focused, takes_focus);
            run.close();
            assert!(!screen.shown.get() && !page.shown.get());
            assert_eq!(page.told(), ["tray-hidden"]);
            assert_eq!(run.next, Next::Wait, "nobody looks at the page");

            // It was in the Dock when it was closed.
            screen.minimized.set(true);
            let songs = page.heard("snapshot");
            run.wait(600_000);
            run.click_in_the_dock();
            assert!(screen.shown.get() && page.shown.get() && !screen.minimized.get());
            assert_eq!(screen.focused.get(), takes_focus);
            assert!(page.keyboard.get() && !page.in_first_button.get());
            assert_eq!(page.told(), ["tray-hidden", "tray-shown"]);
            assert_eq!(page.heard("snapshot"), songs + 1, "the song may be another");
            assert_eq!(run.next, Next::WakeAt(602_000));
            assert_eq!(page.questions.get(), 0);
            run.wait(600_000);
            assert_eq!(screen.pages.borrow().len(), 1);
        }
    }

    /// The music plays on without the window, unless the listener wants otherwise. Only `Quit` and what macOS itself ends stop
    /// Banana.
    #[test]
    fn closing_the_window_does_not_end_banana() {
        let mut run = Run::new();
        run.page_comes();
        run.close();
        assert_eq!(run.next, Next::Wait);
        run.settle();
        run.hear(UserEvent::Quit);
        assert_eq!(run.next, Next::Exit(0));
    }

    /// tao marks the window as out of full screen at once, and puts this change to its style off until it really is.
    #[test]
    fn full_screen_is_over_when_the_style_put_off_for_its_end_shows() {
        for comes_back in [false, true] {
            let mut run = Run::new();
            run.page_comes();
            let screen = Rc::clone(&run.screen);
            screen.full_screen.set(true);
            run.resized();
            run.close();
            assert!(!screen.full_screen.get(), "it is asked to leave");
            // On its way out it changes its size, and the listener may click again.
            run.resized();
            run.close();
            assert!(screen.shown.get(), "macOS would keep its empty space");
            if comes_back {
                run.click_in_the_dock();
            }
            run.full_screen_ends();
            assert_eq!(screen.shown.get(), comes_back);
            assert_eq!(run.screen.page().shown.get(), comes_back);
            assert_eq!(run.screen.page().keyboard.get(), comes_back);
            assert_eq!(run.next == Next::Wait, !comes_back);
            assert!(run.screen.is_resizable());
        }
    }

    /// The green button, the menu and its keys all end full screen in macOS itself, and Banana only hears of the new size.
    #[test]
    fn the_keyboard_is_in_the_page_again_after_full_screen() {
        let mut run = Run::new();
        run.page_comes();
        let (screen, page) = (Rc::clone(&run.screen), run.screen.page());
        screen.full_screen.set(true);
        run.resized();
        assert!(page.keyboard.get());
        run.full_screen_ends();
        assert!(page.keyboard.get());
        // It has the keyboard, so a click in the Dock leaves that where it was in the page.
        for minimized in [false, true] {
            screen.minimized.set(minimized);
            run.click_in_the_dock();
            assert!(screen.focused.get() && !screen.minimized.get());
            assert!(page.keyboard.get() && !page.in_first_button.get());
        }
    }

    /// The core ignores every further folder request until it hears that the dialog closed, so all of its answer goes
    /// there. A dialog that is let go before that never answers.
    #[test]
    fn the_answer_of_the_folder_dialog_goes_to_the_core_whole() {
        let mut run = Run::new();
        run.page_comes();
        let music = run.scratch.0.join("Music");
        fs::create_dir_all(&music).unwrap();
        let screen = Rc::clone(&run.screen);
        let open = |run: &mut Run, count: usize| {
            run.asks("addFolder", json!({}));
            // One at a time, whoever asks.
            run.hear(UserEvent::PickFolder(Vec::new()));
            assert_eq!(screen.dialogs.borrow().len(), count);
            screen.dialogs.borrow().last().unwrap().clone()
        };
        let (_, dialog) = open(&mut run, 1);
        dialog.close(Some(run.scratch.0.join("nothing")));
        run.settle();
        assert_eq!(run.screen.page().heard("folderRefused"), 1);
        let (_, dialog) = open(&mut run, 2);
        dialog.close(Some(music.clone()));
        run.settle();
        let (roots, dialog) = open(&mut run, 3);
        assert_eq!(roots, [music.to_str().unwrap()]);
        dialog.close(None);
        run.settle();
        open(&mut run, 4);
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

    /// A Soloist that takes no program. The core reads what was picked before it asks this one.
    struct NoSoloist;

    impl SoloistLauncher for NoSoloist {
        fn check(&mut self, _: &Path) -> Result<(), LaunchError> {
            Err(LaunchError::NotFound)
        }

        fn launch(
            &mut self,
            _: &Path,
            _: &[std::ffi::OsString],
            _: bool,
        ) -> Result<Box<dyn Process>, LaunchError> {
            Err(LaunchError::NotFound)
        }
    }

    /// The core asks for Soloist's download only once, until it hears the answer, and the two dialogs don't wait for each
    /// other.
    #[test]
    fn the_answer_of_soloists_dialog_goes_to_the_core() {
        let folder = Scratch::new();
        let data = folder.0.clone();
        let mut run = Run::with(|start| {
            let addons = Addons::with_store(
                data.join("addons"),
                Box::new(MemoryPrefsBackend::default()),
                Box::new(NoPrograms),
                start.core.addon_sink(),
            );
            start.addons = Some(Box::new(
                addons.with_spotify_route(SpotifyRoute::new(&data, Box::new(NoSoloist))),
            ));
        });
        run.page_comes();
        run.settle();
        let screen = Rc::clone(&run.screen);
        let opened = || screen.soloist_dialogs.borrow().len();
        let says = |problem: &str| {
            let problem = format!("\"problem\":\"{problem}\"");
            let scripts = screen.page().scripts.borrow().clone();
            scripts.iter().any(|script| script.contains(&problem))
        };

        run.asks("soloistPick", json!({}));
        run.hear(UserEvent::PickSoloist);
        assert_eq!(opened(), 1);
        // A music folder can be asked for meanwhile.
        run.asks("addFolder", json!({}));
        assert_eq!(screen.dialogs.borrow().len(), 1);

        // Closed without a file: nothing is wrong, and it can be asked for again.
        let dialog = screen.soloist_dialogs.borrow()[0].clone();
        dialog.close(None);
        run.settle();
        assert!(!says("notSoloist"));
        run.asks("soloistPick", json!({}));
        assert_eq!(opened(), 2);

        let other = data.join("other.txt");
        fs::write(&other, "not Soloist").unwrap();
        let dialog = screen.soloist_dialogs.borrow()[1].clone();
        dialog.close(Some(other));
        run.settle();
        assert!(says("notSoloist"));
        run.asks("soloistPick", json!({}));
        assert_eq!(opened(), 3);

        for page in ["download", "key"] {
            run.asks("openSoloistPage", json!({ "page": page }));
        }
        assert_eq!(
            *screen.soloist_pages.borrow(),
            [SoloistPage::Download, SoloistPage::Key]
        );
    }

    /// `LoopDestroyed` is the only event that comes on every way out, Quit in the menu and a log out too.
    #[test]
    fn the_last_save_comes_on_every_way_out() {
        let mut run = Run::new();
        run.page_comes();
        run.asks("setVolume", json!({"percent": 31, "muted": false}));
        let start = Instant::now();
        run.turn(Event::LoopDestroyed);
        // The volume saves itself after a second, so a longer wait would hide that the last save is missing.
        let took = start.elapsed();
        assert!(took < LAST_WORD_LIMIT, "nobody has to be told: {took:?}");
        // Not later: when macOS ends Banana, this is the last thing that it does.
        let saved = run.disk.0.lock().unwrap().clone();
        let saved: Value = serde_json::from_slice(&saved).unwrap();
        assert_eq!(saved["volume"], 31);
        assert!(LAST_SAVE_LIMIT >= Duration::from_secs(3));
    }

    /// The website and the other side of a Mash hear of the end on threads of their own, after the save.
    #[test]
    fn banana_waits_at_its_end_until_everybody_has_heard_of_it() {
        let mut run = Run::new();
        run.page_comes();
        run.send("setVolume", json!({"percent": 31, "muted": false}));
        let telling = run.has_somebody_to_tell();
        let steps = run.disk.1.clone();
        let start = Instant::now();
        let site = thread::spawn(move || {
            // The disk can be slow on a busy Mac.
            while steps.taken().is_empty() && start.elapsed() < LAST_SAVE_LIMIT {
                thread::sleep(Duration::from_millis(5));
            }
            let saved = Instant::now();
            thread::sleep(Duration::from_millis(300));
            steps.note("word");
            drop(telling);
            saved
        });
        run.turn(Event::LoopDestroyed);
        let end = Instant::now();
        assert_eq!(run.disk.1.taken(), ["save", "word"]);
        let saved = site.join().unwrap();
        assert!(end - saved < LAST_WORD_LIMIT, "and no longer");
    }

    #[test]
    fn a_website_that_does_not_answer_holds_the_end_up_for_two_seconds() {
        let mut run = Run::new();
        run.page_comes();
        let telling = run.has_somebody_to_tell();
        let start = Instant::now();
        run.turn(Event::LoopDestroyed);
        let took = start.elapsed();
        assert!(
            took >= LAST_WORD_LIMIT && took < Duration::from_secs(3),
            "{took:?}"
        );
        drop(telling);
    }

    #[test]
    fn the_wait_for_the_website_starts_at_the_save_also_when_the_core_hangs() {
        let (stuck, waits) = mpsc::channel::<()>();
        let mut run = Run::new();
        run.page_comes();
        let telling = run.has_somebody_to_tell();
        run.life.worker = Some(thread::spawn(move || {
            let _ = waits.recv();
        }));
        let start = Instant::now();
        run.turn(Event::LoopDestroyed);
        assert!(start.elapsed() < CORE_END_LIMIT + LAST_WORD_LIMIT / 2);
        drop((stuck, telling));
    }

    /// tao calls the loop for this event without the guard that it has for every other one. Showing the window there can
    /// make macOS call back into the loop, which then waits for itself.
    #[test]
    fn a_click_in_the_dock_is_answered_on_the_next_turn_of_the_loop() {
        let mut run = Run::new();
        run.page_comes();
        run.close();
        run.life.dock_clicked();
        assert!(!run.screen.shown.get());
        run.settle();
        assert!(run.screen.shown.get());
    }

    #[test]
    fn a_window_that_was_never_shown_is_not_brought_up_by_the_dock() {
        let mut run = Run::new();
        run.click_in_the_dock();
        assert!(!run.screen.shown.get(), "it would be empty");
        run.page_comes();
        assert!(run.screen.shown.get());
    }

    #[test]
    fn the_page_gets_its_links_opened_and_its_colors_painted() {
        let mut run = Run::new();
        run.page_comes();
        let page = run.screen.page();
        let link = "https://soundcloud.com/some-artist/some-song";
        run.hear(UserEvent::OpenLink(link.to_owned()));
        assert_eq!(*run.screen.links.borrow(), [link]);
        assert!(run.screen.sign_ins.borrow().is_empty());
        let address = "https://sign-in.example.com/pair?code=ABCD-1234";
        run.hear(UserEvent::OpenSignIn(address.to_owned()));
        assert_eq!(*run.screen.sign_ins.borrow(), [address]);
        assert_eq!(*run.screen.links.borrow(), [link]);
        run.hear(UserEvent::WindowTheme(Frame::Light));
        assert_eq!(
            (run.screen.frame.get(), page.frame.get()),
            (Frame::Light, Frame::Light)
        );
    }

    /// The page only asks. Which folder it is, the window knows (mac.rs).
    #[test]
    fn the_themes_folder_opens_once_for_each_press_and_the_page_names_none() {
        let mut run = Run::new();
        run.page_comes();
        run.asks("openThemesFolder", json!({"path": "/"}));
        assert_eq!(run.screen.themes_folders.get(), 0);
        for presses in 1..=2 {
            run.asks("openThemesFolder", json!({}));
            assert_eq!(run.screen.themes_folders.get(), presses);
        }
    }

    #[test]
    fn a_line_in_the_log_says_how_the_window_stands() {
        let mut run = Run::new();
        run.page_comes();
        let stands = |run: &mut Run| {
            run.hear(UserEvent::PageProcessEnded { generation: 9 });
            let line = run.log("webview process failed").pop().unwrap();
            line.split_once(" window=").unwrap().1.to_owned()
        };
        assert_eq!(stands(&mut run), "shown focused=no");
        run.screen.focused.set(true);
        assert_eq!(stands(&mut run), "shown focused=yes");
        run.screen.minimized.set(true);
        assert_eq!(stands(&mut run), "minimized focused=yes");
        run.close();
        assert_eq!(stands(&mut run), "hidden focused=yes");
    }

    #[test]
    fn the_loop_wakes_up_for_whoever_asks_for_it_first() {
        let (soon, later) = (Next::WakeAt(300), Next::WakeAt(2_000));
        assert_eq!(later.no_later_than(Some(300)), soon);
        assert_eq!(soon.no_later_than(Some(2_000)), soon);
        assert_eq!(Next::Wait.no_later_than(Some(300)), soon);
        for next in [Next::Wait, soon, Next::Exit(7)] {
            assert_eq!(next.no_later_than(None), next, "nobody else asks");
        }
        assert_eq!(Next::Exit(7).no_later_than(Some(300)), Next::Exit(7));
    }

    #[test]
    fn the_loop_sleeps_until_the_next_beat_or_ends() {
        let start = Instant::now();
        let flow = |next: Next| next.control_flow(start);
        assert_eq!(flow(Next::Wait), ControlFlow::Wait);
        let beat = start + Duration::from_secs(2);
        assert_eq!(flow(Next::WakeAt(2_000)), ControlFlow::WaitUntil(beat));
        assert_eq!(flow(Next::Exit(0)), ControlFlow::Exit);
        assert_eq!(flow(Next::Exit(7)), ControlFlow::ExitWithCode(7));
    }

    /// All of [`Lifecycle`], with a window and pages that only a test sees.
    mod with_a_window_of_its_own {
        use super::*;
        use crate::config::INITIAL_URL;
        use banana_core::ids::EntryId;
        use banana_host::HostMode;
        use serde_json::Value;
        use std::{
            cell::{Cell, RefCell},
            fs,
            path::PathBuf,
            rc::Rc,
            sync::{
                atomic::{AtomicUsize, Ordering},
                mpsc,
            },
            thread::JoinHandle,
        };
        use tao::dpi::{PhysicalPosition, PhysicalSize};

        /// What a test sees of a page.
        #[derive(Default)]
        struct Sheet {
            generation: u64,
            shown: Cell<bool>,
            keyboard: Cell<bool>,
            /// What ran in it, without the check around it.
            scripts: RefCell<Vec<String>>,
        }

        impl Sheet {
            /// The places in the song that it got, in order.
            fn places(&self) -> Vec<u64> {
                let place = |script: &String| {
                    let message = script.strip_prefix("window.__bananaReceive(")?;
                    let message: Value = serde_json::from_str(message.strip_suffix(");")?).unwrap();
                    (message["op"] == "position")
                        .then(|| message["payload"]["position_ms"].as_u64().unwrap())
                };
                self.scripts.borrow().iter().filter_map(place).collect()
            }

            /// What the window told it of itself, in order.
            fn told(&self) -> Vec<String> {
                let name = |script: &String| {
                    let event = script.strip_prefix("document.dispatchEvent(new Event('banana:")?;
                    event.strip_suffix("'))").map(str::to_owned)
                };
                self.scripts.borrow().iter().filter_map(name).collect()
            }
        }

        struct FakePage(Rc<Sheet>);

        impl Page for FakePage {
            fn run(&self, script: &str) {
                let checked = format!("if (window.location.href === \"{INITIAL_URL}\") {{ ");
                let script = script.strip_prefix(&checked);
                let script = script.and_then(|script| script.strip_suffix(" }"));
                let script = script.expect("the page checks its address first");
                self.0.scripts.borrow_mut().push(script.to_owned());
            }

            fn ask(&self, _: &str, answer: impl Fn(String) + Send + 'static) {
                answer("\"visible\"".into());
            }

            fn address(&self) -> Option<String> {
                Some(INITIAL_URL.to_owned())
            }

            fn show(&self, shown: bool) {
                self.0.shown.set(shown);
                // What is hidden loses the keyboard, and does not get it back by itself.
                self.0.keyboard.set(self.0.keyboard.get() && shown);
            }

            fn focus_here(&self) {
                if self.0.shown.get() {
                    self.0.keyboard.set(true);
                }
            }

            fn paint(&self, _: Frame) -> wry::Result<()> {
                Ok(())
            }
        }

        /// What a test sees of the window, which keeps the habits of tao's.
        #[derive(Default)]
        struct Screen {
            shown: Cell<bool>,
            minimized: Cell<bool>,
            frame: Cell<Frame>,
            /// What tao says of full screen. It takes the request for the deed.
            full_screen: Cell<bool>,
            fixed_size: Cell<bool>,
            /// The change to that which tao holds back while the window is in full screen.
            fixed_later: Cell<Option<bool>>,
            /// It is still on its way into full screen. Until it is there, tao only notes that it is asked to leave.
            entering: Cell<bool>,
            /// How often it was asked to leave full screen.
            asked_out: Cell<u32>,
            /// Whether there is a mini window, whether it has the page, and whether it stays above other windows.
            mini_made: Cell<bool>,
            mini: Cell<bool>,
            on_top: Cell<bool>,
            /// The page can't move to another window any more.
            no_mini: Cell<bool>,
            /// How often the open mini player was asked to keep its place for the next start.
            remembered: Cell<u32>,
            pages: RefCell<Vec<Rc<Sheet>>>,
        }

        impl Screen {
            /// The page that was made last.
            fn page(&self) -> Rc<Sheet> {
                Rc::clone(self.pages.borrow().last().unwrap())
            }
        }

        /// Which window tao tells of.
        #[derive(Clone, Copy, Debug, PartialEq)]
        enum Which {
            Bananas,
            Mini,
            Another,
        }

        impl From<WindowId> for Which {
            fn from(_: WindowId) -> Self {
                Self::Another
            }
        }

        impl Window for Rc<Screen> {
            type Page = FakePage;
            type Id = Which;

            fn id(&self) -> Which {
                Which::Bananas
            }

            fn mini_id(&self) -> Option<Which> {
                self.mini_made.get().then_some(Which::Mini)
            }

            fn is_mini(&self) -> bool {
                self.mini.get()
            }

            fn apply(
                &mut self,
                page: &FakePage,
                mode: WindowMode,
                shown: bool,
            ) -> Result<(), &'static str> {
                if mode.mini != self.mini.get() {
                    if self.no_mini.get() {
                        return Err("no mini window");
                    }
                    let out = !self.full_screen.get() && self.fixed_later.get().is_none();
                    assert!(out, "macOS would keep the empty space");
                    self.mini_made.set(true);
                    self.mini.set(mode.mini);
                    page.focus_here();
                    self.shown.set(shown);
                    self.minimized.set(self.minimized.get() && !shown);
                }
                self.on_top.set(mode.mini && mode.on_top);
                Ok(())
            }

            fn remember_place(&mut self) {
                let open = u32::from(self.mini.get());
                self.remembered.set(self.remembered.get() + open);
            }

            fn make_page(&self, generation: u64, _: bool, _: Frame) -> wry::Result<FakePage> {
                let page = Rc::new(Sheet {
                    generation,
                    shown: Cell::new(true),
                    ..Sheet::default()
                });
                self.pages.borrow_mut().push(Rc::clone(&page));
                Ok(FakePage(page))
            }

            fn show(&self, shown: bool) {
                self.shown.set(shown);
            }

            fn leave(&self) {
                self.shown.set(false);
            }

            fn restore(&self) {
                self.minimized.set(false);
            }

            fn focus(&self) {}

            fn paint(&self, frame: Frame) {
                self.frame.set(frame);
            }

            fn is_minimized(&self) -> bool {
                self.minimized.get()
            }

            fn is_focused(&self) -> bool {
                false
            }

            fn is_full_screen(&self) -> bool {
                self.full_screen.get()
            }

            fn leave_full_screen(&self) {
                self.asked_out.set(self.asked_out.get() + 1);
                self.full_screen.set(self.entering.get());
            }

            fn is_resizable(&self) -> bool {
                !self.fixed_size.get()
            }

            /// tao takes the keyboard with every change of the style.
            fn set_resizable(&self, resizable: bool) {
                if self.full_screen.get() {
                    self.fixed_later.set(Some(!resizable));
                } else {
                    self.fixed_size.set(!resizable);
                    self.page().keyboard.set(false);
                }
            }

            fn pick_folder(
                &self,
                _: Vec<String>,
                _: impl Fn() + Send + Sync + 'static,
            ) -> FolderPicker {
                unreachable!("no test here opens a dialog")
            }

            fn pick_soloist(&self, _: impl Fn() + Send + Sync + 'static) -> FolderPicker {
                unreachable!("no test here opens a dialog")
            }

            fn open_soloist_page(&mut self, _: SoloistPage) -> io::Result<()> {
                Ok(())
            }

            fn open_link(&mut self, _: &str) -> io::Result<()> {
                Ok(())
            }

            fn open_sign_in(&mut self, _: &str) -> io::Result<()> {
                unreachable!("the add-ons have tests of their own")
            }
            fn open_themes_folder(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        /// Banana's loop as `mac.rs` runs it, with a clock that a test moves. The core is real, and nobody hears it.
        struct Run {
            life: Lifecycle<Rc<Screen>>,
            next: Next,
            screen: Rc<Screen>,
            clock: Rc<Cell<u64>>,
            events: mpsc::Receiver<UserEvent>,
            core: Option<(CoreHandle, JoinHandle<()>)>,
            dir: PathBuf,
        }

        impl Drop for Run {
            fn drop(&mut self) {
                if let Some((core, worker)) = self.core.take() {
                    let _ = core.shutdown();
                    let _ = worker.join();
                }
                let _ = fs::remove_dir_all(&self.dir);
            }
        }

        impl Run {
            /// Banana with its page in the window, on the screen.
            fn new() -> Self {
                static NEXT: AtomicUsize = AtomicUsize::new(0);
                let (process, number) = (std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
                let dir = std::env::temp_dir().join(format!("banana-life-{process}-{number}"));
                fs::create_dir_all(&dir).unwrap();
                let (core, worker) = CoreHandle::spawn(HostMode::Demo, |_| true, |_| {}).unwrap();
                let (sender, events) = mpsc::channel();
                let (screen, clock) = (Rc::<Screen>::default(), Rc::<Cell<u64>>::default());
                let (diag, now) = (DiagLog::new(&dir), Rc::clone(&clock));
                let life = Lifecycle::new(Start {
                    window: Rc::clone(&screen),
                    frame: Frame::Dark,
                    keep_playing_when_closed: true,
                    takes_focus: true,
                    settings_reset: false,
                    folders_reset: false,
                    core: core.clone(),
                    worker: None,
                    addons: None,
                    start_log: StartLog::new(diag.clone()),
                    diag,
                    late: None,
                    send: Arc::new(move |event| {
                        let _ = sender.send(event);
                    }),
                    now_ms: Box::new(move || now.get()),
                });
                let mut run = Self {
                    life,
                    next: Next::Wait,
                    screen,
                    clock,
                    events,
                    core: Some((core, worker)),
                    dir,
                };
                run.turn(Event::NewEvents(StartCause::Init));
                run.page_comes();
                run
            }

            fn turn(&mut self, event: Event<'_, UserEvent>) {
                self.next = self.life.turn(event);
            }

            fn hear(&mut self, event: UserEvent) {
                self.turn(Event::UserEvent(event));
            }

            /// The page that was made last loads and listens.
            fn page_comes(&mut self) {
                let generation = self.screen.page().generation;
                let load = |finished| UserEvent::PageLoad {
                    generation,
                    finished,
                };
                self.hear(load(false));
                self.hear(UserEvent::PageListens { generation });
                self.hear(load(true));
            }

            /// The process of the page in the window ends, and the loop goes on at once.
            fn page_dies(&mut self) {
                let generation = self.screen.page().generation;
                self.hear(UserEvent::PageProcessEnded { generation });
                self.wait(0);
            }

            /// The core says how far the song is, in milliseconds.
            fn song_is_at(&mut self, position_ms: u32) {
                self.hear(UserEvent::Deliver(vec![Outbound::Position {
                    entry: EntryId::from_raw(1),
                    position_ms,
                    age_ms: 0,
                }]));
            }

            /// The page goes into its mini player or leaves it.
            fn mode(&mut self, mini: bool, on_top: bool) {
                self.hear(UserEvent::WindowMode(WindowMode { mini, on_top }));
            }

            /// Which window has the page, and whether it is on the screen.
            fn stands(&self) -> (Which, bool) {
                let which = if self.screen.mini.get() {
                    Which::Mini
                } else {
                    Which::Bananas
                };
                (which, self.screen.shown.get())
            }

            /// The lines in the log file that start like this.
            fn logged(&self, start: &str) -> usize {
                let text = fs::read_to_string(DiagLog::new(&self.dir).path()).unwrap_or_default();
                let lines = text.lines().filter_map(|line| line.split_once(' '));
                lines.filter(|(_, line)| line.starts_with(start)).count()
            }

            /// An event of a window, which only tao can put in a whole one, and the end of that round of the loop.
            fn window(&mut self, which: Which, event: &WindowEvent<'_>) {
                self.life.window_event(&which, event);
                self.turn(Event::MainEventsCleared);
            }

            fn close(&mut self) {
                self.window(Which::Bananas, &WindowEvent::CloseRequested);
            }

            fn resized(&mut self, which: Which) {
                let size = PhysicalSize::new(1_366, 860);
                self.window(which, &WindowEvent::Resized(size));
            }

            fn moved(&mut self, which: Which) {
                self.window(which, &WindowEvent::Moved(PhysicalPosition::new(0, 0)));
            }

            fn focused(&mut self) {
                self.window(Which::Bananas, &WindowEvent::Focused(true));
            }

            fn click_in_the_dock(&mut self) {
                self.life.dock_clicked();
                self.hear_all();
            }

            fn hear_all(&mut self) {
                while let Ok(event) = self.events.try_recv() {
                    self.hear(event);
                }
            }

            /// tao gives the window the style that it held back.
            fn style_comes(&self) {
                let screen = &self.screen;
                screen.entering.set(false);
                screen.full_screen.set(false);
                screen.set_resizable(!screen.fixed_later.take().unwrap_or(false));
            }

            /// macOS gives up on the way into full screen. tao puts everything back and tells nobody.
            fn full_screen_fails(&mut self) {
                self.style_comes();
            }

            /// The window is out of full screen.
            fn full_screen_ends(&mut self) {
                self.style_comes();
                self.resized(Which::Bananas);
            }

            /// Lets time go by. Like tao it runs the loop only when it was asked to, and for what comes in meanwhile.
            fn wait(&mut self, ms: u64) {
                let end = self.clock.get() + ms;
                while let Next::WakeAt(at) = self.next
                    && at <= end
                {
                    self.clock.set(self.clock.get().max(at));
                    self.turn(Event::NewEvents(StartCause::Poll));
                    assert_ne!(self.next, Next::WakeAt(at), "it never sleeps");
                    self.hear_all();
                }
                self.clock.set(end);
            }
        }

        /// No new size comes then, and the window would wait for one for good.
        #[test]
        fn a_window_that_never_got_into_full_screen_still_does_what_it_was_asked_for() {
            let beat = |run: &mut Run| run.wait(BEAT_MS);
            let moved = |run: &mut Run| run.moved(Which::Bananas);
            let signs: [fn(&mut Run); 3] = [beat, moved, Run::focused];
            for sign in signs {
                let mut run = Run::new();
                assert!(run.screen.shown.get());
                run.screen.entering.set(true);
                run.screen.full_screen.set(true);
                run.close();
                sign(&mut run);
                assert!(run.screen.shown.get());
                run.full_screen_fails();
                sign(&mut run);
                assert!(!run.screen.shown.get() && run.screen.is_resizable());
                run.click_in_the_dock();
                assert!(run.screen.shown.get() && run.screen.page().keyboard.get());
                // The next time it is asked anew.
                run.screen.full_screen.set(true);
                run.close();
                assert_eq!(run.screen.asked_out.get(), 2);
                run.full_screen_ends();
                assert!(!run.screen.shown.get());
            }
        }

        /// Asked a second time, tao would no longer put the style off, and the window would go away while it is still in there.
        #[test]
        fn nothing_that_happens_on_the_way_out_of_full_screen_ends_the_wait_early() {
            for reopened in [false, true] {
                let mut run = Run::new();
                run.screen.full_screen.set(true);
                run.close();
                if reopened {
                    run.click_in_the_dock();
                    run.close();
                }
                run.wait(3 * BEAT_MS);
                run.moved(Which::Bananas);
                run.focused();
                run.resized(Which::Bananas);
                assert!(run.screen.shown.get());
                assert_eq!(run.screen.fixed_later.get(), Some(true));
                assert_eq!(run.screen.asked_out.get(), 1);
                run.full_screen_ends();
                assert!(!run.screen.shown.get() && run.screen.is_resizable());
            }
        }

        /// The green button, the menu and its keys all end full screen in macOS itself, and Banana only hears of the new size.
        #[test]
        fn the_keyboard_is_in_the_page_again_after_full_screen() {
            let mut run = Run::new();
            run.screen.full_screen.set(true);
            run.resized(Which::Bananas);
            assert!(run.screen.page().keyboard.get());
            run.full_screen_ends();
            assert!(run.screen.page().keyboard.get());
            // Without a new size as well, for a listener who has changed their mind on the way.
            run.screen.full_screen.set(true);
            run.close();
            run.click_in_the_dock();
            run.full_screen_fails();
            run.moved(Which::Bananas);
            assert!(run.screen.shown.get() && run.screen.page().keyboard.get());
        }

        #[test]
        fn the_page_moves_into_the_mini_window_and_back_and_the_pin_counts_only_there() {
            let mut run = Run::new();
            run.hear(UserEvent::WindowTheme(Frame::Light));
            run.screen.frame.set(Frame::Dark);
            for on_top in [true, false] {
                run.mode(true, on_top);
                assert_eq!(run.stands(), (Which::Mini, true));
                assert_eq!(run.screen.on_top.get(), on_top);
                assert_eq!(run.screen.frame.get(), Frame::Light, "the new window too");
                run.mode(true, !on_top);
                assert_eq!(run.screen.on_top.get(), !on_top);
                assert!(run.screen.page().keyboard.get());
                run.mode(false, false);
                assert_eq!(run.stands(), (Which::Bananas, true));
                assert!(!run.screen.on_top.get() && run.screen.page().keyboard.get());
            }
            assert!(run.screen.page().told().is_empty(), "the page knows");
            assert_eq!(run.screen.pages.borrow().len(), 1);
        }

        #[test]
        fn a_page_without_a_mini_window_goes_back_to_the_full_one() {
            let mut run = Run::new();
            run.screen.no_mini.set(true);
            run.mode(true, true);
            assert_eq!(run.stands(), (Which::Bananas, true));
            assert_eq!(run.screen.page().told(), ["close-mini"]);
            assert_eq!(run.logged("mini player failed"), 1);
            // The red button closes the window as always.
            run.close();
            assert_eq!(run.stands(), (Which::Bananas, false));
        }

        #[test]
        fn a_mini_window_that_the_page_cannot_leave_keeps_its_mini_player() {
            let mut run = Run::new();
            run.mode(true, true);
            run.screen.no_mini.set(true);
            run.window(Which::Mini, &WindowEvent::CloseRequested);
            assert_eq!(run.stands(), (Which::Mini, true));
            assert_eq!(run.screen.page().told(), ["open-mini"]);
        }

        #[test]
        fn from_full_screen_the_page_moves_once_the_window_is_out_of_there() {
            for asks in 1..=2 {
                let mut run = Run::new();
                run.screen.full_screen.set(true);
                // The fake window does not let the page move before the end.
                for _ in 0..asks {
                    run.mode(true, true);
                    assert_eq!(run.stands(), (Which::Bananas, true));
                }
                run.wait(BEAT_MS);
                assert_eq!(run.stands(), (Which::Bananas, true));
                assert_eq!(run.screen.asked_out.get(), 1);
                run.full_screen_ends();
                assert_eq!(run.stands(), (Which::Mini, true));
                assert!(run.screen.on_top.get() && run.screen.is_resizable());
                assert!(run.screen.page().keyboard.get());
                assert!(run.screen.page().told().is_empty());
                run.mode(false, false);
                assert_eq!(run.stands(), (Which::Bananas, true));
            }
        }

        /// macOS can also give up on the way in, and says nothing of it.
        #[test]
        fn the_page_does_not_wait_for_good_when_the_window_never_got_into_full_screen() {
            let mut run = Run::new();
            run.screen.entering.set(true);
            run.screen.full_screen.set(true);
            run.mode(true, false);
            run.full_screen_fails();
            run.wait(BEAT_MS);
            assert_eq!(run.stands(), (Which::Mini, true));
            assert!(run.screen.is_resizable());
        }

        #[test]
        fn a_mini_player_that_ends_on_the_way_out_of_full_screen_leaves_the_window_as_it_is() {
            for by_the_window in [false, true] {
                let mut run = Run::new();
                run.screen.full_screen.set(true);
                run.mode(true, true);
                if by_the_window {
                    run.close();
                    assert_eq!(run.screen.page().told(), ["close-mini"]);
                } else {
                    run.mode(false, false);
                }
                run.full_screen_ends();
                assert_eq!(run.stands(), (Which::Bananas, true));
                assert!(run.screen.is_resizable());
                // Both work as before.
                run.screen.full_screen.set(true);
                run.mode(true, false);
                assert_eq!(run.screen.asked_out.get(), 2);
                run.full_screen_ends();
                assert_eq!(run.stands(), (Which::Mini, true));
            }
        }

        #[test]
        fn a_window_closed_in_full_screen_stays_closed_when_the_page_goes_mini_meanwhile() {
            let mut run = Run::new();
            run.screen.full_screen.set(true);
            run.close();
            run.mode(true, true);
            run.full_screen_ends();
            assert_eq!(run.stands(), (Which::Mini, false));
            run.click_in_the_dock();
            assert_eq!(run.stands(), (Which::Mini, true));
        }

        #[test]
        fn the_red_button_ends_the_mini_player_and_the_music_plays_on() {
            let mut run = Run::new();
            run.mode(true, true);
            for _ in 0..2 {
                // A second press can still be on its way when the window is gone.
                run.window(Which::Mini, &WindowEvent::CloseRequested);
                assert_eq!(run.stands(), (Which::Bananas, true));
            }
            let page = run.screen.page();
            assert_eq!(page.told(), ["close-mini"]);
            run.song_is_at(61_000);
            assert_eq!(page.places().last(), Some(&61_000));
            run.close();
            assert_eq!(run.stands(), (Which::Bananas, false));
            assert_eq!(page.told(), ["close-mini", "tray-hidden"]);
        }

        /// tao tells of the size and the place of each window. Those of the small one say nothing of full screen.
        #[test]
        fn what_the_mini_window_does_is_not_taken_for_the_main_one() {
            let mut run = Run::new();
            run.mode(true, true);
            run.mode(false, false);
            run.screen.full_screen.set(true);
            run.close();
            let screen = &run.screen;
            screen.fixed_size.set(screen.fixed_later.take().unwrap());
            run.resized(Which::Mini);
            run.moved(Which::Mini);
            assert!(run.screen.shown.get() && !run.screen.is_resizable());
            run.resized(Which::Bananas);
            assert!(!run.screen.shown.get());
        }

        #[test]
        fn a_minimized_mini_player_holds_the_place_in_the_song_back_and_returns_from_the_dock() {
            let mut run = Run::new();
            run.mode(true, true);
            let page = run.screen.page();
            run.screen.minimized.set(true);
            run.window(Which::Mini, &WindowEvent::Focused(false));
            run.song_is_at(61_000);
            assert!(!page.places().contains(&61_000));
            run.click_in_the_dock();
            assert_eq!(run.stands(), (Which::Mini, true));
            assert!(!run.screen.minimized.get() && run.screen.on_top.get());
            assert_eq!(page.places().last(), Some(&61_000));
            assert_eq!(page.told(), ["tray-shown"]);
            // The full window is in sight at once, also when the mini one was not.
            run.screen.minimized.set(true);
            run.window(Which::Mini, &WindowEvent::Focused(false));
            run.song_is_at(62_000);
            run.mode(false, false);
            assert_eq!(run.stands(), (Which::Bananas, true));
            assert_eq!(page.places().last(), Some(&62_000));
        }

        #[test]
        fn a_page_that_was_made_anew_gets_the_full_window() {
            let mut run = Run::new();
            run.mode(true, true);
            run.page_dies();
            assert_eq!(run.screen.pages.borrow().len(), 2);
            let generation = run.screen.page().generation;
            let load = |finished| UserEvent::PageLoad {
                generation,
                finished,
            };
            run.hear(load(false));
            assert_eq!(run.stands(), (Which::Bananas, true));
            // The listener is quicker than the rest of the page.
            run.mode(true, false);
            run.hear(UserEvent::PageListens { generation });
            run.hear(load(true));
            assert_eq!(run.stands(), (Which::Mini, true));
        }

        /// Closing it is no way out of Banana, whichever window has the page then.
        #[test]
        fn closing_the_mini_player_or_a_window_that_is_not_known_never_ends_banana() {
            let mut run = Run::new();
            run.window(Which::Another, &WindowEvent::CloseRequested);
            assert_eq!(run.stands(), (Which::Bananas, true));
            run.mode(true, false);
            run.window(Which::Another, &WindowEvent::CloseRequested);
            assert_eq!(run.stands(), (Which::Mini, true));
            run.window(Which::Mini, &WindowEvent::CloseRequested);
            assert_eq!(run.stands(), (Which::Bananas, true));
            assert!(!matches!(run.next, Next::Exit(_)));
        }

        #[test]
        fn a_mini_player_that_is_open_at_the_end_keeps_its_place_for_the_next_start() {
            for (mini, remembered) in [(true, 1), (false, 0)] {
                let mut run = Run::new();
                run.mode(mini, false);
                run.turn(Event::LoopDestroyed);
                assert_eq!(run.screen.remembered.get(), remembered);
                assert!(!run.stands().1, "and is off the screen");
            }
        }

        /// Also with "Keep playing when closed" off, where closing the main window ends Banana.
        #[test]
        fn closing_the_mini_player_never_ends_banana() {
            let mut run = Run::new();
            run.hear(keep_playing(false));
            for closed in [Which::Mini, Which::Bananas] {
                run.mode(true, false);
                let exit = run.life.window_event(&closed, &WindowEvent::CloseRequested);
                assert_eq!((exit, run.stands()), (None, (Which::Bananas, true)));
            }
            let exit = (run.life).window_event(&Which::Another, &WindowEvent::CloseRequested);
            assert_eq!((exit, run.stands()), (None, (Which::Bananas, true)));
            let exit = (run.life).window_event(&Which::Bananas, &WindowEvent::CloseRequested);
            assert_eq!(exit, Some(0));
        }

        /// SoundCloud's player has a window too, which nobody sees, and tao tells of it in the same way.
        #[test]
        fn what_another_window_does_changes_nothing_for_banana_s_own() {
            for mini in [false, true] {
                let mut run = Run::new();
                run.resized(Which::Another);
                assert_eq!(run.stands(), (Which::Bananas, true));
                // The player's page is made while Banana's window is on its way out of full screen.
                run.screen.full_screen.set(true);
                if mini {
                    run.mode(true, false);
                } else {
                    run.close();
                }
                run.style_comes();
                run.resized(Which::Another);
                run.moved(Which::Another);
                run.window(Which::Another, &WindowEvent::Focused(true));
                assert_eq!(run.stands(), (Which::Bananas, true));
                assert!(!run.screen.is_resizable());
                run.resized(Which::Bananas);
                let then = if mini { Which::Mini } else { Which::Bananas };
                assert_eq!(run.stands(), (then, mini));
                assert!(run.screen.is_resizable());
            }
        }

        /// Only tao can make the event that holds one of a window, so this reads the code. A close can also end Banana.
        #[test]
        fn the_loop_says_which_window_an_event_is_about() {
            let code = include_str!("mac_window.rs").split("#[cfg(test)]").next();
            let code: Vec<_> = code.unwrap().split_whitespace().collect();
            assert!(code.join(" ").contains(
                "Event::WindowEvent { window_id, event, .. } => exit = self.window_event(&window_id.into(), &event),"
            ));
        }
    }

    /// Only tao can make the first event, the core has no answer yet to the next one, and the rest needs a real page.
    /// So this reads the code.
    #[test]
    fn what_a_test_cannot_send_or_see_is_passed_on_too() {
        let code = include_str!("mac_window.rs").split("#[cfg(test)]").next();
        let lines = code.unwrap().lines();
        let lines = lines.filter_map(|line| line.split("//").next());
        let code: Vec<_> = lines.flat_map(str::split_whitespace).collect();
        let code = code.join(" ");
        for words in [
            "Event::Reopen { .. } => self.dock_clicked()",
            "core.window_closed()",
            "self.evaluate_script(script)",
            "self.evaluate_script_with_callback(question, answer)",
            "self.url().ok()",
            "self.set_visible(shown)",
            "self.focus()",
            "self.set_background_color(frame.background())",
        ] {
            assert!(code.contains(words), "{words}");
        }
    }
}
