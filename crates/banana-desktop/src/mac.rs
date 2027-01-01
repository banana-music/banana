//! Banana's window on macOS: its own event loop, the window, the page in it and the core behind them. The page gets its
//! files from memory and its messages go to the core once they are checked, as on Windows.
//!
//! SoundCloud plays from a link, in a page of its own that nobody sees. The Apple Music helper starts only in builds that
//! include it. Spotify songs can go to Soloist, Spotify's own player, as on Windows. It is shown only beside the add-on for
//! Spotify. The tray of Windows is an icon in the menu bar here, and the buttons in its taskbar are lines in the menu of the
//! Dock. The add-ons run as on Windows, each in a sandbox, and SoundCloud's can ask for its sign-in window.

#[cfg(feature = "cdp-test")]
use banana_desktop::mac_script::TestScript;
use banana_desktop::{
    addons::{
        Addons, EventSink, SignInWindowCommand, covers::Covers, mac_data::close_data_folder,
        mac_launch::SandboxLauncher,
    },
    art::{self, ArtReader, ArtSources, MemoryArt},
    bridge::{IpcBridge, LocalFrame, WindowMode, is_delivery_url},
    config,
    core_thread::{CoreEvent, CoreHandle, CoreMsg, StartupControl},
    diag_log::DiagLog,
    library_worker::{
        ART_DIR_NAME, DiskScanner, Indexes, LibrarySetup, SavedCache, native_engine, saved_roots,
    },
    listener::{self, ListenerData},
    mac_alert,
    mac_app_icon::DockIcon,
    mac_dock_menu::DockMenu,
    mac_folder::FolderPicker,
    mac_links::LinkOpener,
    mac_lock::{self, SingleCopy},
    mac_login::LoginItem,
    mac_menu,
    mac_mini::MiniWindow,
    mac_soundcloud::{SoundCloudEvent, SoundCloudPlayer},
    mac_soundcloud_signin::{SessionFile, SignInEvent, SignInView, SoundCloudSignIn},
    mac_window::{self, Lifecycle, Start, UserEvent, log, log_both},
    media::SystemMediaControls,
    responses::PageFiles,
    shell::{MediaPipeline, StartupError, TrayRoute, route_tray},
    soloist::{KeeperLauncher, SpotifyRoute},
    soundcloud::{
        WidgetEvent, WidgetKey, WidgetSignal, WidgetTransport,
        mac::{WidgetView, clear_folders},
    },
    spotify_address::allowed_navigation,
    start_watch::{StartLog, StartWatch},
    theme_gallery,
    themes::{self, InstalledThemes},
    tray::Tray,
    update_check,
};
use banana_host::HostMode;
use banana_ipc::{BRIDGE_INIT_SCRIPT, OpName, Outbound, PROTOCOL_VERSION, Sender, SoloistPage};
use banana_library::ScanOptions;
use banana_os::{Frame, MediaControls, MediaKey, OsError, TrayAction};
use banana_store::{FileBackend, ListenerStart, Preferences, load_prefs, roots_backend};
use objc2_quartz_core::CATransaction;
use serde::Deserialize;
use serde_json::json;
use std::{
    cell::Cell,
    fmt::Display,
    io,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Instant,
};
#[cfg(any(test, feature = "cdp-test"))]
use tao::event_loop::ControlFlow;
use tao::{
    dpi::LogicalSize,
    event::{Event, StartCause},
    event_loop::{EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget},
    platform::{
        macos::{EventLoopExtMacOS, WindowBuilderExtMacOS},
        run_return::EventLoopExtRunReturn,
    },
    window::{Window, WindowBuilder, WindowId},
};
use wry::{
    BackgroundThrottlingPolicy, NewWindowResponse, PageLoadEvent, WebView, WebViewBuilder,
    WebViewBuilderExtDarwin, http::Request,
};

/// Off in a test run, which opens beside whatever the person at this Mac is doing.
const TAKES_FOCUS: bool = !cfg!(feature = "cdp-test");

/// What becomes of an address the page wants to go to.
#[derive(Debug, PartialEq, Eq)]
enum Destination<'a> {
    /// The page itself.
    Page,
    /// The listener's browser.
    Browser(&'a str),
    Nowhere,
}

fn destination(uri: &str) -> Destination<'_> {
    if config::is_navigation_allowed(uri) {
        Destination::Page
    } else {
        config::external_link(uri).map_or(Destination::Nowhere, Destination::Browser)
    }
}

/// Whether the page may go to `uri`. It goes to its own address once, when it is made, and never again: a page that loads a
/// second time gets the likes and playlists of Banana's start out of WebKit's memory, and would save them over the new ones.
/// A listed link goes to the browser instead.
fn may_go(uri: &str, arrived: &Cell<bool>, open_link: impl FnOnce(String)) -> bool {
    match destination(uri) {
        Destination::Page => !arrived.replace(true),
        Destination::Browser(link) => {
            open_link(link.to_owned());
            false
        }
        Destination::Nowhere => false,
    }
}

/// What the window does for the core, or `None` for what a Mac does not have yet. Every event has its name here: a new
/// one stops the build until somebody decides what it does on a Mac.
fn from_core(event: CoreEvent) -> Option<UserEvent> {
    let soundcloud = |event| Some(UserEvent::SoundCloud(event));
    match event {
        CoreEvent::Deliver(messages) => Some(UserEvent::Deliver(messages)),
        CoreEvent::PickFolder { roots } => Some(UserEvent::PickFolder(roots)),
        CoreEvent::OpenThemesFolder => Some(UserEvent::OpenThemesFolder),
        CoreEvent::Quit => Some(UserEvent::Quit),
        // The listener pressed Open link, or the signed add-on for Last.fm has its own page to show.
        CoreEvent::OpenSignIn(address) => Some(UserEvent::OpenSignIn(address)),
        // The waiting address of the signed add-on for Spotify opens by itself, the same path Open link uses, and only an HTTPS
        // Spotify address does. As on Windows.
        CoreEvent::SignInWindow(Some(info)) if allowed_navigation(&info.url) => {
            Some(UserEvent::OpenSignIn(info.url))
        }
        CoreEvent::SignInWindow(Some(_)) => {
            log("spotify sign-in address refused");
            None
        }
        // The sign-in is over. There is no window to close.
        CoreEvent::SignInWindow(None) => None,
        CoreEvent::OpenReleasePage(version) => {
            update_check::release_page(&version).map(UserEvent::OpenLink)
        }
        CoreEvent::Settings {
            keep_in_tray,
            media_keys,
        } => Some(UserEvent::Settings {
            keep_playing_when_closed: keep_in_tray,
            media_keys,
        }),
        CoreEvent::SoundCloud(commands) => soundcloud(SoundCloudEvent::Commands(commands)),
        CoreEvent::SoundCloudFade(steps) => soundcloud(SoundCloudEvent::Fade(steps)),
        CoreEvent::SoundCloudOutput(output) => soundcloud(SoundCloudEvent::Output(output)),
        CoreEvent::SoundCloudList(request) => soundcloud(SoundCloudEvent::List(request)),
        CoreEvent::SoundCloudSignIn(command) => {
            Some(UserEvent::SoundCloudSignIn(SignInEvent::Command(command)))
        }
        CoreEvent::PickSoloist => Some(UserEvent::PickSoloist),
        // A press in the Soloist guide. It names the page; the address is fixed (config::soloist_page).
        CoreEvent::OpenSoloistPage(page) => Some(UserEvent::OpenSoloistPage(page)),
        #[cfg(feature = "listen-together")]
        CoreEvent::Listen(status) => Some(UserEvent::Listen(status)),
        #[cfg(feature = "accounts")]
        CoreEvent::Account(status) => Some(UserEvent::Account(status)),
    }
}

/// Hands an event of the core to the window with `send`, which gives false once the window is gone. That ends the core.
/// What a Mac does not have yet must not.
fn to_window(event: CoreEvent, send: impl FnOnce(UserEvent) -> bool) -> bool {
    from_core(event).is_none_or(send)
}

/// What the window does for a message that the page sent to it and not to the core.
fn from_page(frame: LocalFrame) -> Option<UserEvent> {
    match frame {
        LocalFrame::Theme(frame) => Some(UserEvent::WindowTheme(frame)),
        LocalFrame::Window(mode) => Some(UserEvent::WindowMode(mode)),
    }
}

/// Whether this copy has an icon in the menu bar. A test run's would stand beside the listener's own, and a click on it would
/// reach the wrong Banana. `asked` is `BANANA_TEST_MENU_BAR_ICON`, for the test that is about the icon.
fn takes_menu_bar_icon(test_run: bool, asked: bool) -> bool {
    !test_run || asked
}

/// The icon in the menu bar. Banana goes on without it when macOS does not give one, as on Windows.
fn menu_bar_icon(
    frame: Frame,
    core: CoreHandle,
    proxy: EventLoopProxy<UserEvent>,
    log: impl FnOnce(&str),
) -> Option<Tray> {
    let tray = Tray::new(
        move |action| {
            if let Some(event) = from_tray(action, &core) {
                let _ = proxy.send_event(event);
            }
        },
        frame == Frame::Christmas,
    );
    tray.map_err(|error| log(&format!("tray unavailable: {error}")))
        .ok()
}

/// Banana's lines in the menu of the Dock. It goes on without them when that menu cannot be had.
fn dock_menu(log: impl FnOnce(&str)) -> Option<DockMenu> {
    DockMenu::new()
        .map_err(|error| log(&format!("dock menu unavailable: {error}")))
        .ok()
}

/// Shuffle and Repeat in the Dock show what is on.
fn follow_in_dock_menu(menu: &DockMenu, event: &UserEvent) {
    let UserEvent::Deliver(messages) = event else {
        return;
    };
    for message in messages {
        if let Outbound::Snapshot(snapshot) = message {
            menu.on_snapshot(snapshot);
        }
    }
}

/// Hands the core what was picked in the menu of that icon or of the Dock. What the window has to do for it comes back.
fn from_tray(action: TrayAction, core: &CoreHandle) -> Option<UserEvent> {
    match route_tray(action) {
        TrayRoute::ShowWindow => Some(UserEvent::Show),
        // The core saves and then ends Banana. Without a core nobody would.
        TrayRoute::Quit => core.quit().is_err().then_some(UserEvent::Quit),
        TrayRoute::Core(action) => {
            let _ = core.tray_action(action);
            None
        }
    }
}

/// Shows the theme of the page in the Dock.
fn follow_in_dock(icon: &mut DockIcon, frame: Frame) {
    if let Err(error) = icon.follow(frame) {
        log(&format!("dock icon error {error}"));
    }
}

/// Shows in the menu bar what plays, and the theme of the page. The errors are fixed names, never the song's.
fn follow_in_menu_bar(tray: &mut Tray, event: &UserEvent) {
    let failed = |error: &str| log(&format!("tray error {error}"));
    match event {
        UserEvent::Deliver(messages) => {
            for message in messages {
                if let Outbound::Snapshot(snapshot) = message {
                    tray.on_snapshot(snapshot).unwrap_or_else(failed);
                }
            }
        }
        UserEvent::WindowTheme(frame) => tray
            .set_christmas(*frame == Frame::Christmas)
            .unwrap_or_else(failed),
        _ => {}
    }
}

/// Whether the page asks for its library or its settings here. It asks as soon as it listens, and never before that.
fn asks_for_its_data(body: &str) -> bool {
    #[derive(Deserialize)]
    struct Message {
        op: OpName,
    }
    serde_json::from_str(body)
        .is_ok_and(|Message { op }| matches!(op, OpName::RequestLibrary | OpName::RequestSettings))
}

/// Takes a message that wry got from a document. It counts only when that document is the page itself, which the bridge sees
/// by the address that came with it. `listens` is false until the page of `generation` listens.
fn receive(
    ipc: &IpcBridge,
    request: &Request<String>,
    core: &CoreHandle,
    generation: u64,
    listens: &Cell<bool>,
    send: impl Fn(UserEvent),
) {
    let source = request.uri().to_string();
    // Before the core gets it, so the window hears of it before the answer comes.
    if !listens.get() && is_delivery_url(&source) && asks_for_its_data(request.body()) {
        listens.set(true);
        send(UserEvent::PageListens { generation });
    }
    ipc.receive_local(&source, request.body(), core, |frame| {
        if let Some(event) = from_page(frame) {
            send(event);
        }
    });
}

/// What the window hears of a load in the page of `generation`. Only the page itself counts, and no other document.
fn page_load(generation: u64, event: &PageLoadEvent, url: &str) -> Option<UserEvent> {
    is_delivery_url(url).then_some(UserEvent::PageLoad {
        generation,
        finished: matches!(event, PageLoadEvent::Finished),
    })
}

/// The add-ons, with their covers in `art`, where the page's pictures are read, and Soloist's route beside them. `None` when
/// none can start here: Banana opens all the same, without them.
fn addons(
    data_dir: &Path,
    launcher: io::Result<SandboxLauncher>,
    sink: EventSink,
    art: Arc<MemoryArt>,
    log: impl FnOnce(&str),
) -> Option<Box<Addons>> {
    match launcher {
        Ok(launcher) => {
            let mut addons = Addons::new(data_dir, Box::new(launcher), sink)
                .with_covers(Covers::new(art))
                .with_sessions(Box::new(SessionFile::new(data_dir)));
            // It only reads what it saved. Without the add-on for Spotify it starts nothing and the page shows nothing of it.
            match KeeperLauncher::new() {
                Ok(soloist) => {
                    addons =
                        addons.with_spotify_route(SpotifyRoute::new(data_dir, Box::new(soloist)));
                }
                Err(error) => log(&format!("soloist is off: {error}")),
            }
            Some(Box::new(addons))
        }
        Err(error) => {
            log(&format!("add-ons are off: {error}"));
            None
        }
    }
}

/// Whether this run takes the media keys. A test run opens beside whatever the person at this Mac listens to, and the keys
/// are for that. `asked` is `BANANA_TEST_MEDIA_KEYS`, for the test that is about the keys.
fn takes_media_keys(test_run: bool, asked: bool) -> bool {
    !test_run || asked
}

/// The song in Control Center and the media keys, which come as events. When macOS does not give them, the log says so and
/// Banana goes on without them.
fn attach_media<C: MediaControls>(
    controls: Result<C, OsError>,
    keys_enabled: bool,
    send: impl Fn(UserEvent) + Send + 'static,
    log: impl FnOnce(&str),
) -> Option<MediaPipeline<C>> {
    let attached = controls.and_then(|controls| {
        // Demo until the core says otherwise, which comes with its settings.
        MediaPipeline::attach(
            controls,
            true,
            Box::new(move |key| send(UserEvent::MediaKey(key))),
        )
    });
    match attached {
        Ok(mut media) => {
            media.set_keys_enabled(keys_enabled);
            Some(media)
        }
        Err(error) => {
            log(&format!("media unavailable error={error:?}"));
            None
        }
    }
}

/// What the page sends when the listener moves the bar under the song. It is the one way to tell the core of a new place.
fn seek_message(position_ms: u32) -> String {
    let message = json!({
        "v": PROTOCOL_VERSION,
        "id": 1,
        "sender": Sender::Ui,
        "op": OpName::SeekCommit,
        "payload": {"position_ms": position_ms}
    });
    message.to_string()
}

/// Shows the core's song in Control Center, and hands the core the media keys and the place that the bar there is moved to.
fn follow_media<C: MediaControls>(
    media: &mut MediaPipeline<C>,
    event: &UserEvent,
    core: &CoreHandle,
    ipc: &IpcBridge,
    now_ms: u64,
) {
    match event {
        UserEvent::Deliver(messages) => {
            for message in messages {
                if let Some(error) = media.on_message(message, now_ms) {
                    log(&format!("media error {error:?}"));
                }
            }
        }
        UserEvent::Settings { media_keys, .. } => media.set_keys_enabled(*media_keys),
        UserEvent::MediaKey(key) => {
            if let Some(TrayRoute::Core(action)) = media.on_key(*key, now_ms).map(route_tray) {
                let _ = core.tray_action(action);
            }
        }
        // Either way the core answers with the song, and Control Center puts its bar where that is.
        UserEvent::MediaSeek(position_ms) => match media.on_seek(*position_ms) {
            Some(position_ms) => {
                ipc.receive(config::INITIAL_URL, &seek_message(position_ms), core);
            }
            None => {
                let _ = core.activate();
            }
        },
        _ => {}
    }
}

/// What the window hears of a signal from the page number `id` of the SoundCloud player. While a song plays there macOS
/// gives the media keys to that page. They are Banana's all the same, so they come as its own do.
fn from_soundcloud(id: u32, signal: WidgetSignal) -> UserEvent {
    match signal {
        WidgetSignal::Event(WidgetEvent::MediaKey { key }) => UserEvent::MediaKey(match key {
            WidgetKey::Play => MediaKey::Play,
            WidgetKey::Pause => MediaKey::Pause,
            WidgetKey::NextTrack => MediaKey::Next,
            WidgetKey::PreviousTrack => MediaKey::Previous,
        }),
        WidgetSignal::Event(WidgetEvent::MediaSeek { position_ms }) => {
            UserEvent::MediaSeek(position_ms)
        }
        signal => UserEvent::SoundCloud(SoundCloudEvent::Signal(id, signal)),
    }
}

/// Opens the page number `id` of the SoundCloud player, in a window that is never shown. What it says comes as events.
fn open_soundcloud(
    id: u32,
    target: &EventLoopWindowTarget<UserEvent>,
    proxy: &EventLoopProxy<UserEvent>,
) -> Option<WidgetView> {
    let proxy = proxy.clone();
    let page = WidgetView::new(target, move |signal| {
        let _ = proxy.send_event(from_soundcloud(id, signal));
    });
    page.map_err(|error| log(&format!("soundcloud player failed: {error:?}")))
        .ok()
}

/// Opens the window for the sign-in to SoundCloud. What its pages say comes as events.
fn open_sign_in(
    target: &EventLoopWindowTarget<UserEvent>,
    proxy: &EventLoopProxy<UserEvent>,
    number: u64,
) -> Result<SignInView, String> {
    let proxy = proxy.clone();
    SignInView::open(target, TAKES_FOCUS, number, move |event| {
        let _ = proxy.send_event(UserEvent::SoundCloudSignIn(event));
    })
}

/// When the loop wakes up. The watch and the test script each ask for a time, and the earlier one counts.
#[cfg(any(test, feature = "cdp-test"))]
fn earlier(watch: ControlFlow, script: ControlFlow) -> ControlFlow {
    match (watch, script) {
        (ControlFlow::WaitUntil(beat), ControlFlow::WaitUntil(question)) => {
            ControlFlow::WaitUntil(beat.min(question))
        }
        _ => script,
    }
}

pub fn run() -> Result<u8, StartupError> {
    let application_support =
        config::base_data_directory().ok_or(StartupError::Setup("application support folder"))?;
    let data_dir = config::app_data_directory(
        &application_support,
        std::env::var_os("BANANA_DATA_DIR").as_deref(),
        cfg!(feature = "cdp-test"),
    );
    alone(&data_dir, |copy, closed| {
        run_in(
            &data_dir,
            apple_base(&application_support, &data_dir),
            copy,
            closed,
        )
    })
}

/// Test builds with a separate data directory keep the helper profile there too.
fn apple_base<'a>(support: &'a Path, data_dir: &'a Path) -> &'a Path {
    if data_dir == config::app_data_directory(support, None, false) {
        support
    } else {
        data_dir
    }
}

/// Calls `run` with the hold on the data folder, which lasts until that is over. When another copy has the folder, this one
/// ends, which is no error. Before `run` the folder is closed to the other users of this Mac. Banana opens also when that
/// failed, so `run` only gets to know of it.
fn alone(
    data_dir: &Path,
    run: impl FnOnce(&SingleCopy, io::Result<()>) -> Result<u8, StartupError>,
) -> Result<u8, StartupError> {
    match mac_lock::acquire(data_dir) {
        Ok(Some(copy)) => run(&copy, close_data_folder(data_dir)),
        Ok(None) => {
            log("banana is already open with this data folder");
            Ok(0)
        }
        Err(error) => {
            log(&format!("single instance check failed: {error}"));
            Err(StartupError::Setup("single instance check"))
        }
    }
}

/// The home folder where Banana may ask macOS to open it at login. A test run gets the one in `BANANA_TEST_HOME` or none, so it
/// never changes what opens for the person at this Mac.
fn login_home(
    test_run: bool,
    asked: Option<PathBuf>,
    home: impl FnOnce() -> Option<PathBuf>,
) -> Option<PathBuf> {
    if test_run { asked } else { home() }
}

/// Opens the log. Whether an earlier run left anything in the folder is looked up first, because the log is one of those
/// things. The page has no profile on disk here. `closed` is how closing the folder went, which was before there was a log.
fn open_log(data_dir: &Path, closed: io::Result<()>) -> DiagLog {
    listener::note_earlier_run(listener::earlier_run(data_dir, false));
    let diag = DiagLog::new(data_dir);
    log_both(&diag, "banana started");
    if let Err(error) = closed {
        log_both(&diag, &format!("data folder not closed to others: {error}"));
    }
    diag
}

/// Banana from its first file to its last. It asks for the hold on the folder because nothing in there may be read or
/// written without it, the log too.
fn run_in(
    data_dir: &Path,
    apple_base: &Path,
    _copy: &SingleCopy,
    closed: io::Result<()>,
) -> Result<u8, StartupError> {
    let diag = open_log(data_dir, closed);
    let start = StartLog::new(diag.clone());
    let proxy_log = diag.clone();
    banana_api::log_proxy_to(move |line| log_both(&proxy_log, line));
    let failed = |step: &'static str, error: &dyn Display| {
        log(&format!("{step} failed: {error}"));
        start.failed(step, "");
    };

    #[cfg(feature = "cdp-test")]
    let mut test_script = TestScript::from_env().map_err(|error| {
        failed("test script", &error);
        StartupError::Setup("test script")
    })?;

    start.step("settings");
    let (prefs_store, prefs, settings_reset) = saved_settings(data_dir);
    let keep_playing_when_closed = prefs.close_to_tray;
    let (library, folders_reset) = saved_library(data_dir, &prefs);
    // One table of the library's files: the scan fills it, and the covers are read through it.
    let indexes = Arc::clone(&library.indexes);
    let (listener, listener_start) = ListenerData::open(data_dir);
    if !matches!(listener_start, ListenerStart::Fresh | ListenerStart::Loaded) {
        log(&format!("listener data start={listener_start:?}"));
    }
    // The page sends its theme once it has loaded. Christmas is known before that, so the window starts in it.
    let start_frame = if listener.starts_in_christmas() {
        Frame::Christmas
    } else {
        Frame::Dark
    };

    let mut event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    event_loop.set_activate_ignoring_other_apps(TAKES_FOCUS);
    // Held to the end of the run: without it the menu bar is empty.
    let _menu = mac_menu::install(&event_loop).map_err(|error| {
        failed("menu bar", &error);
        StartupError::Setup("menu bar")
    })?;
    let proxy = event_loop.create_proxy();
    let late_proxy = proxy.clone();
    let late = StartWatch::spawn(
        diag.clone(),
        move || {
            let _ = late_proxy.send_event(UserEvent::PageLate);
            false
        },
        || {},
    );

    start.step("window");
    let window = WindowBuilder::new()
        .with_title(config::WINDOW_TITLE)
        // The sidebar is a fixed 240 px, so below 720 px the main area gets too narrow to use.
        .with_min_inner_size(LogicalSize::new(720.0, 560.0))
        .with_inner_size(LogicalSize::new(1366.0, 860.0))
        .with_background_color(start_frame.background())
        // A title bar with no color of its own shows the window's. The title is not drawn in it: macOS picks black or
        // white text by its own appearance, which can be the opposite of Banana's theme. Mission Control, the Dock and
        // VoiceOver still name the window.
        .with_titlebar_transparent(true)
        .with_title_hidden(true)
        .with_visible(false)
        .build(&event_loop)
        .map_err(|error| {
            failed("window", &error);
            StartupError::Setup("window")
        })?;

    start.step("media controls");
    // Before the core, so they are there for its first song.
    let mut media = None;
    if takes_media_keys(
        cfg!(feature = "cdp-test"),
        std::env::var_os("BANANA_TEST_MEDIA_KEYS").is_some(),
    ) {
        let (key_proxy, seek_proxy) = (proxy.clone(), proxy.clone());
        media = attach_media(
            SystemMediaControls::new(
                move |position_ms| {
                    let _ = seek_proxy.send_event(UserEvent::MediaSeek(position_ms));
                },
                |line| log_both(&diag, line),
            ),
            prefs.media_keys,
            move |event| {
                let _ = key_proxy.send_event(event);
            },
            |line| log_both(&diag, line),
        );
    }

    start.step("core");
    let transport = WidgetTransport::new(prefs.volume, prefs.muted);
    let memory_art = Arc::new(MemoryArt::default());
    let core_proxy = proxy.clone();
    let apple = banana_desktop::core_thread::apple_side(apple_base, Arc::clone(&memory_art));
    let (core, worker) = CoreHandle::spawn_desktop_with_apple(
        HostMode::Demo,
        prefs,
        Box::new(prefs_store),
        Some(library),
        Some(Arc::clone(&memory_art)),
        apple,
        move |event| to_window(event, |event| core_proxy.send_event(event).is_ok()),
        |_| {},
    )
    .map_err(|error| {
        failed("core", &error);
        StartupError::Setup("core thread")
    })?;
    // Sent before the page exists, so its first document finds the file ready.
    let saved = listener.page();
    let _ = core.send(CoreMsg::Listener(Box::new(listener)));
    // Without it the switch for opening Banana at login stays locked.
    if let Some(item) = LoginItem::for_current_exe(login_home(
        cfg!(feature = "cdp-test"),
        std::env::var_os("BANANA_TEST_HOME").map(PathBuf::from),
        std::env::home_dir,
    )) {
        let _ = core.send(CoreMsg::Startup(StartupControl(Box::new(item))));
    }

    let addons = addons(
        data_dir,
        SandboxLauncher::new(data_dir),
        core.addon_sink(),
        Arc::clone(&memory_art),
        |line| log_both(&diag, line),
    );
    let sources = ArtSources::new(indexes, memory_art);
    let art = ArtReader::spawn(Arc::new(sources), |cover| {
        banana_win32::small_jpeg(cover, art::SMALL_COVER_EDGE)
    })
    .map_err(|error| {
        failed("art reader", &error);
        StartupError::Setup("art reader")
    })?;
    // The gallery asks for nothing until the listener opens it.
    let gallery = theme_gallery::source(&diag)
        .is_some_and(|releases| core.enable_theme_gallery(releases).is_ok());
    let themes = InstalledThemes::new(&themes::read(data_dir), gallery);
    if let Some(releases) = update_check::source(&diag) {
        let _ = core.enable_update_check(releases);
    }
    let files = PageFiles::new(saved, themes, art);

    let (soundcloud_core, soundcloud_proxy) = (core.clone(), proxy.clone());
    let mut soundcloud = SoundCloudPlayer::new(
        transport,
        move |message| {
            let _ = soundcloud_core.send(message);
        },
        diag.clone(),
    );
    let (sign_in_core, sign_in_proxy) = (core.clone(), proxy.clone());
    let mut sign_in = SoundCloudSignIn::new(
        move |message| {
            let _ = sign_in_core.send(message);
        },
        diag.clone(),
    );
    let ipc = Rc::new(IpcBridge::default());
    let screen = Screen {
        window,
        mini: MiniWindow::new(data_dir),
        links: LinkOpener::default(),
        data_dir: data_dir.to_owned(),
        files: Arc::new(files),
        ipc: Rc::clone(&ipc),
        core: core.clone(),
        proxy: proxy.clone(),
    };
    // What the icon in the menu bar and the menu of the Dock need, once the loop runs.
    let mut for_tray = takes_menu_bar_icon(
        cfg!(feature = "cdp-test"),
        std::env::var_os("BANANA_TEST_MENU_BAR_ICON").is_some(),
    )
    .then(|| (core.clone(), proxy.clone(), diag.clone()));
    let mut tray = None;
    let mut dock_icon = DockIcon::default();
    let mut in_dock = None;
    let clock = Instant::now();
    let mut life = Lifecycle::new(Start {
        window: screen,
        frame: start_frame,
        keep_playing_when_closed,
        takes_focus: TAKES_FOCUS,
        settings_reset,
        folders_reset,
        core: core.clone(),
        worker: Some(worker),
        addons,
        diag,
        start_log: start,
        late,
        send: Arc::new(move |event| {
            let _ = proxy.send_event(event);
        }),
        now_ms: Box::new(move || elapsed_ms(clock)),
    });
    let status = event_loop.run_return(|event, target, control_flow| {
        // Before the window, which waits for the last save and more then: Control Center would show a song that no longer plays,
        // and nobody can pick anything in a menu of a Banana that ends.
        if matches!(event, Event::LoopDestroyed) {
            drop(media.take());
            drop(tray.take());
            drop(in_dock.take());
        }
        // Not before the loop's first turn: tray-icon says that an icon made earlier has trouble beside full-screen apps.
        if matches!(event, Event::NewEvents(StartCause::Init))
            && let Some((core, proxy, diag)) = for_tray.take()
        {
            tray = menu_bar_icon(start_frame, core, proxy, |line| log_both(&diag, line));
            // After the icon, which sets the handler for every menu.
            in_dock = dock_menu(|line| log_both(&diag, line));
        }
        // Apart from the icon above, which a test run may not have.
        if matches!(event, Event::NewEvents(StartCause::Init)) {
            follow_in_dock(&mut dock_icon, start_frame);
        }
        // Whatever the page and the window do: the music goes on while the page loads and while the window is closed.
        if let (Some(media), Event::UserEvent(event)) = (&mut media, &event) {
            follow_media(media, event, &core, &ipc, elapsed_ms(clock));
        }
        if let (Some(tray), Event::UserEvent(event)) = (&mut tray, &event) {
            follow_in_menu_bar(tray, event);
        }
        if let Event::UserEvent(UserEvent::WindowTheme(frame)) = &event {
            follow_in_dock(&mut dock_icon, *frame);
        }
        if let (Some(menu), Event::UserEvent(event)) = (&in_dock, &event) {
            follow_in_dock_menu(menu, event);
        }
        // Before the window: at the end of Banana that one waits for the last save, and SoundCloud is silent by then.
        soundcloud.turn(&event, elapsed_ms(clock), |id| {
            open_soundcloud(id, target, &soundcloud_proxy)
        });
        // After both: a song that starts is Banana's in Control Center until it sounds in the page.
        if let Some(media) = &mut media {
            let shows = soundcloud.is_in_control_center();
            if let Some(error) = media.set_page_shows_song(shows, elapsed_ms(clock)) {
                log(&format!("media error {error:?}"));
            }
        }
        sign_in.turn(&event, target, elapsed_ms(clock), |number| {
            open_sign_in(target, &sign_in_proxy, number)
        });
        // A click in the Dock brings the sign-in back too.
        let raise = matches!(event, Event::Reopen { .. }) && sign_in.is_open();
        if let Event::UserEvent(UserEvent::WindowMode(WindowMode { mini: true, .. })) = &event {
            life.window_mut().mini.ensure(target);
        }
        let next = life.turn(event).no_later_than(soundcloud.next_ms());
        let next = next.no_later_than(sign_in.next_ms());
        // After Banana's own window, which has just asked to be shown, so it comes in front of that.
        if raise {
            let raise = SignInEvent::Command(SignInWindowCommand::Raise);
            let _ = sign_in_proxy.send_event(UserEvent::SoundCloudSignIn(raise));
        }
        *control_flow = next.control_flow(clock);
        #[cfg(feature = "cdp-test")]
        if let (Some(script), Some((page, loaded))) = (&mut test_script, life.page()) {
            if loaded {
                script.page_loaded(page);
            }
            let watch = *control_flow;
            script.step(page, control_flow);
            *control_flow = earlier(watch, *control_flow);
        }
    });
    life.end(status, mac_alert::show)
}

/// The saved settings and the file they are in. True when they could not be read: then these are the defaults, and a copy of
/// the file stays for anyone who wants to look, before the next change saves the defaults over it.
fn saved_settings(data_dir: &Path) -> (FileBackend, Preferences, bool) {
    let store = FileBackend::new(data_dir.join(config::PREFS_FILE));
    let (prefs, warning) = load_prefs(&store);
    if warning.is_some() {
        log("settings reset to defaults");
        if store.keep_damaged_copy().is_err() {
            log("settings copy not kept");
        }
    }
    (store, prefs, warning.is_some())
}

/// The library as it was left: its folders and what the last scan found in them. True when the folders could not be read.
fn saved_library(data_dir: &Path, prefs: &Preferences) -> (LibrarySetup, bool) {
    let roots_store = roots_backend(data_dir.join(config::LIBRARY_FILE));
    let (roots, reset) = saved_roots(&roots_store);
    let engine_dir = data_dir.to_owned();
    let library = LibrarySetup {
        roots,
        roots_store: Box::new(roots_store),
        cache: SavedCache::load(data_dir),
        data_dir: data_dir.to_owned(),
        art_dir: data_dir.join(ART_DIR_NAME),
        indexes: Indexes::new(),
        scanner: Arc::new(DiskScanner),
        scan_options: ScanOptions {
            prefer_embedded: prefs.prefer_embedded_art,
        },
        engine: Box::new(move |indexes| native_engine(indexes, &engine_dir)),
    };
    (library, reset)
}

/// The window on the screen, and what a page in it is made from.
struct Screen {
    window: Window,
    /// The other window, which has the page while its mini player is open.
    mini: MiniWindow,
    links: LinkOpener,
    /// Banana's own folder, where the themes folder is.
    data_dir: PathBuf,
    files: Arc<PageFiles>,
    ipc: Rc<IpcBridge>,
    core: CoreHandle,
    proxy: EventLoopProxy<UserEvent>,
}

impl Screen {
    /// The window that has the page.
    fn active(&self) -> &Window {
        self.mini.active_window(&self.window)
    }
}

impl mac_window::Window for Screen {
    type Page = WebView;
    type Id = WindowId;

    fn id(&self) -> WindowId {
        self.window.id()
    }

    fn mini_id(&self) -> Option<WindowId> {
        self.mini.window().map(Window::id)
    }

    fn is_mini(&self) -> bool {
        self.mini.is_active()
    }

    fn apply(&mut self, page: &WebView, mode: WindowMode, shown: bool) -> Result<(), &'static str> {
        self.mini.apply(&self.window, page, mode, shown)
    }

    fn remember_place(&mut self) {
        if self.mini.is_active() {
            self.mini.remember();
        }
    }

    fn make_page(&self, generation: u64, focused: bool, frame: Frame) -> wry::Result<WebView> {
        let (files, ipc, core) = (
            Arc::clone(&self.files),
            Rc::clone(&self.ipc),
            self.core.clone(),
        );
        let (load_proxy, end_proxy) = (self.proxy.clone(), self.proxy.clone());
        let (link_proxy, proxy) = (self.proxy.clone(), self.proxy.clone());
        let (arrived, listens) = (Cell::new(false), Cell::new(false));
        // The page is the main window's whole content. As a view beside others in it, it would miss the Command keys.
        let page = WebViewBuilder::new()
            .with_background_color(frame.background())
            .with_focused(focused)
            .with_incognito(true)
            .with_devtools(false)
            // The page's timers keep running while other windows cover Banana.
            .with_background_throttling(BackgroundThrottlingPolicy::Disabled)
            .with_allow_link_preview(false)
            // macOS asks this first, for every link, so a link for the browser is seen here and not as a new window.
            .with_navigation_handler(move |uri| {
                may_go(&uri, &arrived, |link| {
                    let _ = link_proxy.send_event(UserEvent::OpenLink(link));
                })
            })
            .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
            .with_download_started_handler(|_, _| false)
            .with_asynchronous_custom_protocol(
                config::CUSTOM_SCHEME.into(),
                move |_, request, responder| {
                    files.answer(&request, move |response| responder.respond(response));
                },
            )
            .with_ipc_handler(move |request| {
                receive(&ipc, &request, &core, generation, &listens, |event| {
                    let _ = proxy.send_event(event);
                });
            })
            .with_initialization_script(BRIDGE_INIT_SCRIPT);
        // The Banana account's page script, only in builds with the feature. Before the panel below, which looks for it.
        #[cfg(feature = "accounts")]
        let page = page.with_initialization_script(banana_desktop::account::page_script());
        // Listen together's panel, only in builds with the feature.
        #[cfg(feature = "listen-together")]
        let page = page.with_initialization_script(banana_desktop::listen::panel_script());
        let page = page
            .with_on_page_load_handler(move |event, url| {
                if let Some(event) = page_load(generation, &event, &url) {
                    let _ = load_proxy.send_event(event);
                }
            })
            // Told at once. The watch would notice it too, only later.
            .with_on_web_content_process_terminate_handler(move || {
                let _ = end_proxy.send_event(UserEvent::PageProcessEnded { generation });
            })
            .with_url(config::INITIAL_URL);
        let page = page.build(&self.window)?;
        // What SoundCloud's player left on the disk when Banana ran last. Not before there is a page: asked for its folders
        // too soon, WebKit crashes.
        clear_folders();
        Ok(page)
    }

    fn show(&self, shown: bool) {
        self.active().set_visible(shown);
    }

    fn leave(&self) {
        // The window that has the page: with the mini player open that is its own.
        self.active().set_visible(false);
        // By itself macOS does it at the end of this turn of the loop, and Banana is gone by then.
        CATransaction::flush();
    }

    fn restore(&self) {
        self.active().set_minimized(false);
    }

    fn focus(&self) {
        self.active().set_focus();
    }

    fn paint(&self, frame: Frame) {
        self.window.set_background_color(Some(frame.background()));
        self.mini.paint(frame);
    }

    fn is_minimized(&self) -> bool {
        self.active().is_minimized()
    }

    fn is_focused(&self) -> bool {
        self.active().is_focused()
    }

    fn is_full_screen(&self) -> bool {
        self.window.fullscreen().is_some()
    }

    fn leave_full_screen(&self) {
        self.window.set_fullscreen(None);
    }

    fn is_resizable(&self) -> bool {
        self.window.is_resizable()
    }

    fn set_resizable(&self, resizable: bool) {
        self.window.set_resizable(resizable);
    }

    fn pick_folder(
        &self,
        roots: Vec<String>,
        closed: impl Fn() + Send + Sync + 'static,
    ) -> FolderPicker {
        FolderPicker::open(self.active(), roots, closed)
    }

    fn pick_soloist(&self, closed: impl Fn() + Send + Sync + 'static) -> FolderPicker {
        FolderPicker::open_soloist(self.active(), closed)
    }

    fn open_link(&mut self, link: &str) -> io::Result<()> {
        self.links.open(link)
    }

    fn open_soloist_page(&mut self, page: SoloistPage) -> io::Result<()> {
        self.links.open_soloist_page(page)
    }

    fn open_themes_folder(&mut self) -> io::Result<()> {
        self.links.open_themes_folder(&self.data_dir)
    }

    fn open_sign_in(&mut self, address: &str) -> io::Result<()> {
        self.links.open_sign_in(address)
    }
}

fn elapsed_ms(clock: Instant) -> u64 {
    clock.elapsed().as_millis().try_into().unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use banana_core::{player::PlayerCommand, session::QueueSnapshot};
    use banana_desktop::{
        addons::install::{Installer, Releases, Reply},
        core_thread::SignInWindowInfo,
    };
    use banana_host::{ListRequest, SoundCloudFade};
    use banana_os::{MediaPlayback, NowPlayingMeta};
    use banana_playback::{FakePlaybackEngine, FakeScript, WebOutput};
    use banana_store::{MemoryPrefsBackend, PrefsBackend};
    use serde_json::Value;
    use std::{
        cell::RefCell,
        fs,
        sync::{Mutex, MutexGuard, mpsc},
        thread::JoinHandle,
        time::Duration,
    };

    /// How long a test waits for another thread, which can be slow on a busy Mac.
    const PATIENCE: Duration = Duration::from_secs(60);

    #[test]
    fn the_page_stays_at_its_address_and_only_a_listed_link_goes_to_the_browser() {
        assert_eq!(destination(config::INITIAL_URL), Destination::Page);
        for link in [
            "https://soundcloud.com/some-artist/some-song",
            "https://music.apple.com/us/song/1440857781",
            "https://github.com/banana-music/banana/blob/main/PRIVACY.md",
        ] {
            assert_eq!(destination(link), Destination::Browser(link));
        }
        for uri in [
            "",
            "about:blank",
            "banana://localhost",
            "banana://localhost/js/main.js",
            "https://banana.localhost/",
            "https://example.com/",
            "http://soundcloud.com/some-artist/some-song",
            "file:///System/Applications/Calculator.app",
            "javascript:void(0)",
        ] {
            assert_eq!(destination(uri), Destination::Nowhere, "{uri}");
        }
    }

    #[test]
    fn the_page_loads_once_and_a_link_does_not_count() {
        let arrived = Cell::new(false);
        let links = RefCell::new(Vec::new());
        let may_go = |uri: &str| may_go(uri, &arrived, |link| links.borrow_mut().push(link));
        let link = "https://soundcloud.com/some-artist/some-song";
        assert!(!may_go(link));
        assert!(!may_go("https://example.com/"));
        assert!(may_go(config::INITIAL_URL));
        for _ in 0..2 {
            assert!(!may_go(config::INITIAL_URL), "a reload");
        }
        assert!(!may_go(link));
        assert_eq!(links.into_inner(), [link, link]);
    }

    #[test]
    fn the_core_reaches_the_window_only_for_what_a_mac_has() {
        let messages = vec![Outbound::SettingsReset];
        assert!(matches!(
            from_core(CoreEvent::Deliver(messages)),
            Some(UserEvent::Deliver(messages)) if matches!(messages[..], [Outbound::SettingsReset])
        ));
        let roots = vec!["/Users/x/Music".to_owned()];
        assert!(matches!(
            from_core(CoreEvent::PickFolder { roots: roots.clone() }),
            Some(UserEvent::PickFolder(saved)) if saved == roots
        ));
        assert!(matches!(
            from_core(CoreEvent::PickSoloist),
            Some(UserEvent::PickSoloist)
        ));
        for asked in [SoloistPage::Download, SoloistPage::Key] {
            assert!(matches!(
                from_core(CoreEvent::OpenSoloistPage(asked)),
                Some(UserEvent::OpenSoloistPage(page)) if page == asked
            ));
        }
        assert!(matches!(
            from_core(CoreEvent::OpenThemesFolder),
            Some(UserEvent::OpenThemesFolder)
        ));
        assert!(matches!(from_core(CoreEvent::Quit), Some(UserEvent::Quit)));

        #[cfg(feature = "listen-together")]
        assert!(matches!(
            from_core(CoreEvent::Listen("{}".into())),
            Some(UserEvent::Listen(status)) if status == "{}"
        ));
        #[cfg(feature = "accounts")]
        assert!(matches!(
            from_core(CoreEvent::Account("{}".into())),
            Some(UserEvent::Account(status)) if status == "{}"
        ));

        let link = "https://soundcloud.com/some-artist/some-song";
        let link = banana_api::soundcloud::Permalink::parse(link).unwrap();
        let soundcloud = |event| match from_core(event) {
            Some(UserEvent::SoundCloud(event)) => event,
            other => panic!("{other:?}"),
        };
        assert!(matches!(
            soundcloud(CoreEvent::SoundCloud(vec![PlayerCommand::Play])),
            SoundCloudEvent::Commands(commands) if commands == [PlayerCommand::Play]
        ));
        assert!(matches!(
            soundcloud(CoreEvent::SoundCloudFade(vec![SoundCloudFade::Tail])),
            SoundCloudEvent::Fade(steps) if steps == [SoundCloudFade::Tail]
        ));
        let output = WebOutput {
            seq: 5,
            device: None,
        };
        assert!(matches!(
            soundcloud(CoreEvent::SoundCloudOutput(output.clone())),
            SoundCloudEvent::Output(chosen) if chosen == output
        ));
        let request = ListRequest {
            id: 7,
            permalink: link.clone(),
        };
        assert!(matches!(
            soundcloud(CoreEvent::SoundCloudList(request)),
            SoundCloudEvent::List(ListRequest { id: 7, permalink }) if permalink == link
        ));

        for event in [
            CoreEvent::SignInWindow(None),
            // An address that is not Spotify's never opens by itself.
            CoreEvent::SignInWindow(Some(SignInWindowInfo {
                url: "https://example.com/".into(),
                code: Some("ABCD-1234".into()),
            })),
            CoreEvent::OpenReleasePage("0.2.0?x=1".into()),
        ] {
            let name = format!("{event:?}");
            assert!(from_core(event).is_none(), "{name}");
        }
        for command in [
            SignInWindowCommand::Open("soundcloud-web".into()),
            SignInWindowCommand::Raise,
            SignInWindowCommand::Close,
        ] {
            assert!(matches!(
                from_core(CoreEvent::SoundCloudSignIn(command.clone())),
                Some(UserEvent::SoundCloudSignIn(SignInEvent::Command(there))) if there == command
            ));
        }
        let pressed = CoreEvent::OpenSignIn("https://example.com/".into());
        assert!(matches!(
            from_core(pressed),
            Some(UserEvent::OpenSignIn(address)) if address == "https://example.com/"
        ));
        // Spotify's own opens before anybody pressed Open link.
        let pair = "https://www.spotify.com/pair?code=ABCD-1234";
        let waiting = CoreEvent::SignInWindow(Some(SignInWindowInfo {
            url: pair.into(),
            code: Some("ABCD-1234".into()),
        }));
        assert!(matches!(
            from_core(waiting),
            Some(UserEvent::OpenSignIn(address)) if address == pair
        ));
    }

    #[test]
    fn the_core_passes_both_close_choices_to_the_window() {
        for (keep_in_tray, keys) in [(false, true), (true, false)] {
            assert!(matches!(
                from_core(CoreEvent::Settings { keep_in_tray, media_keys: keys }),
                Some(UserEvent::Settings { keep_playing_when_closed: keep, media_keys })
                    if (keep, media_keys) == (keep_in_tray, keys)
            ));
        }
    }

    #[test]
    fn a_release_from_the_core_opens_in_the_browser() {
        let life = include_str!("mac_window.rs");
        assert!(life.contains("Event::UserEvent(event) => exit = self.hear(event)"));
        assert!(life.contains("if let Err(error) = self.window.open_link(&link)"));

        assert!(matches!(
            from_core(CoreEvent::OpenReleasePage("0.2.0".into())),
            Some(UserEvent::OpenLink(page))
                if page == "https://github.com/banana-music/banana/releases/tag/v0.2.0"
        ));
        assert!(matches!(
            destination("https://github.com/banana-music/banana/releases/tag/v0.2.0"),
            Destination::Nowhere
        ));
    }

    #[test]
    fn the_window_gets_apple_music_status_from_the_core() {
        let initial = Outbound::AppleStatus {
            state: banana_ipc::AppleState::SignedOut,
            reason: None,
            click: Some(1),
            storefront: None,
        };
        let mut received = None;
        assert!(to_window(CoreEvent::Deliver(vec![initial]), |event| {
            received = Some(event);
            true
        }));
        assert!(matches!(
            received,
            Some(UserEvent::Deliver(messages))
                if matches!(&messages[..], [Outbound::AppleStatus {
                    state: banana_ipc::AppleState::SignedOut, click: Some(1), ..
                }])
        ));
    }

    #[test]
    fn the_core_ends_with_the_window_and_not_for_what_a_mac_does_not_have() {
        for there in [true, false] {
            assert_eq!(to_window(CoreEvent::Quit, |_| there), there);
            assert!(to_window(CoreEvent::SignInWindow(None), |_| there));
        }
    }

    #[test]
    fn what_the_page_asks_of_the_window_goes_there_as_it_is() {
        for (mini, on_top) in [(true, true), (true, false), (false, false)] {
            let mode = WindowMode { mini, on_top };
            let asked = from_page(LocalFrame::Window(mode));
            assert!(matches!(asked, Some(UserEvent::WindowMode(asked)) if asked == mode));
        }
        assert!(matches!(
            from_page(LocalFrame::Theme(Frame::Light)),
            Some(UserEvent::WindowTheme(Frame::Light))
        ));
    }

    #[test]
    fn a_message_counts_only_from_the_address_of_the_page() {
        let (core, worker) = CoreHandle::spawn(HostMode::Demo, |_| true, |_| {}).unwrap();
        let ipc = IpcBridge::new();
        let theme = r#"{"v":1,"id":1,"sender":"ui","op":"windowTheme","payload":{"light":true}}"#;
        let events_from = |address: &str| {
            let request = Request::builder().uri(address).body(theme.to_owned());
            let events = RefCell::new(Vec::new());
            receive(
                &ipc,
                &request.unwrap(),
                &core,
                0,
                &Cell::new(false),
                |event| {
                    events.borrow_mut().push(event);
                },
            );
            events.into_inner()
        };

        assert!(matches!(
            events_from(config::INITIAL_URL)[..],
            [UserEvent::WindowTheme(Frame::Light)]
        ));
        assert_eq!(ipc.drop_counts(), (0, 0));
        let others = [
            "banana://elsewhere/",
            "https://banana.localhost/",
            "https://localhost/",
            "https://example.com/",
        ];
        for address in others {
            assert!(events_from(address).is_empty(), "{address}");
        }
        assert_eq!(ipc.drop_counts(), (others.len() as u64, 0));

        assert!(core.save_and_stop(PATIENCE));
        worker.join().unwrap();
    }

    #[test]
    fn the_window_hears_once_that_the_page_listens_and_before_the_core_answers() {
        let (sender, answers) = mpsc::channel();
        let heard = RefCell::new(Vec::new());
        let (core, worker) = CoreHandle::spawn(
            HostMode::Demo,
            move |event| to_window(event, |event| sender.send(event).is_ok()),
            |_| {},
        )
        .unwrap();
        let (ipc, listens) = (IpcBridge::new(), Cell::new(false));
        let is_song = |message: &Outbound| matches!(message, Outbound::Snapshot(_));
        let message = |address: &str, op: &str, payload: &str| {
            let body = format!(r#"{{"v":1,"id":1,"sender":"ui","op":"{op}","payload":{payload}}}"#);
            let request = Request::builder().uri(address).body(body).unwrap();
            receive(&ipc, &request, &core, 5, &listens, |event| {
                // The core answers in order. If it had the question already, that answer would come before this one.
                if matches!(event, UserEvent::PageListens { .. }) {
                    core.activate().unwrap();
                    loop {
                        let answer = answers.recv_timeout(PATIENCE).unwrap();
                        let done = matches!(&answer, UserEvent::Deliver(messages) if messages.iter().any(is_song));
                        heard.borrow_mut().push(answer);
                        if done {
                            break;
                        }
                    }
                }
                heard.borrow_mut().push(event);
            });
            listens.get()
        };

        assert!(!message("https://example.com/", "requestSettings", "{}"));
        // The page can say this one before it listens.
        assert!(!message(
            config::INITIAL_URL,
            "windowTheme",
            r#"{"light":true}"#
        ));
        assert!(message(config::INITIAL_URL, "requestLibrary", "{}"));
        assert!(message(config::INITIAL_URL, "requestSettings", "{}"));
        assert!(core.save_and_stop(PATIENCE));
        worker.join().unwrap();
        let mut heard = heard.into_inner();
        heard.extend(answers.try_iter());
        let library = heard.iter().position(|event| {
            matches!(event, UserEvent::Deliver(messages)
                if messages.iter().any(|message| matches!(message, Outbound::Library(_))))
        });
        let listening =
            |event: &UserEvent| matches!(event, UserEvent::PageListens { generation: 5 });
        assert!(library.is_some());
        assert!(heard.iter().position(listening) < library);
        assert_eq!(heard.iter().filter(|event| listening(event)).count(), 1);
    }

    #[test]
    fn only_the_page_itself_loads_and_it_says_which_one_it_is() {
        for (event, done) in [
            (PageLoadEvent::Started, false),
            (PageLoadEvent::Finished, true),
        ] {
            assert!(matches!(
                page_load(5, &event, config::INITIAL_URL),
                Some(UserEvent::PageLoad { generation: 5, finished }) if finished == done
            ));
            for other in ["", "about:blank", "https://example.com/"] {
                assert!(page_load(5, &event, other).is_none(), "{other}");
            }
        }
    }

    #[test]
    fn a_test_run_stays_behind_and_banana_comes_to_the_front() {
        assert_eq!(TAKES_FOCUS, !cfg!(feature = "cdp-test"));
    }

    /// The session of SoundCloud is kept, so nobody signs in again at every start. Soloist's route is there because Spotify
    /// refuses the songs of some accounts through the add-on and Soloist is Spotify's own way around that.
    #[test]
    fn the_add_ons_are_there_with_what_they_need_or_banana_opens_without_them() {
        let scratch = Scratch::new("add-ons");
        let start = |launcher| {
            let mut lines = Vec::new();
            let log = |line: &str| lines.push(line.to_owned());
            let art = Arc::new(MemoryArt::default());
            let there = addons(&scratch.0, launcher, Arc::new(|_| true), art, log);
            (there, lines)
        };
        let (there, lines) = start(SandboxLauncher::new(&scratch.0));
        let mut route = there
            .unwrap()
            .take_spotify_route()
            .expect("Soloist's route");
        assert!(lines.is_empty());
        // Nothing of Soloist is made or started just because Banana opens.
        assert!(!route.view().soloist.program && !route.view().refused);
        assert!(!scratch.0.join(banana_desktop::soloist::FOLDER).exists());
        route.shutdown();
        assert!(source().contains(".with_sessions(Box::new(SessionFile::new(data_dir)))"));

        let (there, lines) = start(Err(io::Error::other("no program")));
        assert!(there.is_none());
        assert_eq!(lines, ["add-ons are off: no program"]);
    }

    /// Stands in for GitHub, which can't be reached, and says which address was asked for.
    struct Asked(Mutex<mpsc::Sender<String>>);

    impl Releases for Asked {
        fn get(&self, url: &str, _accept: &str) -> io::Result<Reply> {
            let _ = self.0.lock().unwrap().send(url.to_owned());
            Err(io::Error::other("offline"))
        }
    }

    /// Runs the core with the add-ons of a Mac and no window, turns the switch for automatic checks over after a while, and
    /// tells which addresses of the Last.fm add-on were asked for before and after that.
    fn asks_about_lastfm(tag: &str, installed: bool, at_first: bool) -> [Vec<String>; 2] {
        let scratch = Scratch::new(tag);
        if installed {
            let folder = scratch.0.join("addons/lastfm");
            fs::create_dir_all(&folder).unwrap();
            // It can't start, and Banana still looks for a newer one.
            fs::write(folder.join("addon.json"), "{}").unwrap();
        }
        let (sender, urls) = mpsc::channel();
        let github = Arc::new(Asked(Mutex::new(sender)));
        let (beat, beats) = mpsc::channel();
        let (core, worker) = CoreHandle::spawn_with_prefs(
            HostMode::Demo,
            Preferences {
                auto_update: at_first,
                ..Preferences::default()
            },
            Box::new(MemoryPrefsBackend::default()),
            |_| true,
            move |_| {
                let _ = beat.send(());
            },
        )
        .unwrap();
        core.enable_update_check(github.clone()).unwrap();
        let launcher = SandboxLauncher::new(&scratch.0);
        let art = Arc::new(MemoryArt::default());
        let there = addons(&scratch.0, launcher, core.addon_sink(), art, |_| {}).unwrap();
        let there = there.with_installer(Installer::new(github, |_, _| false));
        core.send(CoreMsg::Addons(Box::new(there))).unwrap();

        // A check starts at once or in the next tick, on a thread of its own. Four ticks are enough to see that none does.
        let asked = |expected: bool| {
            let about_lastfm = |url: &String| url.contains("/banana-lastfm/");
            let mut asked = Vec::new();
            while expected && asked.is_empty() {
                asked.extend(Some(urls.recv_timeout(PATIENCE).unwrap()).filter(about_lastfm));
            }
            beats.try_iter().for_each(drop);
            for _ in 0..4 {
                beats.recv_timeout(PATIENCE).unwrap();
            }
            asked.extend(urls.try_iter().filter(about_lastfm));
            asked
        };
        let before = asked(installed && at_first);
        let turned = json!({"key": "autoUpdate", "value": !at_first});
        let message =
            json!({"v": 1, "id": 1, "sender": "ui", "op": "setSetting", "payload": turned});
        IpcBridge::new().receive(config::INITIAL_URL, &message.to_string(), &core);
        let after = asked(installed && !at_first);
        assert!(core.save_and_stop(PATIENCE));
        worker.join().unwrap();
        [before, after]
    }

    #[test]
    fn the_core_looks_for_newer_add_ons_by_itself_only_while_the_switch_is_on() {
        let once = ["https://github.com/banana-music/banana-lastfm/releases/latest"];
        let [start, turned_off] = asks_about_lastfm("checks-on", true, true);
        assert_eq!(start, once, "on, at the start");
        assert!(turned_off.is_empty(), "{turned_off:?}");

        let [start, turned_on] = asks_about_lastfm("checks-off", true, false);
        assert!(start.is_empty(), "{start:?}");
        assert_eq!(turned_on, once, "turned on, in the next tick");
    }

    #[test]
    fn without_an_add_on_the_core_asks_nothing_about_them() {
        for at_first in [true, false] {
            let asked = asks_about_lastfm(&format!("checks-none-{at_first}"), false, at_first);
            assert!(asked.iter().all(Vec::is_empty), "{asked:?}");
        }
    }

    #[test]
    fn a_test_run_leaves_the_media_keys_alone_unless_it_asks_for_them() {
        assert!(takes_media_keys(false, false));
        assert!(takes_media_keys(false, true));
        assert!(!takes_media_keys(true, false));
        assert!(takes_media_keys(true, true));
    }

    type KeyHandler = Box<dyn FnMut(MediaKey) + Send>;

    /// Control Center and the media keys, as far as a test needs them.
    #[derive(Clone, Default)]
    struct Panel(Arc<Mutex<Shown>>);

    #[derive(Default)]
    struct Shown {
        song: Option<String>,
        playback: Option<MediaPlayback>,
        press: Option<KeyHandler>,
    }

    impl Panel {
        fn shown(&self) -> MutexGuard<'_, Shown> {
            self.0.lock().unwrap()
        }

        fn is_playing(&self) -> bool {
            matches!(self.shown().playback, Some(MediaPlayback::Playing { .. }))
        }

        fn is_paused(&self) -> bool {
            matches!(self.shown().playback, Some(MediaPlayback::Paused { .. }))
        }
    }

    impl MediaControls for Panel {
        fn attach(&mut self, press: KeyHandler) -> Result<(), OsError> {
            self.shown().press = Some(press);
            Ok(())
        }
        fn set_metadata(&mut self, meta: Option<&NowPlayingMeta>) -> Result<(), OsError> {
            self.shown().song = meta.map(|meta| meta.title.as_str().to_owned());
            Ok(())
        }
        fn set_playback(&mut self, playback: MediaPlayback) -> Result<(), OsError> {
            self.shown().playback = Some(playback);
            Ok(())
        }
        fn detach(&mut self) {}
    }

    /// The core and Control Center with what is between them in `run`. There is no page and no window, so nothing here
    /// waits for one.
    struct Music {
        core: CoreHandle,
        worker: JoinHandle<()>,
        events: mpsc::Receiver<UserEvent>,
        media: MediaPipeline<Panel>,
        panel: Panel,
        ipc: IpcBridge,
        now_ms: u64,
        last_id: u32,
        /// Where the core said last that the song is.
        place_ms: Option<u32>,
    }

    impl Music {
        /// Two songs, the first one playing. `keys_enabled` is the saved setting.
        fn new(keys_enabled: bool) -> Self {
            let (send, events) = mpsc::channel();
            let keys = send.clone();
            let (core, worker) = CoreHandle::spawn(
                HostMode::Demo,
                move |event| to_window(event, |event| send.send(event).is_ok()),
                |_| {},
            )
            .unwrap();
            let panel = Panel::default();
            let media = attach_media(
                Ok(panel.clone()),
                keys_enabled,
                move |event| keys.send(event).unwrap(),
                |line| panic!("{line}"),
            );
            let mut music = Self {
                core,
                worker,
                events,
                media: media.unwrap(),
                panel,
                ipc: IpcBridge::new(),
                now_ms: 0,
                last_id: 0,
                place_ms: None,
            };
            music.page("playNow", json!({"track": track(1), "origin": "pick"}));
            music.page("playNext", json!({"track": track(2)}));
            music.settle();
            music
        }

        /// A request that the page made while it was there.
        fn page(&mut self, op: &str, payload: Value) {
            self.last_id += 1;
            let body =
                json!({"v": 1, "id": self.last_id, "sender": "ui", "op": op, "payload": payload});
            self.ipc
                .receive(config::INITIAL_URL, &body.to_string(), &self.core);
        }

        /// One press, a second after the one before it, and all that comes of it.
        fn press(&mut self, key: MediaKey) {
            self.now_ms += 1_000;
            self.press_again(key);
            self.settle();
        }

        /// A press that comes together with the one before it.
        fn press_again(&mut self, key: MediaKey) {
            let mut shown = self.panel.shown();
            shown.press.as_mut().unwrap()(key);
        }

        /// One turn of the loop.
        fn turn(&mut self, event: &UserEvent) {
            if let UserEvent::Deliver(messages) = event {
                for message in messages {
                    if let Outbound::Snapshot(QueueSnapshot::Open { position_ms, .. }) = message {
                        self.place_ms = Some(*position_ms);
                    }
                }
            }
            follow_media(&mut self.media, event, &self.core, &self.ipc, self.now_ms);
        }

        /// The bar in Control Center goes to `position_ms`, and the song may follow. Returns where the panel is told that
        /// the song is.
        fn move_bar(&mut self, position_ms: u32) -> Option<MediaPlayback> {
            self.panel.shown().playback = None;
            self.turn(&UserEvent::MediaSeek(position_ms));
            self.settle();
            self.panel.shown().playback
        }

        /// Where the song itself is. The core also shows places that the listener only looks at, as with a hand on the
        /// page's bar. They are gone once that is cancelled.
        fn place(&mut self) -> u32 {
            self.page("seekCancel", json!({}));
            self.core.activate().unwrap();
            self.settle();
            self.place_ms.unwrap()
        }

        /// Runs the loop until the core has answered everything.
        fn settle(&mut self) {
            for event in self.events.try_iter().collect::<Vec<_>>() {
                self.turn(&event);
            }
            // The core works through its messages in order, so the answer to this one is the last.
            self.page("search", json!({"query": "x"}));
            loop {
                let event = self.events.recv_timeout(PATIENCE).unwrap();
                self.turn(&event);
                let answer = |message: &Outbound| matches!(message, Outbound::SearchResults { query_id, .. } if *query_id == self.last_id);
                if matches!(&event, UserEvent::Deliver(messages) if messages.iter().any(answer)) {
                    return;
                }
            }
        }

        fn song(&self) -> Option<String> {
            self.panel.shown().song.clone()
        }

        fn end(self) {
            assert!(self.core.save_and_stop(PATIENCE));
            self.worker.join().unwrap();
        }
    }

    fn track(number: u32) -> Value {
        json!({
            "identity": {"catalog": format!("c00{number}")},
            "title": format!("Song {number}"),
            "artist": "North Hall",
            "album": "Shoreline",
            "durationMs": 200_000
        })
    }

    #[test]
    fn the_song_goes_to_macos_without_a_page_and_with_the_window_closed() {
        let mut music = Music::new(true);
        assert_eq!(music.song().as_deref(), Some("Song 1"));
        assert!(music.panel.is_playing());
        music.core.window_closed().unwrap();
        for (key, song) in [(MediaKey::Next, "Song 2"), (MediaKey::Previous, "Song 1")] {
            music.press(key);
            assert_eq!(music.song().as_deref(), Some(song));
            assert!(music.panel.is_playing());
        }
        music.end();
    }

    /// The key on the keyboard is `Toggle`. Control Center has a button for `Play` and one for `Pause`.
    #[test]
    fn one_press_of_a_media_key_does_one_thing() {
        let mut music = Music::new(true);
        for _ in 0..2 {
            music.press(MediaKey::Toggle);
            assert!(music.panel.is_paused());
            music.press(MediaKey::Pause);
            assert!(music.panel.is_paused(), "it is paused already");
            music.press(MediaKey::Play);
            assert!(music.panel.is_playing());
            music.press(MediaKey::Play);
            assert!(music.panel.is_playing(), "it plays already");
        }
        // macOS sends the same press twice, or as two keys.
        for keys in [
            [MediaKey::Toggle, MediaKey::Toggle],
            [MediaKey::Toggle, MediaKey::Pause],
            [MediaKey::Pause, MediaKey::Toggle],
        ] {
            assert!(music.panel.is_playing());
            music.now_ms += 1_000;
            for key in keys {
                music.press_again(key);
            }
            music.settle();
            assert!(music.panel.is_paused(), "{keys:?}");
            music.press(MediaKey::Toggle);
        }
        music.end();
    }

    /// The key, a line in a menu, Space in the page and the key that SoundCloud's page gets each come by a way of their own.
    /// None of them may count twice.
    #[test]
    fn a_media_key_a_menu_and_the_page_each_do_one_thing() {
        let mut music = Music::new(true);
        let mut paused = false;
        for way in [
            "key",
            "menu",
            "page",
            "key",
            "page",
            "menu",
            "SoundCloud",
            "menu",
            "SoundCloud",
            "page",
            "SoundCloud",
            "key",
        ] {
            match way {
                "key" => music.press(MediaKey::Toggle),
                "menu" => {
                    let event = from_tray(TrayAction::PlayPause, &music.core);
                    assert!(event.is_none());
                    music.settle();
                }
                "SoundCloud" => {
                    music.now_ms += 1_000;
                    let key = if paused {
                        WidgetKey::Play
                    } else {
                        WidgetKey::Pause
                    };
                    let press = WidgetSignal::Event(WidgetEvent::MediaKey { key });
                    music.turn(&from_soundcloud(1, press));
                    music.settle();
                }
                _ => {
                    music.page("togglePlay", json!({}));
                    music.settle();
                }
            }
            paused = !paused;
            let shown = (music.panel.is_paused(), music.panel.is_playing());
            assert_eq!(shown, (paused, !paused), "{way}");
        }
        music.end();
    }

    /// macOS would give a key to a menu that names it, and to Control Center or the page too. A menu cannot be asked for the
    /// keys of its lines, so this reads the code: the last argument of each line is its key.
    #[test]
    fn no_line_of_a_menu_has_a_key_that_plays() {
        for code in [include_str!("mac_dock_menu.rs"), include_str!("tray.rs")] {
            let code = code.split("#[cfg(test)]").next().unwrap();
            assert!(!code.contains("set_accelerator"));
            let lines = code.split("MenuItem::with_id(").skip(1);
            assert_eq!(
                lines.clone().count(),
                code.matches("MenuItem::").count() - code.matches("PredefinedMenuItem::").count()
            );
            for line in lines {
                let line = line.split(')').next().unwrap();
                assert!(
                    line.trim_end_matches([',', ' ', '\n']).ends_with(", None"),
                    "{line}"
                );
            }
        }
        // In the menu bar every line is an action of macOS itself, which has none for a song.
        let bar = include_str!("mac_menu.rs");
        let bar = bar.split("#[cfg(test)]").next().unwrap();
        assert_eq!(
            bar.matches("MenuItem::").count(),
            bar.matches("PredefinedMenuItem::").count()
        );
    }

    #[test]
    fn the_media_keys_follow_their_setting_from_the_start_and_at_once() {
        let mut music = Music::new(false);
        let set = |music: &mut Music, on: bool| {
            music.page("setSetting", json!({"key": "mediaKeys", "value": on}));
            music.settle();
        };
        let keys = [MediaKey::Toggle, MediaKey::Pause, MediaKey::Next];
        for key in keys {
            music.press(key);
            assert!(music.panel.is_playing(), "{key:?}");
            assert_eq!(music.song().as_deref(), Some("Song 1"), "{key:?}");
        }
        // The host's own setting starts as on, so it changes only when it goes off first.
        set(&mut music, false);
        set(&mut music, true);
        music.press(MediaKey::Toggle);
        assert!(music.panel.is_paused());
        set(&mut music, false);
        music.press(MediaKey::Play);
        assert!(music.panel.is_paused());
        assert_eq!(music.song().as_deref(), Some("Song 1"), "it still shows");
        music.end();
    }

    /// While SoundCloud plays, macOS gives the keys to its page.
    #[test]
    fn a_media_key_that_soundcloud_gets_does_what_it_does_for_banana() {
        let mut music = Music::new(true);
        let gets = |music: &mut Music, event| {
            music.now_ms += 1_000;
            music.turn(&from_soundcloud(1, WidgetSignal::Event(event)));
            music.settle();
        };
        let press = |key| WidgetEvent::MediaKey { key };
        gets(&mut music, press(WidgetKey::Pause));
        assert!(music.panel.is_paused());
        gets(&mut music, press(WidgetKey::Play));
        assert!(music.panel.is_playing());
        for (key, song) in [
            (WidgetKey::NextTrack, "Song 2"),
            (WidgetKey::PreviousTrack, "Song 1"),
        ] {
            gets(&mut music, press(key));
            assert_eq!(music.song().as_deref(), Some(song));
        }
        gets(&mut music, press(WidgetKey::Pause));
        let to = |position_ms| WidgetEvent::MediaSeek { position_ms };
        gets(&mut music, to(90_000));
        assert_eq!(music.place(), 90_000);

        // The setting is off: the song stays as it is, and where it is.
        music.media.set_keys_enabled(false);
        for event in [
            press(WidgetKey::Play),
            press(WidgetKey::NextTrack),
            to(30_000),
        ] {
            gets(&mut music, event);
            assert!(music.panel.is_paused());
            assert_eq!(music.song().as_deref(), Some("Song 1"));
            assert_eq!(music.place(), 90_000);
        }
        music.end();
    }

    /// macOS can give one press to Banana and to the page too, in either order.
    #[test]
    fn a_media_key_that_both_players_get_counts_once() {
        let mut music = Music::new(true);
        let both = |music: &mut Music, system, page, page_first: bool| {
            music.now_ms += 1_000;
            let from_page =
                from_soundcloud(1, WidgetSignal::Event(WidgetEvent::MediaKey { key: page }));
            if page_first {
                music.turn(&from_page);
                music.press_again(system);
            } else {
                music.press_again(system);
                music.settle();
                music.turn(&from_page);
            }
            music.settle();
        };
        for page_first in [true, false] {
            both(&mut music, MediaKey::Toggle, WidgetKey::Pause, page_first);
            assert!(music.panel.is_paused(), "{page_first}");
            both(&mut music, MediaKey::Toggle, WidgetKey::Play, page_first);
            assert!(music.panel.is_playing(), "{page_first}");
            both(&mut music, MediaKey::Next, WidgetKey::NextTrack, page_first);
            assert_eq!(music.song().as_deref(), Some("Song 2"), "{page_first}");
            let (key, page) = (MediaKey::Previous, WidgetKey::PreviousTrack);
            both(&mut music, key, page, page_first);
            assert_eq!(music.song().as_deref(), Some("Song 1"), "{page_first}");
        }
        music.end();
    }

    #[test]
    fn everything_else_that_soundcloud_says_is_for_its_player() {
        for signal in [
            WidgetSignal::Event(WidgetEvent::Pause { load_id: 1 }),
            WidgetSignal::Lost("render_exited".into()),
        ] {
            assert!(matches!(
                from_soundcloud(7, signal.clone()),
                UserEvent::SoundCloud(SoundCloudEvent::Signal(7, said)) if said == signal
            ));
        }
    }

    #[test]
    fn the_song_follows_the_bar_in_control_center() {
        let mut music = Music::new(true);
        // The song goes on for a moment before the answer.
        let around = |place: u32| place..place + 1_500;
        let Some(MediaPlayback::Playing { position_ms }) = music.move_bar(90_000) else {
            panic!("the panel is told nothing");
        };
        assert!(around(90_000).contains(&position_ms), "{position_ms}");
        let place = music.place();
        assert!(around(90_000).contains(&place), "{place}");
        // Past the end it is the end.
        music.press(MediaKey::Toggle);
        for (moved, place) in [(30_000, 30_000), (0, 0), (u32::MAX, 200_000)] {
            assert_eq!(
                music.move_bar(moved),
                Some(MediaPlayback::Paused { position_ms: place })
            );
            assert_eq!(music.place(), place);
        }
        // While the keys are off the song stays, and the bar goes back to it.
        assert!(music.move_bar(30_000).is_some());
        music.media.set_keys_enabled(false);
        assert_eq!(
            music.move_bar(90_000),
            Some(MediaPlayback::Paused {
                position_ms: 30_000
            })
        );
        assert_eq!(music.place(), 30_000);
        music.end();
    }

    #[test]
    fn banana_goes_on_without_media_controls_and_the_log_says_so() {
        for error in [OsError::Unavailable, OsError::DuplicateHandler] {
            let mut lines = Vec::new();
            let media = attach_media(
                Err::<Panel, _>(error),
                true,
                |_| {},
                |line| lines.push(line.to_owned()),
            );
            assert!(media.is_none());
            assert_eq!(lines, [format!("media unavailable error={error:?}")]);
        }
    }

    #[test]
    fn a_test_run_has_no_icon_in_the_menu_bar_unless_it_asks_for_one() {
        assert!(takes_menu_bar_icon(false, false));
        assert!(takes_menu_bar_icon(false, true));
        assert!(!takes_menu_bar_icon(true, false));
        assert!(takes_menu_bar_icon(true, true));
    }

    /// What is picked in a menu of Banana's outside its window.
    mod in_the_menus {
        use super::*;
        use banana_core::{queue::RepeatMode, session::QueueSnapshot};
        use serde_json::json;
        use std::thread::JoinHandle;

        /// The core with two songs, the first one playing, and what the window hears of it.
        struct Songs {
            core: CoreHandle,
            worker: JoinHandle<()>,
            events: mpsc::Receiver<UserEvent>,
        }

        impl Songs {
            fn new() -> Self {
                let (send, events) = mpsc::channel();
                let (core, worker) = CoreHandle::spawn(
                    HostMode::Demo,
                    move |event| to_window(event, |event| send.send(event).is_ok()),
                    |_| {},
                )
                .unwrap();
                let song = |number: u32| {
                    json!({
                        "identity": {"catalog": format!("c00{number}")},
                        "title": format!("Song {number}"),
                        "artist": "North Hall",
                        "album": "Shoreline",
                        "durationMs": 200_000
                    })
                };
                let ipc = IpcBridge::new();
                for (id, op, payload) in [
                    (1, "playNow", json!({"track": song(1), "origin": "pick"})),
                    (2, "playNext", json!({"track": song(2)})),
                ] {
                    let body =
                        json!({"v": 1, "id": id, "sender": "ui", "op": op, "payload": payload});
                    ipc.receive(config::INITIAL_URL, &body.to_string(), &core);
                }
                let songs = Self {
                    core,
                    worker,
                    events,
                };
                songs.wait_for(|queue| {
                    matches!(queue, QueueSnapshot::Open { picks, playing: true, .. } if !picks.is_empty())
                });
                songs
            }

            /// Waits until the core shows a queue that `is_wanted`.
            fn wait_for(&self, is_wanted: impl Fn(&QueueSnapshot) -> bool) {
                let is_wanted = |message: &Outbound| matches!(message, Outbound::Snapshot(queue) if is_wanted(queue));
                let end = Instant::now() + PATIENCE;
                loop {
                    let left = end.saturating_duration_since(Instant::now());
                    let event = self.events.recv_timeout(left).unwrap();
                    if matches!(&event, UserEvent::Deliver(messages) if messages.iter().any(is_wanted))
                    {
                        break;
                    }
                }
            }
        }

        #[test]
        fn the_menu_in_the_menu_bar_works_without_a_page_and_with_the_window_closed() {
            let songs = Songs::new();
            songs.core.window_closed().unwrap();
            for (action, song, plays) in [
                (TrayAction::PlayPause, "Song 1", false),
                (TrayAction::PlayPause, "Song 1", true),
                (TrayAction::Next, "Song 2", true),
                (TrayAction::Previous, "Song 1", true),
            ] {
                assert!(from_tray(action, &songs.core).is_none(), "{action:?}");
                songs.wait_for(|queue| {
                    matches!(queue, QueueSnapshot::Open { current: Some(current), playing, .. }
                        if current.entry.track.title.as_str() == song && *playing == plays)
                });
            }
            assert!(matches!(
                from_tray(TrayAction::ShowWindow, &songs.core),
                Some(UserEvent::Show)
            ));

            // The core saves first and ends Banana then. Once it is gone the window ends by itself.
            let quit = |core: &CoreHandle| from_tray(TrayAction::Quit, core);
            assert!(quit(&songs.core).is_none());
            while !matches!(
                songs.events.recv_timeout(PATIENCE).unwrap(),
                UserEvent::Quit
            ) {}
            songs.worker.join().unwrap();
            assert!(matches!(quit(&songs.core), Some(UserEvent::Quit)));
        }

        #[test]
        fn shuffle_and_repeat_in_the_dock_reach_the_core_and_come_back() {
            let songs = Songs::new();
            for (action, shuffled, repeated) in [
                (TrayAction::ToggleShuffle, true, RepeatMode::Off),
                (TrayAction::CycleRepeat, true, RepeatMode::All),
                (TrayAction::CycleRepeat, true, RepeatMode::One),
                (TrayAction::ToggleShuffle, false, RepeatMode::One),
                (TrayAction::CycleRepeat, false, RepeatMode::Off),
            ] {
                assert!(from_tray(action, &songs.core).is_none(), "{action:?}");
                songs.wait_for(|queue| {
                    matches!(queue, QueueSnapshot::Open { shuffle, repeat, .. }
                        if (*shuffle, *repeat) == (shuffled, repeated))
                });
            }
            assert!(songs.core.save_and_stop(PATIENCE));
            songs.worker.join().unwrap();
        }
    }

    /// The signal is worth something only as long as the page asks after it listens.
    #[test]
    fn the_page_listens_before_it_asks_for_its_data() {
        let page = include_str!("../../../ui/js/main.js");
        let listens = page.find("if (live) connectHost();");
        assert!(listens.is_some());
        assert!(listens < page.find("requestLibrary();"));
        assert!(listens < page.find("requestSettings();"));
        let host = include_str!("../../../ui/js/host.js");
        let connect = host.split("export function connectHost() {").nth(1);
        let connect = connect.and_then(|rest| rest.split("\n}").next()).unwrap();
        assert!(connect.contains("window.banana.onMessage(onBridge);"));
        for op in ["requestLibrary", "requestSettings"] {
            assert!(asks_for_its_data(&format!(r#"{{"op":"{op}"}}"#)), "{op}");
        }
        for other in [
            r#"{"op":"windowTheme"}"#,
            r#"{"op":"saveListenerData"}"#,
            "{}",
            "",
        ] {
            assert!(!asks_for_its_data(other), "{other}");
        }
    }

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("banana-window-{}-{tag}", std::process::id()));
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

    /// Who had an earlier version is asked before the page keeps more, and who is new is not. The answer holds for the
    /// whole process, so only this test opens a log.
    #[test]
    fn a_first_start_tells_the_page_that_nothing_was_there_before() {
        let scratch = Scratch::new("first-start");
        let diag = open_log(&scratch.0, Err(io::ErrorKind::TimedOut.into()));
        assert!(listener::earlier_run(&scratch.0, false), "the log is there");
        // That the folder couldn't be closed is in it, and not where the folder is.
        let text = fs::read_to_string(diag.path()).unwrap();
        assert!(
            text.contains("data folder not closed to others: timed out"),
            "{text}"
        );
        assert!(!text.contains("first-start"), "{text}");
        let page = ListenerData::open(&scratch.0).0.page();
        let (_, _, module) = page.serve("GET", listener::SAVED_URL).unwrap();
        let module = String::from_utf8_lossy(&module);
        assert!(module.contains("earlier: false"), "{module}");
    }

    #[test]
    fn the_close_choice_is_on_by_default_and_can_be_read_when_off() {
        let scratch = Scratch::new("close-setting");
        assert!(saved_settings(&scratch.0).1.close_to_tray);
        fs::write(
            scratch.0.join("prefs.json"),
            r#"{"schema":1,"closeToTray":false}"#,
        )
        .unwrap();
        assert!(!saved_settings(&scratch.0).1.close_to_tray);
    }

    /// The page once showed these switched off on a Mac, whatever was saved. Now what was saved counts, from the first start.
    #[test]
    fn exclusive_mode_and_a_rate_saved_before_a_mac_had_them_are_used() {
        use banana_core::sound::{BitDepthChoice, SampleRateChoice};
        let scratch = Scratch::new("saved-output");
        fs::write(
            scratch.0.join("prefs.json"),
            r#"{"schema":1,"outputQuality":{"exclusive":true,"sampleRate":"96000","bitDepth":"24"}}"#,
        )
        .unwrap();
        let saved = saved_settings(&scratch.0).1.output_quality;
        assert!(saved.exclusive);
        assert_eq!(saved.sample_rate, SampleRateChoice::Hz96000);
        assert_eq!(saved.bit_depth, BitDepthChoice::Bits24);
        assert!(
            !saved_settings(&Scratch::new("no-output").0)
                .1
                .output_quality
                .exclusive
        );
    }

    /// The file has the ID of a device in it. Without the file exclusive mode is refused.
    #[test]
    fn the_format_to_put_back_is_kept_in_bananas_folder() {
        assert!(source().contains("let engine_dir = data_dir.to_owned();"));
        assert!(source().contains("native_engine(indexes, &engine_dir)"));
        let worker = include_str!("library_worker.rs");
        assert!(worker.contains("let notes = data_dir.join(crate::config::OUTPUT_FILE);"));
        assert_eq!(config::OUTPUT_FILE, "output-format.txt");
    }

    #[test]
    fn settings_that_cannot_be_read_are_reported_and_leave_a_copy() {
        let scratch = Scratch::new("settings");
        let file = scratch.0.join("prefs.json");
        let copy = scratch.0.join("prefs.json.damaged");
        let (_, first, reset) = saved_settings(&scratch.0);
        assert_eq!((&first, reset), (&Preferences::default(), false));

        fs::write(&file, r#"{"schema":1,"volume":7,"muted":true}"#).unwrap();
        let (_, prefs, reset) = saved_settings(&scratch.0);
        assert_eq!((prefs.volume, prefs.muted, reset), (7, true, false));
        assert!(!copy.exists());

        let damaged = br#"{"schema":1,"volume":7,"mut"#;
        fs::write(&file, damaged).unwrap();
        let (store, prefs, reset) = saved_settings(&scratch.0);
        assert_eq!(
            (prefs.volume, prefs.muted, reset),
            (first.volume, false, true)
        );
        assert_eq!(fs::read(copy).unwrap(), damaged);
        assert_eq!(store.read().unwrap().unwrap(), damaged, "the same file");
    }

    #[test]
    fn the_library_comes_back_as_it_was_left() {
        let scratch = Scratch::new("library");
        let roots = r#"{"schema":1,"roots":["/Users/x/Music"]}"#;
        fs::write(scratch.0.join("library.json"), roots).unwrap();
        for prefer_embedded in [false, true] {
            let prefs = Preferences {
                prefer_embedded_art: prefer_embedded,
                ..Preferences::default()
            };
            let (library, reset) = saved_library(&scratch.0, &prefs);
            assert!(!reset);
            assert_eq!(library.roots.roots, [PathBuf::from("/Users/x/Music")]);
            assert_eq!(library.data_dir, scratch.0);
            assert_eq!(library.art_dir, scratch.0.join("art"));
            assert_eq!(library.scan_options.prefer_embedded, prefer_embedded);
        }

        fs::write(scratch.0.join("library.json"), "{").unwrap();
        let (library, reset) = saved_library(&scratch.0, &Preferences::default());
        assert!(library.roots.roots.is_empty() && reset);
        assert!(scratch.0.join("library.json.damaged").exists());
    }

    #[test]
    fn a_folder_that_is_added_is_there_at_the_next_start() {
        let (scratch, prefs) = (Scratch::new("added"), Preferences::default());
        let library = LibrarySetup {
            // No test plays anything.
            engine: Box::new(|_| Box::new(FakePlaybackEngine::new(FakeScript::default()))),
            ..saved_library(&scratch.0, &prefs).0
        };
        let (core, worker) = CoreHandle::spawn_with_library(
            HostMode::Demo,
            prefs.clone(),
            Box::new(MemoryPrefsBackend::default()),
            Some(library),
            |_| true,
            |_| {},
        )
        .unwrap();
        let folder = "/Users/x/Music".to_owned();
        core.send(CoreMsg::RootAdded(folder.clone())).unwrap();
        assert!(core.save_and_stop(PATIENCE));
        worker.join().unwrap();
        assert_eq!(saved_library(&scratch.0, &prefs).0.roots.roots, [folder]);
    }

    #[test]
    fn a_second_copy_ends_and_the_first_holds_the_folder_as_long_as_it_runs() {
        let scratch = Scratch::new("alone");
        let second = || alone(&scratch.0, |_, _| panic!("two copies run"));
        assert_eq!(
            alone(&scratch.0, |_, _| {
                assert_eq!(second(), Ok(0));
                Ok(3)
            }),
            Ok(3)
        );
        assert_eq!(
            alone(&scratch.0, |_, _| Ok(4)),
            Ok(4),
            "the next one gets in"
        );

        // A folder that cannot be used is not a second copy.
        let file = scratch.0.join("file");
        fs::write(&file, "").unwrap();
        assert_eq!(
            alone(&file, |_, _| panic!("it runs without its folder")),
            Err(StartupError::Setup("single instance check"))
        );
    }

    /// Lets everybody into `folder`, by its permissions and by an access list.
    fn open_to_others(folder: &Path) {
        macos("/bin/chmod", &["755"], folder);
        macos("/bin/chmod", &["+a", "everyone allow list,search"], folder);
        assert!(!is_closed(folder));
    }

    /// As `ls` shows it: the permissions, and no line for an access list.
    fn is_closed(folder: &Path) -> bool {
        let shown = macos("/bin/ls", &["-lde"], folder);
        shown.starts_with("drwx------") && shown.lines().count() == 1
    }

    fn macos(program: &str, arguments: &[&str], path: &Path) -> String {
        let _guard = banana_win32::spawn_guard();
        let mut command = std::process::Command::new(program);
        let ended = command.args(arguments).arg(path).output().unwrap();
        assert!(ended.status.success(), "{program} {arguments:?}");
        String::from_utf8(ended.stdout).unwrap()
    }

    #[test]
    fn the_copy_that_has_the_data_folder_closes_it_to_others_before_it_runs() {
        let scratch = Scratch::new("closed");
        let folder = scratch.0.join("Banana");
        for new in [true, false] {
            if !new {
                open_to_others(&folder);
            }
            let ran = alone(&folder, |_, closed| {
                closed.unwrap();
                assert!(is_closed(&folder));
                // A second copy changes nothing in a folder that it doesn't get.
                open_to_others(&folder);
                assert_eq!(alone(&folder, |_, _| panic!("two copies run")), Ok(0));
                assert!(!is_closed(&folder));
                Ok(5)
            });
            assert_eq!(ran, Ok(5));
        }
    }

    #[test]
    fn banana_opens_when_its_data_folder_cannot_be_closed() {
        let scratch = Scratch::new("not-closed");
        // The file for the hold is there before, as nothing new can come into a locked folder.
        assert_eq!(alone(&scratch.0, |_, _| Ok(4)), Ok(4));
        open_to_others(&scratch.0);
        macos("/usr/bin/chflags", &["uchg"], &scratch.0);
        let ran = alone(&scratch.0, |_, closed| {
            assert!(closed.is_err());
            Ok(5)
        });
        macos("/usr/bin/chflags", &["nouchg"], &scratch.0);
        assert_eq!(ran, Ok(5));
        assert!(!is_closed(&scratch.0));
    }

    #[test]
    fn the_loop_wakes_up_for_the_watch_or_the_test_script_whichever_is_first() {
        let soon = Instant::now();
        let later = soon + Duration::from_secs(1);
        let (soon, later) = (ControlFlow::WaitUntil(soon), ControlFlow::WaitUntil(later));
        assert_eq!(earlier(soon, later), soon);
        assert_eq!(earlier(later, soon), soon);
        // The window is hidden, so there is no beat.
        assert_eq!(earlier(ControlFlow::Wait, later), later);
        // The script ends the run.
        assert_eq!(earlier(soon, ControlFlow::Exit), ControlFlow::Exit);
    }

    /// A test run that pressed the switch would open a test Banana at the next login of the person at this Mac.
    #[test]
    fn a_test_run_never_uses_the_real_home_folder_for_the_login() {
        let (theirs, ours) = (PathBuf::from("/Users/x"), PathBuf::from("/tmp/home"));
        let home = || Some(theirs.clone());
        assert_eq!(login_home(false, None, home), Some(theirs.clone()));
        assert_eq!(
            login_home(false, Some(ours.clone()), home),
            Some(theirs.clone())
        );
        let never = || panic!("the real home folder");
        assert_eq!(login_home(true, None, never), None);
        assert_eq!(login_home(true, Some(ours.clone()), never), Some(ours));
    }

    #[test]
    fn a_test_run_keeps_the_apple_profile_in_its_own_folder() {
        let support = Path::new("/Users/x/Library/Application Support");
        assert_eq!(apple_base(support, &support.join("Banana")), support);
        let own = Path::new("/tmp/banana-test");
        assert_eq!(apple_base(support, own), own);
    }

    /// The code above, on one line and without its comments. No window can open in a unit test, so the tests below read it,
    /// for what no other test can see. Each looks for the few words that count, so that the rest can change.
    fn source() -> String {
        let code = include_str!("mac.rs").split("#[cfg(test)]").next().unwrap();
        code.lines()
            .map(|line| line.split_once(" // ").map_or(line, |(code, _)| code))
            .filter(|line| !line.trim_start().starts_with("//"))
            .flat_map(str::split_whitespace)
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Nobody would miss one of these lines here. The listener would: their data is lost, or the window stays empty.
    #[test]
    fn nothing_that_the_listener_needs_falls_out_of_the_run() {
        let source = source();
        for (what, code) in [
            (
                "a test run leaves the media keys to the listener's own music",
                "if takes_media_keys( cfg!(feature = \"cdp-test\"), \
                 std::env::var_os(\"BANANA_TEST_MEDIA_KEYS\").is_some(), ) {",
            ),
            (
                "the media keys do what their saved setting says",
                "prefs.media_keys, move |event| {",
            ),
            (
                "what macOS does not take of the song is in the log",
                "if let Some(error) = media.on_message(message, now_ms) { \
                 log(&format!(\"media error {error:?}\")); }",
            ),
            (
                "the core has the saved settings, the library and its covers",
                "prefs, Box::new(prefs_store), Some(library), Some(Arc::clone(&memory_art)), apple,",
            ),
            (
                "Apple Music uses the test profile and the page's cover store",
                concat!(
                    "let apple = banana_desktop::core_thread::apple_side",
                    "(apple_base, Arc::clone(&memory_art));"
                ),
            ),
            (
                "the profile base depends on this run's data directory",
                "run_in( &data_dir, apple_base(&application_support, &data_dir), copy, closed, )",
            ),
            (
                "and the likes and playlists",
                "core.send(CoreMsg::Listener(Box::new(listener)))",
            ),
            (
                "test builds register login launch only with a test home",
                "LoginItem::for_current_exe(login_home( cfg!(feature = \"cdp-test\"), \
                 std::env::var_os(\"BANANA_TEST_HOME\").map(PathBuf::from), std::env::home_dir, )) {",
            ),
            (
                "the core gets the login setting before the page",
                "core.send(CoreMsg::Startup(StartupControl(Box::new(item))))",
            ),
            (
                "which the page starts with",
                "PageFiles::new(saved, themes, art)",
            ),
            (
                "the page offers the gallery only when the core has it",
                "let gallery = theme_gallery::source(&diag) \
                 .is_some_and(|releases| core.enable_theme_gallery(releases).is_ok()); \
                 let themes = InstalledThemes::new(&themes::read(data_dir), gallery);",
            ),
            (
                "the Mac core gets the release checker",
                "if let Some(releases) = update_check::source(&diag) { let _ = core.enable_update_check(releases); }",
            ),
            (
                "the event loop hands each release link to the window",
                "let next = life.turn(event)",
            ),
            ("the page has an address", ".with_url(config::INITIAL_URL)"),
            (
                "and the files that it asks for there",
                "config::CUSTOM_SCHEME.into(), move |_, request, responder| { \
                 files.answer(&request, move |response| responder.respond(response)); }",
            ),
            (
                "the page of a listener whose settings or music folders are gone hears of it",
                "takes_focus: TAKES_FOCUS, settings_reset, folders_reset,",
            ),
            (
                "closing the window does what the listener last chose",
                "let keep_playing_when_closed = prefs.close_to_tray;",
            ),
            (
                "and the window has that choice from the start",
                "frame: start_frame, keep_playing_when_closed,",
            ),
            (
                "a build with accounts has the script for them, after the bridge, and no other build",
                ".with_initialization_script(BRIDGE_INIT_SCRIPT); #[cfg(feature = \"accounts\")] \
                 let page = page.with_initialization_script(banana_desktop::account::page_script());",
            ),
            (
                "a build with Listen together has its panel, and no other build",
                "#[cfg(feature = \"listen-together\")] \
                 let page = page.with_initialization_script(banana_desktop::listen::panel_script());",
            ),
            (
                "what happens later comes back to the loop, on one clock",
                "late, send: Arc::new(move |event| { let _ = proxy.send_event(event); }), \
                 now_ms: Box::new(move || elapsed_ms(clock)),",
            ),
            (
                "the add-ons start in their sandbox, and tell the core what they find",
                "addons( data_dir, SandboxLauncher::new(data_dir), core.addon_sink(), Arc::clone(&memory_art),",
            ),
            (
                "they keep their covers with Banana's, and SoundCloud's session in its file",
                "Addons::new(data_dir, Box::new(launcher), sink) .with_covers(Covers::new(art)) \
                 .with_sessions(Box::new(SessionFile::new(data_dir)));",
            ),
            (
                "with Soloist's route beside them",
                "addons.with_spotify_route(SpotifyRoute::new(data_dir, Box::new(soloist)));",
            ),
            (
                "they go to the core with the first page, and Banana waits for the core at its end",
                "worker: Some(worker), addons, diag,",
            ),
            (
                "there is a mini window before the page is moved into it",
                "if let Event::UserEvent(UserEvent::WindowMode(WindowMode { mini: true, .. })) = &event \
                 { life.window_mut().mini.ensure(target); } let next = life.turn(event)",
            ),
            (
                "SoundCloud starts at the saved volume",
                "WidgetTransport::new(prefs.volume, prefs.muted)",
            ),
            (
                "its page opens in the loop, and what it says comes back there",
                "open_soundcloud(id, target, &soundcloud_proxy)",
            ),
            (
                "with the number of the page",
                "let _ = proxy.send_event(from_soundcloud(id, signal));",
            ),
            (
                "and the core hears of it",
                "let _ = soundcloud_core.send(message);",
            ),
            (
                "Banana's own song makes room in Control Center for the one that the page shows there",
                "let shows = soundcloud.is_in_control_center(); \
                 if let Some(error) = media.set_page_shows_song(shows, elapsed_ms(clock)) {",
            ),
            (
                "the window hears of everything and says how the loop goes on, and SoundCloud and the sign-in to it can ask \
                 for less sleep",
                "let next = life.turn(event).no_later_than(soundcloud.next_ms()); \
                 let next = next.no_later_than(sign_in.next_ms());",
            ),
            (
                "which the loop does",
                "} *control_flow = next.control_flow(clock);",
            ),
            (
                "the sign-in window hears of everything, and what it says comes back",
                "sign_in.turn(&event, target, elapsed_ms(clock), |number| { \
                 open_sign_in(target, &sign_in_proxy, number) });",
            ),
            (
                "and the core hears of it",
                "let _ = sign_in_core.send(message);",
            ),
            (
                "a click in the Dock brings that window back, in front of Banana's own",
                "let raise = matches!(event, Event::Reopen { .. }) && sign_in.is_open();",
            ),
            (
                "once Banana's own has asked to be shown",
                "if raise { let raise = SignInEvent::Command(SignInWindowCommand::Raise);",
            ),
            (
                "and the song to macOS, whatever the page and the window do",
                "if let (Some(media), Event::UserEvent(event)) = (&mut media, &event) { \
                 follow_media(media, event, &core, &ipc, elapsed_ms(clock)); }",
            ),
            (
                "a test run puts no second icon beside the one of the listener's own Banana",
                "let mut for_tray = takes_menu_bar_icon( cfg!(feature = \"cdp-test\"), \
                 std::env::var_os(\"BANANA_TEST_MENU_BAR_ICON\").is_some(), )",
            ),
            (
                "the icon in the menu bar waits for the loop to run",
                "if matches!(event, Event::NewEvents(StartCause::Init)) \
                 && let Some((core, proxy, diag)) = for_tray.take() {",
            ),
            (
                "and has the theme of the page from the start on",
                "tray = menu_bar_icon(start_frame, core, proxy, |line| log_both(&diag, line));",
            ),
            (
                "also when it changes",
                "UserEvent::WindowTheme(frame) => tray .set_christmas(*frame == Frame::Christmas)",
            ),
            (
                "the icon in the Dock has it from the start on too",
                "if matches!(event, Event::NewEvents(StartCause::Init)) { \
                 follow_in_dock(&mut dock_icon, start_frame); }",
            ),
            (
                "also when it changes",
                "if let Event::UserEvent(UserEvent::WindowTheme(frame)) = &event { \
                 follow_in_dock(&mut dock_icon, *frame); }",
            ),
            (
                "the icon in the menu bar shows what plays",
                "if let (Some(tray), Event::UserEvent(event)) = (&mut tray, &event) { \
                 follow_in_menu_bar(tray, event); }",
            ),
            (
                "that is what the core says last",
                "if let Outbound::Snapshot(snapshot) = message { \
                 tray.on_snapshot(snapshot).unwrap_or_else(failed); }",
            ),
            (
                "the menu of the Dock comes after that icon, whose handler it needs",
                "|line| log_both(&diag, line)); in_dock = dock_menu(",
            ),
            (
                "its Shuffle and Repeat follow the core",
                "if let (Some(menu), Event::UserEvent(event)) = (&in_dock, &event) { \
                 follow_in_dock_menu(menu, event); }",
            ),
            (
                "and show what it says last",
                "if let Outbound::Snapshot(snapshot) = message { menu.on_snapshot(snapshot); }",
            ),
        ] {
            assert!(source.contains(code), "{what}: {code}");
        }
        // What the media controls, the add-ons, the icon in the menu bar and the menu of the Dock miss is in the log.
        assert_eq!(source.matches("|line| log_both(&diag, line)").count(), 5);
        // The late start, the bar, the media keys, the menu bar, the core, SoundCloud, the window itself, and four from
        // the page: a link, its messages, that it has loaded and that it is gone.
        assert!(source.matches(".send_event(").count() >= 11);
    }

    /// What the player of the last run left on the disk goes at the start, also when nobody plays SoundCloud again. WebKit
    /// crashes when it is asked for that before it has made its first page, which only an opened Banana shows.
    #[test]
    fn the_old_files_of_soundcloud_go_once_webkit_has_made_a_page() {
        let source = source();
        let make = source.split("fn make_page(").nth(1).unwrap();
        let page = make.find(".build(&self.window)?;");
        assert!(page.is_some() && page < make.find("clear_folders(); Ok(page)"));
        assert_eq!(source.matches("clear_folders();").count(), 1);
    }

    /// Control Center has the song of the page or Banana's own, and which one depends on what the player has just heard.
    #[test]
    fn control_center_follows_the_player() {
        let source = source();
        let steps = [
            "event_loop.run_return(",
            "follow_media(media, event,",
            "soundcloud.turn(",
            "media.set_page_shows_song(",
        ]
        .map(|code| {
            assert_eq!(source.matches(code).count(), 1, "{code}");
            source.find(code)
        });
        assert!(steps.is_sorted(), "{steps:?}");
    }

    /// The window's turn ends with the last save, which can take seconds. A song from SoundCloud would play on that long.
    #[test]
    fn soundcloud_hears_of_the_end_before_the_last_save() {
        let source = source();
        let (soundcloud, window) = (
            source.find("soundcloud.turn(&event, elapsed_ms(clock), |id| {"),
            source.find("life.turn(event)"),
        );
        assert!(soundcloud.is_some() && soundcloud < window);
        // A window that is left there for as long would only be in the way.
        let sign_in = source.find("sign_in.turn(&event, target,");
        assert!(sign_in.is_some() && sign_in < window);
    }

    /// The core tells them its first song. At the end nothing plays any more while Banana waits for the last save, for the
    /// website and for the listener who reads its last message.
    #[test]
    fn the_media_controls_come_before_the_first_song_and_go_before_the_last_message() {
        let source = source();
        let at = |code: &str| {
            assert_eq!(source.matches(code).count(), 1, "{code}");
            source.find(code)
        };
        let steps = [
            "WindowBuilder::new()",
            "SystemMediaControls::new(",
            "CoreHandle::spawn_desktop_with_apple(",
            "event_loop.run_return(",
            "if matches!(event, Event::LoopDestroyed) { drop(media.take());",
            "life.turn(event)",
            "mac_alert::show",
        ]
        .map(at);
        assert!(steps.is_sorted(), "{steps:?}");
    }

    /// The window waits for the last save at the end. The icon and the menu of the Dock are gone by then, and not made before
    /// the loop runs.
    #[test]
    fn the_menus_outside_the_window_go_before_it_ends() {
        let source = source();
        let mut from = 0;
        for step in [
            "event_loop.run_return(",
            "if matches!(event, Event::LoopDestroyed) { drop(media.take()); drop(tray.take()); drop(in_dock.take()); }",
            "tray = menu_bar_icon(",
            "in_dock = dock_menu(",
            "follow_in_menu_bar(tray, event);",
            "follow_in_dock_menu(menu, event);",
            "life.turn(event)",
        ] {
            let found = source[from..].find(step);
            from += found.unwrap_or_else(|| panic!("not in its place: {step}")) + step.len();
        }
    }

    /// A second copy ends before it touches a file of the first. What does so is only reached with the hold on the folder.
    #[test]
    fn the_folder_is_locked_before_anything_in_it_is_read_or_written() {
        let source = source();
        let lock = source.find("mac_lock::acquire(");
        assert!(lock.is_some());
        for later in [
            "open_log(",
            "DiagLog::new(",
            "saved_settings(",
            "saved_library(",
            "FileBackend::new(",
            "roots_backend(",
            "SavedCache::load(",
            "ListenerData::open(",
            "themes::read(",
            "MiniWindow::new(",
        ] {
            assert!(lock < source.find(later), "{later}");
        }
    }

    /// With a table or a store of its own the art reader would find no cover.
    #[test]
    fn the_covers_come_from_the_library_that_the_core_scans() {
        let source = source();
        assert_eq!(source.matches("Indexes::new()").count(), 1);
        assert!(source.contains("let indexes = Arc::clone(&library.indexes);"));
        assert_eq!(source.matches("MemoryArt::default()").count(), 1);
        assert!(source.contains("ArtSources::new(indexes, memory_art)"));
        assert!(source.contains("ArtReader::spawn(Arc::new(sources),"));
        assert!(source.contains("banana_win32::small_jpeg(cover, art::SMALL_COVER_EDGE)"));
    }

    /// macOS sends the Command keys through the menus. They can only be made once the event loop is there, and they are
    /// gone as soon as the value that holds them is.
    #[test]
    fn the_menus_are_there_before_the_window_and_to_the_end_of_the_run() {
        let source = source();
        let menu = source.find("let _menu = mac_menu::install(&event_loop)");
        assert!(menu > source.find("::with_user_event().build()"));
        assert!(menu < source.find("WindowBuilder::new()"));
    }

    /// What the window is asked for goes on to tao, one call for each.
    #[test]
    fn the_window_on_the_screen_does_what_it_is_asked_for() {
        let source = source();
        for call in [
            "self.window.id()",
            "self.mini.active_window(&self.window)",
            "self.mini.window().map(Window::id)",
            "self.mini.apply(&self.window, page, mode, shown)",
            "if self.mini.is_active() { self.mini.remember(); }",
            "self.active().set_visible(shown)",
            "self.active().set_visible(false); CATransaction::flush();",
            "self.active().set_minimized(false)",
            "self.active().set_focus()",
            "self.window.set_background_color(Some(frame.background())); self.mini.paint(frame);",
            "self.active().is_minimized()",
            "self.active().is_focused()",
            "self.active().set_visible(false); CATransaction::flush();",
            "self.window.fullscreen().is_some()",
            "self.window.set_fullscreen(None)",
            "self.window.is_resizable()",
            "self.window.set_resizable(resizable)",
            "FolderPicker::open(self.active(), roots, closed)",
            "FolderPicker::open_soloist(self.active(), closed)",
            "self.links.open_soloist_page(page)",
            "self.links.open(link)",
            "self.links.open_sign_in(address)",
            "self.links.open_themes_folder(&self.data_dir)",
        ] {
            assert!(source.contains(call), "{call}");
        }
    }

    /// What a page has said and where it has been counts for that page alone, and its messages carry its number.
    #[test]
    fn a_page_starts_with_nothing_of_the_one_before_it() {
        let source = source();
        let make = source.split("fn make_page(").nth(1).unwrap();
        let (marks, page) = make.split_once("WebViewBuilder::new()").unwrap();
        assert_eq!(marks.matches("Cell::new(false)").count(), 2);
        assert_eq!(source.matches("Cell::new(").count(), 2);
        for code in [
            ".with_background_color(frame.background())",
            ".with_focused(focused)",
            "receive(&ipc, &request, &core, generation, &listens,",
            "page_load(generation, ",
            "UserEvent::PageProcessEnded { generation }",
        ] {
            assert!(page.contains(code), "{code}");
        }
        assert!(!page.contains("WebViewBuilder::new()"));
    }
}
