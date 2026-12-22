//! Exercises the real mini window and its WebView on a Windows desktop.
//!
//!     cargo run -p banana-desktop --example window_mode_smoke
//!
//! Uses a temporary geometry file and never starts the Banana app.
#![allow(clippy::print_stdout)]

#[cfg(not(windows))]
fn main() {
    println!("window_mode_smoke needs Windows");
}

#[cfg(windows)]
fn main() {
    use banana_desktop::window_mode::WindowModes;
    use banana_win32::window_chrome::Frame;
    use std::time::{Duration, Instant};
    use tao::{
        dpi::{LogicalSize, PhysicalPosition},
        event::{Event, StartCause},
        event_loop::{ControlFlow, EventLoopBuilder},
        platform::run_return::EventLoopExtRunReturn,
        window::WindowBuilder,
    };
    use wry::WebViewBuilder;

    let mut event_loop = EventLoopBuilder::<String>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let main = WindowBuilder::new()
        .with_title("Banana window mode smoke test")
        .with_inner_size(LogicalSize::new(1100.0, 700.0))
        .with_maximized(true)
        .build(&event_loop)
        .expect("main window");
    let app_dir = std::env::temp_dir().join(format!("banana-mini-smoke-{}", std::process::id()));
    let mut modes = WindowModes::new(&app_dir);
    let webview = WebViewBuilder::new()
        .with_html("<p>Banana mini window test</p>")
        .with_initialization_script("window.bananaSmokeValue = 41")
        .build_as_child(&main)
        .expect("webview");
    let mut resized = None;
    let mut step = 0;
    let gap = Duration::from_millis(350);
    let status = event_loop.run_return(|event, target, flow| {
        if let Event::UserEvent(value) = event {
            assert_eq!(value, "42", "the same page survived both window moves");
            *flow = ControlFlow::Exit;
            return;
        }
        if !matches!(
            event,
            Event::NewEvents(StartCause::ResumeTimeReached { .. } | StartCause::Init)
        ) {
            return;
        }
        *flow = ControlFlow::WaitUntil(Instant::now() + gap);
        match step {
            0 => {
                assert!(main.is_maximized());
                modes.ensure_mini(target, &main, Frame::Dark).expect("mini");
                modes
                    .apply(&main, &webview, true, true, true)
                    .expect("enter mini");
            }
            1 => {
                let mini = modes.active_window(&main);
                assert_ne!(main.id(), mini.id());
                assert!(!main.is_visible() && mini.is_visible());
                assert!(!mini.is_maximized() && mini.is_always_on_top());
                let (left, top, right, bottom) =
                    banana_win32::work_area::of_window(mini).expect("work area");
                let pos = mini.outer_position().expect("position");
                let outer = mini.outer_size();
                assert!(pos.x >= left && pos.y >= top);
                assert!(i64::from(pos.x) + i64::from(outer.width) <= i64::from(right));
                assert!(i64::from(pos.y) + i64::from(outer.height) <= i64::from(bottom));
                mini.set_inner_size(LogicalSize::new(405.0, 184.0));
                mini.set_outer_position(PhysicalPosition::new(left + 20, top + 20));
                webview
                    .evaluate_script("window.bananaSmokeValue++")
                    .expect("evaluate");
                modes
                    .apply(&main, &webview, true, false, true)
                    .expect("unpin");
            }
            2 => {
                let mini = modes.active_window(&main);
                assert!(!mini.is_always_on_top());
                resized = Some((mini.outer_position().expect("position"), mini.inner_size()));
                modes
                    .apply(&main, &webview, false, false, true)
                    .expect("return to main");
            }
            3 => {
                assert!(main.is_visible() && main.is_maximized());
                assert!(!modes.mini().expect("mini").is_visible());
                modes = WindowModes::new(&app_dir);
                modes
                    .ensure_mini(target, &main, Frame::Light)
                    .expect("reopen mini");
                modes
                    .apply(&main, &webview, true, true, true)
                    .expect("enter mini again");
            }
            4 => {
                let mini = modes.active_window(&main);
                assert_eq!(
                    resized,
                    Some((mini.outer_position().expect("position"), mini.inner_size()))
                );
                modes
                    .apply(&main, &webview, false, false, true)
                    .expect("return to main again");
                let proxy = proxy.clone();
                webview
                    .evaluate_script_with_callback("window.bananaSmokeValue", move |value| {
                        let _ = proxy.send_event(value);
                    })
                    .expect("read page value");
            }
            5..=12 => {}
            _ => *flow = ControlFlow::ExitWithCode(1),
        }
        step += 1;
    });
    drop(webview);
    drop(modes);
    let _ = std::fs::remove_file(app_dir.join("mini-window.json"));
    let _ = std::fs::remove_dir(app_dir);
    assert_eq!(status, 0, "the smoke test timed out");
    println!("Mini window, pin, geometry and shared WebView checks passed");
}
