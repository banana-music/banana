#![cfg_attr(windows, windows_subsystem = "windows")]

use std::io::{self, Write};
use std::process::ExitCode;

fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code),
        Err(message) => {
            let _ = writeln!(io::stderr().lock(), "{message}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(windows))]
fn run() -> Result<u8, String> {
    Err("Banana Desktop requires Windows.".into())
}

#[cfg(windows)]
use desktop::run;

#[cfg(windows)]
mod desktop {
    use banana_desktop::{
        bridge::{IpcBridge, Probe, ProbeAction, guard_delivery_script, is_delivery_url},
        config,
        core_thread::{CoreEvent, CoreHandle},
    };
    use banana_ipc::{BRIDGE_INIT_SCRIPT, Outbound, UI_ORIGIN, to_ui_script};
    use std::{
        borrow::Cow,
        cell::Cell,
        io::{self, Write},
        path::Path,
        rc::Rc,
        time::{Duration, Instant},
    };
    use tao::{
        dpi::{LogicalSize, PhysicalPosition, PhysicalSize},
        event::{Event, WindowEvent},
        event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
        platform::{run_return::EventLoopExtRunReturn, windows::WindowBuilderExtWindows},
        window::{Window, WindowBuilder},
    };
    use wry::{
        NewWindowResponse, PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder,
        WebViewBuilderExtWindows,
    };

    const BACKGROUND: (u8, u8, u8, u8) = (16, 16, 18, 255);
    const PROBE_INTERVAL: Duration = Duration::from_secs(2);

    enum UserEvent {
        Deliver(Vec<Outbound>),
        Quit,
        PageLoad { generation: u64, finished: bool },
        ProbeCallback(u64),
    }

    struct DesktopView {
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

    pub(super) fn run() -> Result<u8, String> {
        for (name, _) in std::env::vars_os() {
            // Match the name even when the value contains invalid Unicode.
            config::check_webview2_env(
                [(name.to_string_lossy().as_ref(), "")],
                cfg!(feature = "cdp-test"),
            )?;
        }

        let local_app_data = std::env::var_os("LOCALAPPDATA")
            .filter(|path| Path::new(path).is_absolute())
            .ok_or("Banana needs an absolute LOCALAPPDATA path.")?;
        let data_dir = config::ui_data_directory(Path::new(&local_app_data));
        if wry::webview_version().is_err() {
            return Err(concat!(
                "Banana needs the Microsoft Edge WebView2 Runtime. ",
                "https://developer.microsoft.com/en-us/microsoft-edge/webview2/"
            )
            .into());
        }
        std::fs::create_dir_all(&data_dir)
            .map_err(|_| "Banana could not create its WebView2 profile directory.")?;

        let mut event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
        let window = WindowBuilder::new()
            .with_title(config::WINDOW_TITLE)
            .with_window_classname(config::WINDOW_CLASS)
            .with_min_inner_size(LogicalSize::new(320.0, 480.0))
            .with_inner_size(LogicalSize::new(1366.0, 860.0))
            .with_background_color(BACKGROUND)
            .build(&event_loop)
            .map_err(|_| "Banana could not open its window.")?;

        let proxy = event_loop.create_proxy();
        let core_proxy = proxy.clone();
        let (core, _worker) = CoreHandle::spawn(
            move |event| {
                core_proxy
                    .send_event(match event {
                        CoreEvent::Deliver(messages) => UserEvent::Deliver(messages),
                        CoreEvent::Quit => UserEvent::Quit,
                    })
                    .is_ok()
            },
            |_| {},
        )
        .map_err(|_| "Banana could not start its core thread.")?;

        let mut view = DesktopView {
            webview: None,
            context: WebContext::new(Some(data_dir)),
            window,
            ipc: Rc::default(),
            generation: Rc::default(),
            core,
            proxy,
        };
        let mut probe = Probe::default();
        view.rebuild(probe.generation())
            .map_err(|_| "Banana could not initialize WebView2.")?;

        let clock = Instant::now();
        let mut next_probe = clock + PROBE_INTERVAL;
        let mut ready = false;
        let status = event_loop.run_return(|event, _, control_flow| {
            *control_flow = ControlFlow::WaitUntil(next_probe);
            match event {
                Event::NewEvents(_) if Instant::now() >= next_probe => {
                    let now = Instant::now();
                    let now_ms = now
                        .duration_since(clock)
                        .as_millis()
                        .try_into()
                        .unwrap_or(u64::MAX);
                    next_probe = now + PROBE_INTERVAL;
                    *control_flow = ControlFlow::WaitUntil(next_probe);
                    match probe.deadline(now_ms) {
                        ProbeAction::Send(generation) => view.probe(generation),
                        ProbeAction::Rebuild { generation, count } => {
                            ready = false;
                            let _ = writeln!(io::stderr().lock(), "webview rebuild count={count}");
                            if view.rebuild(generation).is_err() {
                                let _ = writeln!(
                                    io::stderr().lock(),
                                    "webview rebuild failed count={count}"
                                );
                                *control_flow = ControlFlow::ExitWithCode(7);
                            }
                        }
                        ProbeAction::Fatal { count } => {
                            let _ = writeln!(
                                io::stderr().lock(),
                                "webview rebuild limit reached count={count}"
                            );
                            *control_flow = ControlFlow::ExitWithCode(7);
                        }
                    }
                }
                Event::UserEvent(UserEvent::Deliver(messages)) if ready => view.deliver(messages),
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
                        view.window.set_visible(true);
                        let _ = view.core.activate();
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
                    event: WindowEvent::CloseRequested,
                    ..
                } => {
                    let _ = view.core.window_closed();
                    let _ = view.core.quit();
                    *control_flow = ControlFlow::Exit;
                }
                _ => {}
            }
        });

        let _ = view.core.shutdown();
        Ok(u8::try_from(status).unwrap_or(1))
    }
}
