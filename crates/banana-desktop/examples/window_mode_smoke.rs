//! A desktop smoke test for the mini player's window handling (window_mode.rs), without starting Banana itself.
//!
//! It opens a plain window the size of the app's, then drives the real `WindowModes` through the cases that matter on a real
//! Windows desktop: maximized to mini and back, a normal window to mini and back, and the always-on-top pin on and off. Each
//! step is checked against what the OS reports and the result is printed. It exits 0 when every check holds, 1 otherwise.
//!
//!     cargo run -p banana-desktop --example window_mode_smoke
//!
//! The window is shown for about three seconds, and it is a separate process: it never touches a running Banana (which would
//! forward to its own instance).
// A smoke test reports on the terminal.
#![allow(clippy::print_stdout)]

#[cfg(not(windows))]
fn main() {
    println!("window_mode_smoke needs Windows");
}

#[cfg(windows)]
fn check(failures: &mut u32, name: &str, ok: bool, detail: String) {
    println!("{} {name}: {detail}", if ok { "ok  " } else { "FAIL" });
    if !ok {
        *failures += 1;
    }
}

#[cfg(windows)]
fn main() {
    use banana_desktop::window_mode::{MINI_SIZE, NORMAL_MIN, WindowModes};
    use std::time::{Duration, Instant};
    use tao::{
        dpi::LogicalSize,
        event::{Event, StartCause},
        event_loop::{ControlFlow, EventLoop},
        window::WindowBuilder,
    };

    let event_loop = EventLoop::new();
    let window = WindowBuilder::new()
        .with_title("Banana window mode smoke test")
        .with_min_inner_size(LogicalSize::new(NORMAL_MIN.0, NORMAL_MIN.1))
        .with_inner_size(LogicalSize::new(1100.0, 700.0))
        .build(&event_loop)
        .expect("window");
    let mut modes = WindowModes::default();
    let mut failures = 0u32;
    let mut step = 0usize;
    let mut original = None;
    let gap = Duration::from_millis(600);
    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::WaitUntil(Instant::now() + gap);
        if !matches!(
            event,
            Event::NewEvents(StartCause::ResumeTimeReached { .. } | StartCause::Init)
        ) {
            return;
        }
        let scale = window.scale_factor();
        let logical = |w: &tao::window::Window| w.inner_size().to_logical::<f64>(scale);
        match step {
            0 => {
                original = Some((window.inner_size(), window.outer_position().ok()));
                check(
                    &mut failures,
                    "normal window starts big",
                    logical(&window).width >= NORMAL_MIN.0 && !window.is_always_on_top(),
                    format!("{:?}", logical(&window)),
                );
            }
            1 => {
                modes.apply(&window, true, true);
            }
            2 => {
                let size = logical(&window);
                check(
                    &mut failures,
                    "mini: compact size",
                    (size.width - MINI_SIZE.0).abs() <= 2.0
                        && (size.height - MINI_SIZE.1).abs() <= 2.0,
                    format!("{size:?}, wanted {MINI_SIZE:?}"),
                );
                check(
                    &mut failures,
                    "mini: always on top",
                    window.is_always_on_top(),
                    String::new(),
                );
                check(
                    &mut failures,
                    "mini: remembered as mini",
                    modes.is_mini(),
                    String::new(),
                );
                // The mini player sits inside the work area: the screen minus the taskbar.
                let (left, top, right, bottom) =
                    banana_win32::work_area::of_window(&window).expect("work area");
                let pos = window.outer_position().expect("position");
                let outer = window.outer_size();
                check(
                    &mut failures,
                    "mini: inside the work area (clear of the taskbar), in the bottom right",
                    pos.x >= left
                        && pos.y >= top
                        && i64::from(pos.x) + i64::from(outer.width) <= i64::from(right)
                        && i64::from(pos.y) + i64::from(outer.height) <= i64::from(bottom),
                    format!(
                        "at {pos:?}, size {outer:?}, work area {left},{top} to {right},{bottom}"
                    ),
                );
                modes.apply(&window, true, false);
            }
            3 => {
                check(
                    &mut failures,
                    "mini: pin off lets go",
                    !window.is_always_on_top(),
                    String::new(),
                );
                check(
                    &mut failures,
                    "mini: still compact after a pin change",
                    (logical(&window).width - MINI_SIZE.0).abs() <= 2.0,
                    String::new(),
                );
                modes.apply(&window, false, false);
            }
            4 => {
                let (size, pos) = original.expect("original");
                // The OS may round a size by a pixel at a fractional display scale; it must not drift over repeated trips.
                let near = |a: tao::dpi::PhysicalSize<u32>, b: tao::dpi::PhysicalSize<u32>| {
                    a.width.abs_diff(b.width) <= 1 && a.height.abs_diff(b.height) <= 1
                };
                check(
                    &mut failures,
                    "back: the old size (within a pixel)",
                    near(window.inner_size(), size),
                    format!("{:?} vs {:?}", window.inner_size(), size),
                );
                for _ in 0..5 {
                    modes.apply(&window, true, true);
                    modes.apply(&window, false, false);
                }
                check(
                    &mut failures,
                    "five more round trips: the size does not drift",
                    near(window.inner_size(), size),
                    format!("{:?} vs {:?}", window.inner_size(), size),
                );
                check(
                    &mut failures,
                    "back: the old place",
                    window.outer_position().ok() == pos,
                    format!("{:?} vs {pos:?}", window.outer_position().ok()),
                );
                check(
                    &mut failures,
                    "back: not on top, not mini",
                    !window.is_always_on_top() && !modes.is_mini(),
                    String::new(),
                );
                // A repeated "leave" changes nothing.
                modes.apply(&window, false, false);
                window.set_maximized(true);
            }
            5 => {
                check(
                    &mut failures,
                    "maximized before mini",
                    window.is_maximized(),
                    String::new(),
                );
                modes.apply(&window, true, true);
            }
            6 => {
                check(
                    &mut failures,
                    "maximized to mini: compact and not maximized",
                    !window.is_maximized() && (logical(&window).width - MINI_SIZE.0).abs() <= 2.0,
                    format!("{:?}", logical(&window)),
                );
                modes.apply(&window, false, false);
            }
            7 => {
                check(
                    &mut failures,
                    "mini to maximized: maximized again, not on top",
                    window.is_maximized() && !window.is_always_on_top(),
                    String::new(),
                );
                window.set_maximized(false);
            }
            _ => {
                println!(
                    "{}",
                    if failures == 0 {
                        "window mode smoke test: all checks passed"
                    } else {
                        "window mode smoke test: FAILED"
                    }
                );
                std::process::exit(i32::from(failures != 0));
            }
        }
        step += 1;
    });
}
