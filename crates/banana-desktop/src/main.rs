#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::io::{self, Write};
use std::process::ExitCode;

fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            let message = error.message();
            let _ = writeln!(io::stderr().lock(), "{message}");
            #[cfg(windows)]
            banana_win32::message_box("Banana", &message);
            ExitCode::from(error.exit_code())
        }
    }
}

#[cfg(not(windows))]
fn run() -> Result<u8, banana_desktop::shell::StartupError> {
    Err(banana_desktop::shell::StartupError::Setup(
        "Banana Desktop requires Windows",
    ))
}

#[cfg(windows)]
use desktop::run;

#[cfg(windows)]
mod desktop {
    use banana_desktop::{
        bridge::{IpcBridge, Probe, ProbeAction, guard_delivery_script, is_delivery_url},
        config,
        core_thread::{CoreEvent, CoreHandle},
        media::SystemMediaControls,
        shell::{
            APP_ICON_ORDINAL, EXIT_FATAL, INSTANCE_APP_ID, MediaPipeline, StartupError, TrayRoute,
            close_action, route_tray,
        },
        tray::Tray,
    };
    use banana_host::HostMode;
    use banana_ipc::{BRIDGE_INIT_SCRIPT, Outbound, UI_ORIGIN, to_ui_script};
    use banana_os::{CloseOutcome, InstanceGuard, InstanceOutcome, MediaKey, TrayAction};
    use banana_store::{FileBackend, load_prefs};
    use banana_win32::Win32InstanceGuard;
    use std::{
        borrow::Cow,
        cell::{Cell, OnceCell},
        ffi::c_void,
        io::{self, Write},
        path::Path,
        rc::Rc,
        time::{Duration, Instant},
    };
    use tao::{
        dpi::{LogicalSize, PhysicalPosition, PhysicalSize},
        event::{Event, WindowEvent},
        event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
        platform::{
            run_return::EventLoopExtRunReturn,
            windows::{IconExtWindows, WindowBuilderExtWindows, WindowExtWindows},
        },
        window::{Icon, Window, WindowBuilder},
    };
    use wry::{
        NewWindowResponse, PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder,
        WebViewBuilderExtWindows,
    };

    const BACKGROUND: (u8, u8, u8, u8) = (14, 13, 11, 255);
    const PROBE_INTERVAL: Duration = Duration::from_secs(2);
    /// The desktop app runs the demo engine until the live slice lands.
    const MODE: HostMode = HostMode::Demo;

    enum UserEvent {
        Deliver(Vec<Outbound>),
        Quit,
        PageLoad {
            generation: u64,
            finished: bool,
        },
        ProbeCallback(u64),
        Activate,
        Tray(TrayAction),
        MediaKey(MediaKey),
        Settings {
            keep_in_tray: bool,
            media_keys: bool,
        },
    }

    // Field order is drop order: media and tray go before the webview and window.
    struct DesktopView {
        media: Option<MediaPipeline<SystemMediaControls>>,
        tray: Option<Tray>,
        webview: Option<WebView>,
        context: WebContext,
        window: Window,
        ipc: Rc<IpcBridge>,
        generation: Rc<Cell<u64>>,
        core: CoreHandle,
        proxy: EventLoopProxy<UserEvent>,
    }

    impl DesktopView {
        fn rebuild(&mut self, generation: u64) -> wry::Result<()> {
            self.generation.set(generation);
            drop(self.webview.take());

            let ipc = Rc::clone(&self.ipc);
            let active_generation = Rc::clone(&self.generation);
            let core = self.core.clone();
            let proxy = self.proxy.clone();
            let webview = WebViewBuilder::new_with_web_context(&mut self.context)
                .with_background_color(BACKGROUND)
                .with_incognito(true)
                .with_devtools(false)
                .with_browser_accelerator_keys(false)
                .with_default_context_menus(false)
                .with_download_started_handler(|_, _| false)
                .with_additional_browser_args(config::browser_arguments())
                .with_https_scheme(true)
                .with_custom_protocol(config::CUSTOM_SCHEME.into(), |_, request| {
                    let uri = request.uri().to_string();
                    let (status, headers, body) =
                        config::serve_ui_asset(request.method().as_str(), &uri);
                    let mut response = wry::http::Response::builder().status(status);
                    for &(name, value) in headers {
                        response = response.header(name, value);
                    }
                    response
                        .body(Cow::Borrowed(body))
                        .expect("static UI response is valid")
                })
                .with_navigation_handler(|uri| config::is_navigation_allowed(&uri))
                .with_new_window_req_handler(|uri, _| {
                    if config::is_new_window_allowed(&uri) {
                        NewWindowResponse::Allow
                    } else {
                        NewWindowResponse::Deny
                    }
                })
                .with_ipc_handler(move |request| {
                    if active_generation.get() == generation {
                        ipc.receive(&request.uri().to_string(), request.body(), &core);
                    }
                })
                .with_initialization_script(BRIDGE_INIT_SCRIPT)
                .with_on_page_load_handler(move |event, url| {
                    if is_ui_page(&url) {
                        let _ = proxy.send_event(UserEvent::PageLoad {
                            generation,
                            finished: matches!(event, PageLoadEvent::Finished),
                        });
                    }
                })
                .with_bounds(view_bounds(self.window.inner_size()))
                .with_url(config::INITIAL_URL)
                // Wry destroys the container HWND on drop in child mode. The Tao window can stay.
                .build_as_child(&self.window)?;

            self.webview = Some(webview);
            Ok(())
        }

        fn resize(&self, size: PhysicalSize<u32>) {
            if let Some(webview) = &self.webview {
                let _ = webview.set_bounds(view_bounds(size));
            }
        }

        fn deliver(&self, messages: Vec<Outbound>) {
            if let Some(webview) = &self.webview {
                if !webview.url().is_ok_and(|url| is_delivery_url(&url)) {
                    let _ = writeln!(
                        io::stderr().lock(),
                        "webview delivery dropped count={}",
                        messages.len()
                    );
                    return;
                }
                for message in messages {
                    if let Ok(Some(script)) = to_ui_script(&message) {
                        // The document URL can change without a WebView navigation.
                        let _ = webview.evaluate_script(&guard_delivery_script(&script));
                    }
                }
            }
        }

        fn probe(&self, generation: u64) {
            if let Some(webview) = &self.webview {
                let proxy = self.proxy.clone();
                let _ = webview.evaluate_script_with_callback("1", move |_| {
                    let _ = proxy.send_event(UserEvent::ProbeCallback(generation));
                });
            }
        }

        /// Pushes every snapshot in `messages` to the system media panel, even
        /// when the page is not ready. Each error kind is logged once, by name.
        fn update_media(&mut self, messages: &[Outbound], now_ms: u64) {
            let Some(media) = self.media.as_mut() else {
                return;
            };
            for message in messages {
                if let Outbound::Snapshot(snapshot) = message
                    && let Some(error) = media.on_snapshot(snapshot, now_ms)
                {
                    let _ = writeln!(io::stderr().lock(), "media error {error:?}");
                }
            }
        }

        /// Shows, restores and focuses the window, then resyncs the page.
        fn show_window(&self) {
            self.window.set_visible(true);
            self.window.set_minimized(false);
            self.window.set_focus();
            if let Some(webview) = &self.webview {
                let _ = webview.focus();
            }
            let _ = self.core.activate();
        }

        fn run_action(&self, action: TrayAction, ready: bool, hidden: &mut bool) {
            match route_tray(action) {
                TrayRoute::ShowWindow => {
                    // Before the first page load the window stays hidden, so no blank frame shows.
                    if ready {
                        *hidden = false;
                        self.show_window();
                    }
                }
                TrayRoute::Quit => {
                    // If the core thread is gone, nothing would answer the quit
                    // request and the hidden process would stay. Quit directly.
                    if self.core.quit().is_err() {
                        let _ = self.proxy.send_event(UserEvent::Quit);
                    }
                }
                TrayRoute::Core(wire) => {
                    let _ = self.core.tray_action(wire);
                }
            }
        }
    }

    fn is_ui_page(url: &str) -> bool {
        url.strip_suffix('/') == Some(UI_ORIGIN)
    }

    fn view_bounds(size: PhysicalSize<u32>) -> Rect {
        Rect {
            position: PhysicalPosition::new(0, 0).into(),
            size: size.into(),
        }
    }

    fn elapsed_ms(clock: Instant) -> u64 {
        clock.elapsed().as_millis().try_into().unwrap_or(u64::MAX)
    }

    fn log(line: &str) {
        let _ = writeln!(io::stderr().lock(), "{line}");
    }

    pub(super) fn run() -> Result<u8, StartupError> {
        for (name, _) in std::env::vars_os() {
            // Match the name even when the value contains invalid Unicode.
            let name = name.to_string_lossy();
            if config::check_webview2_env([(name.as_ref(), "")], cfg!(feature = "cdp-test"))
                .is_err()
            {
                return Err(StartupError::Env(name.into_owned()));
            }
        }

        // Bound first, so it drops last and holds the instance mutex for the whole run.
        let mut guard = Win32InstanceGuard::new();
        match guard.acquire(INSTANCE_APP_ID) {
            Ok(InstanceOutcome::Primary) => {}
            Ok(InstanceOutcome::ForwardedToPrimary) => return Ok(0),
            Err(_) => return Err(StartupError::Setup("single instance check")),
        }

        let local_app_data = std::env::var_os("LOCALAPPDATA")
            .filter(|path| Path::new(path).is_absolute())
            .ok_or(StartupError::Setup("local app data folder"))?;
        let data_dir = config::ui_data_directory(Path::new(&local_app_data));
        if wry::webview_version().is_err() {
            return Err(StartupError::WebView2Missing);
        }
        std::fs::create_dir_all(&data_dir)
            .map_err(|_| StartupError::Setup("web view profile folder"))?;

        // Settings load before the window exists, so the first close and the
        // first media key already follow them. A bad file loads the defaults.
        let app_dir = config::app_data_directory(
            Path::new(&local_app_data),
            std::env::var_os("BANANA_DATA_DIR").as_deref(),
            cfg!(feature = "cdp-test"),
        );
        let prefs_store = FileBackend::new(app_dir.join(config::PREFS_FILE));
        let (prefs, prefs_warning) = load_prefs(&prefs_store);
        if prefs_warning.is_some() {
            log("settings reset to defaults");
        }
        let mut keep_in_tray = prefs.close_to_tray;
        let start_media_keys = prefs.media_keys;

        let mut builder = EventLoopBuilder::<UserEvent>::with_user_event();
        let slot: Rc<OnceCell<EventLoopProxy<UserEvent>>> = Rc::default();
        let hook_slot = Rc::clone(&slot);
        banana_win32::install_activation_hook(
            &mut builder,
            banana_win32::activate_message_id(),
            move || {
                if let Some(proxy) = hook_slot.get() {
                    let _ = proxy.send_event(UserEvent::Activate);
                }
            },
        );
        let mut event_loop = builder.build();
        let proxy = event_loop.create_proxy();
        let _ = slot.set(proxy.clone());

        // Resource 1 is the yellow app icon from banana.rc. A missing resource
        // is not fatal: Windows then shows its default icon.
        let app_icon = Icon::from_resource(APP_ICON_ORDINAL, None).ok();
        let window = WindowBuilder::new()
            .with_window_icon(app_icon.clone())
            .with_taskbar_icon(app_icon)
            .with_title(config::WINDOW_TITLE)
            .with_window_classname(config::WINDOW_CLASS)
            .with_min_inner_size(LogicalSize::new(320.0, 480.0))
            .with_inner_size(LogicalSize::new(1366.0, 860.0))
            .with_background_color(BACKGROUND)
            .with_visible(false)
            .build(&event_loop)
            .map_err(|_| StartupError::Setup("window"))?;

        let core_proxy = proxy.clone();
        let (core, worker) = CoreHandle::spawn_with_prefs(
            MODE,
            prefs,
            Box::new(prefs_store),
            move |event| {
                core_proxy
                    .send_event(match event {
                        CoreEvent::Deliver(messages) => UserEvent::Deliver(messages),
                        CoreEvent::Settings {
                            keep_in_tray,
                            media_keys,
                        } => UserEvent::Settings {
                            keep_in_tray,
                            media_keys,
                        },
                        CoreEvent::Quit => UserEvent::Quit,
                    })
                    .is_ok()
            },
            |_| {},
        )
        .map_err(|_| StartupError::Setup("core thread"))?;

        // Media controls attach once, before the first snapshot. A failure only
        // disables media keys.
        let media_proxy = proxy.clone();
        let media = match SystemMediaControls::new(window.hwnd() as *mut c_void) {
            Ok(controls) => match MediaPipeline::attach(
                controls,
                matches!(MODE, HostMode::Demo),
                Box::new(move |key| {
                    let _ = media_proxy.send_event(UserEvent::MediaKey(key));
                }),
            ) {
                Ok(mut pipeline) => {
                    pipeline.set_keys_enabled(start_media_keys);
                    Some(pipeline)
                }
                Err(_) => {
                    log("media unavailable");
                    None
                }
            },
            Err(_) => {
                log("media unavailable");
                None
            }
        };

        // Built once, on this thread: the tray handler slot accepts one registration.
        let tray_proxy = proxy.clone();
        let tray = match Tray::new(move |action| {
            let _ = tray_proxy.send_event(UserEvent::Tray(action));
        }) {
            Ok(tray) => Some(tray),
            Err(_) => {
                log("tray unavailable");
                None
            }
        };

        let mut view = DesktopView {
            media,
            tray,
            webview: None,
            context: WebContext::new(Some(data_dir)),
            window,
            ipc: Rc::default(),
            generation: Rc::default(),
            core,
            proxy,
        };
        let clock = Instant::now();
        let mut probe = Probe::default();
        view.rebuild(probe.generation())
            .map_err(|_| StartupError::Setup("web view"))?;
        probe.expect_load(elapsed_ms(clock));

        let mut next_probe = clock + PROBE_INTERVAL;
        let mut ready = false;
        // True while the user has the window hidden in the tray.
        let mut hidden = false;
        let status = event_loop.run_return(|event, _, control_flow| {
            *control_flow = ControlFlow::WaitUntil(next_probe);
            match event {
                Event::NewEvents(_) if Instant::now() >= next_probe => {
                    let now = Instant::now();
                    let now_ms = elapsed_ms(clock);
                    next_probe = now + PROBE_INTERVAL;
                    *control_flow = ControlFlow::WaitUntil(next_probe);
                    match probe.deadline(now_ms) {
                        ProbeAction::Send(generation) => view.probe(generation),
                        ProbeAction::Rebuild { generation, count } => {
                            ready = false;
                            log(&format!("webview rebuild count={count}"));
                            if view.rebuild(generation).is_err() {
                                log(&format!("webview rebuild failed count={count}"));
                                *control_flow = ControlFlow::ExitWithCode(EXIT_FATAL.into());
                            } else {
                                probe.expect_load(now_ms);
                            }
                        }
                        ProbeAction::Fatal { count } => {
                            log(&format!("webview rebuild limit reached count={count}"));
                            *control_flow = ControlFlow::ExitWithCode(EXIT_FATAL.into());
                        }
                    }
                }
                Event::UserEvent(UserEvent::Deliver(messages)) => {
                    view.update_media(&messages, elapsed_ms(clock));
                    if ready {
                        view.deliver(messages);
                    }
                }
                Event::UserEvent(UserEvent::Quit) => *control_flow = ControlFlow::Exit,
                Event::UserEvent(UserEvent::ProbeCallback(generation)) => {
                    probe.callback(generation)
                }
                Event::UserEvent(UserEvent::PageLoad {
                    generation,
                    finished,
                }) if generation == probe.generation() => {
                    ready = finished;
                    if ready {
                        probe.page_loaded(generation);
                        // A rebuild while the window sits in the tray must not pop it open.
                        if !hidden {
                            view.window.set_visible(true);
                        }
                        let _ = view.core.activate();
                    }
                }
                Event::UserEvent(UserEvent::Activate) => {
                    if ready {
                        hidden = false;
                        view.show_window();
                    }
                }
                Event::UserEvent(UserEvent::Tray(action)) => {
                    view.run_action(action, ready, &mut hidden);
                }
                Event::UserEvent(UserEvent::Settings {
                    keep_in_tray: keep,
                    media_keys,
                }) => {
                    keep_in_tray = keep;
                    if let Some(media) = view.media.as_mut() {
                        media.set_keys_enabled(media_keys);
                    }
                }
                Event::UserEvent(UserEvent::MediaKey(key)) => {
                    let action = view
                        .media
                        .as_mut()
                        .and_then(|media| media.on_key(key, elapsed_ms(clock)));
                    if let Some(action) = action {
                        view.run_action(action, ready, &mut hidden);
                    }
                }
                Event::WindowEvent {
                    event: WindowEvent::Resized(size),
                    ..
                } => view.resize(size),
                Event::WindowEvent {
                    event: WindowEvent::ScaleFactorChanged { new_inner_size, .. },
                    ..
                } => {
                    view.resize(*new_inner_size);
                }
                Event::WindowEvent {
                    event: WindowEvent::Focused(true),
                    ..
                } => {
                    if let Some(webview) = &view.webview {
                        let _ = webview.focus();
                    }
                }
                Event::WindowEvent {
                    event: WindowEvent::CloseRequested,
                    ..
                } => {
                    let _ = view.core.window_closed();
                    match close_action(view.tray.is_some(), keep_in_tray) {
                        CloseOutcome::HideToTray => {
                            hidden = true;
                            view.window.set_visible(false);
                        }
                        CloseOutcome::EndSession => {
                            let _ = view.core.quit();
                            *control_flow = ControlFlow::Exit;
                        }
                    }
                }
                _ => {}
            }
        });

        let _ = view.core.shutdown();
        let _ = worker.join();
        // Release in order: media detaches while the window exists, then the tray
        // icon goes, then the webview and window, and the instance mutex last.
        drop(view.media.take());
        drop(view.tray.take());
        drop(view.webview.take());
        drop(view);
        drop(guard);

        if status == i32::from(EXIT_FATAL) {
            banana_win32::message_box(
                "Banana",
                "Banana stopped because its web view kept failing. Start Banana again.",
            );
        }
        Ok(u8::try_from(status).unwrap_or(1))
    }
}
