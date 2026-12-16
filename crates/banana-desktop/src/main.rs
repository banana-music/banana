#![cfg_attr(windows, windows_subsystem = "windows")]

use std::io::{self, Write};
use std::process::ExitCode;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            let _ = writeln!(io::stderr().lock(), "{message}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(windows))]
fn run() -> Result<(), String> {
    Err("Banana Desktop requires Windows.".into())
}

#[cfg(windows)]
fn run() -> Result<(), String> {
    use banana_desktop::config;
    use std::borrow::Cow;
    use std::path::Path;
    use tao::dpi::LogicalSize;
    use tao::event::{Event, WindowEvent};
    use tao::event_loop::{ControlFlow, EventLoop};
    use tao::platform::windows::WindowBuilderExtWindows;
    use tao::window::WindowBuilder;
    use wry::{NewWindowResponse, WebContext, WebViewBuilder, WebViewBuilderExtWindows};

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

    let event_loop = EventLoop::new();
    let background = (16, 16, 18, 255);
    let window = WindowBuilder::new()
        .with_title(config::WINDOW_TITLE)
        .with_window_classname(config::WINDOW_CLASS)
        .with_min_inner_size(LogicalSize::new(320.0, 480.0))
        .with_inner_size(LogicalSize::new(1366.0, 860.0))
        .with_background_color(background)
        .build(&event_loop)
        .map_err(|_| "Banana could not open its window.")?;

    let mut web_context = WebContext::new(Some(data_dir));
    let webview = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_background_color(background)
        .with_incognito(true)
        .with_devtools(false)
        .with_browser_accelerator_keys(false)
        .with_default_context_menus(false)
        .with_download_started_handler(|_, _| false)
        .with_additional_browser_args(config::browser_arguments())
        .with_https_scheme(true)
        .with_custom_protocol(config::CUSTOM_SCHEME.into(), |_, request| {
            let uri = request.uri().to_string();
            let (status, headers, body) = config::serve_ui_asset(request.method().as_str(), &uri);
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
        .with_url(config::INITIAL_URL)
        .build(&window)
        .map_err(|_| "Banana could not initialize WebView2.")?;

    event_loop.run(move |event, _, control_flow| {
        let _keep_alive = (&webview, &web_context, &window);
        *control_flow = ControlFlow::Wait;
        if let Event::WindowEvent {
            event: WindowEvent::CloseRequested,
            ..
        } = event
        {
            *control_flow = ControlFlow::Exit;
        }
    })
}
