//! The mini player's own window on macOS. The page moves into it and back, as `window_mode.rs` does it on Windows.

use crate::{bridge::WindowMode, mac_window::log};
use banana_os::Frame;
use banana_store::{FileBackend, PrefsBackend};
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSScreen, NSView, NSWindow, NSWindowCollectionBehavior};
use serde::{Deserialize, Serialize};
use std::path::Path;
use tao::{
    dpi::LogicalSize,
    event_loop::EventLoopWindowTarget,
    platform::macos::{WindowBuilderExtMacOS, WindowExtMacOS},
    window::{Window, WindowBuilder},
};
use wry::{WebView, WebViewExtMacOS};

// These as on Windows.
const MINI_SIZE: (f64, f64) = (380.0, 176.0);
const MINI_MIN: (f64, f64) = (300.0, 140.0);
const MINI_MARGIN: f64 = 24.0;

/// A window with its title bar, or a part of the screens. macOS counts in points from the bottom left of the first screen, and
/// they mean the same on every screen.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
struct Area {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// A screen, and what the menu bar and the Dock leave free of it.
#[derive(Clone, Copy, Debug)]
struct Display {
    whole: Area,
    free: Area,
}

impl Area {
    /// Whether the mini window can be like this. The file it comes from can hold anything.
    fn valid(&self) -> bool {
        self.x.abs() <= 1e6
            && self.y.abs() <= 1e6
            && (MINI_MIN.0..=8192.0).contains(&self.width)
            && (MINI_MIN.1..=8192.0).contains(&self.height)
    }

    /// How far the middle of `window` is from here, squared. 0 when it is in here.
    fn distance(&self, window: &Self) -> f64 {
        let beyond = |at: f64, from: f64, size: f64| at - at.clamp(from, from + size);
        let x = beyond(window.x + window.width / 2.0, self.x, self.width);
        let y = beyond(window.y + window.height / 2.0, self.y, self.height);
        x * x + y * y
    }

    /// The same window, as a whole in `free`. When it is larger, its title bar and its left edge are.
    fn inside(self, free: &Self) -> Self {
        Self {
            x: self.x.min(free.x + free.width - self.width).max(free.x),
            y: self.y.max(free.y).min(free.y + free.height - self.height),
            ..self
        }
    }

    /// The first place of the mini window, at the bottom right.
    fn in_corner(self, free: &Self) -> Self {
        let corner = Self {
            x: free.x + free.width - self.width - MINI_MARGIN,
            y: free.y + MINI_MARGIN,
            ..self
        };
        corner.inside(free)
    }
}

/// The screen that has the window, or the nearest one.
fn nearest<'a>(displays: &'a [Display], window: &Area) -> Option<&'a Display> {
    displays.iter().min_by(|one, other| {
        let distance = |display: &Display| display.whole.distance(window);
        distance(one).total_cmp(&distance(other))
    })
}

/// Where the mini window opens for the first time in a run: where it was in the last one, or in the corner of the screen that
/// has the main window. `new` is the window as it was made.
fn first_place(saved: Option<Area>, new: Area, main: &Area, displays: &[Display]) -> Area {
    match saved {
        Some(saved) => {
            nearest(displays, &saved).map_or(saved, |display| saved.inside(&display.free))
        }
        None => nearest(displays, main).map_or(new, |display| new.in_corner(&display.free)),
    }
}

/// Where a window that was off the screen comes back: where it was, unless that screen is gone.
fn next_place(was: Area, displays: &[Display]) -> Area {
    match nearest(displays, &was) {
        Some(display) if display.whole.distance(&was) > 0.0 => was.inside(&display.free),
        _ => was,
    }
}

fn area_of(window: &NSWindow) -> Area {
    let frame = window.frame();
    Area {
        x: frame.origin.x,
        y: frame.origin.y,
        width: frame.size.width,
        height: frame.size.height,
    }
}

fn put(window: &NSWindow, area: Area) {
    let mut frame = window.frame();
    (frame.origin.x, frame.origin.y) = (area.x, area.y);
    (frame.size.width, frame.size.height) = (area.width, area.height);
    window.setFrame_display(frame, false);
}

fn displays() -> Vec<Display> {
    let Some(thread) = MainThreadMarker::new() else {
        return Vec::new();
    };
    let screens = NSScreen::screens(thread).to_vec();
    let displays = screens.iter().map(|screen| {
        let (whole, free) = (screen.frame(), screen.visibleFrame());
        Display {
            whole: Area {
                x: whole.origin.x,
                y: whole.origin.y,
                width: whole.size.width,
                height: whole.size.height,
            },
            free: Area {
                x: free.origin.x,
                y: free.origin.y,
                width: free.size.width,
                height: free.size.height,
            },
        }
    });
    displays.collect()
}

/// The mini window, from the first time it is asked for, and which of the two windows has the page.
#[derive(Debug)]
pub struct MiniWindow {
    window: Option<Window>,
    /// The same one as AppKit has it, once the page has been in it.
    native: Option<Retained<NSWindow>>,
    active: bool,
    file: FileBackend,
    saved: Option<Area>,
}

impl MiniWindow {
    pub fn new(data_dir: &Path) -> Self {
        let file = FileBackend::with_max_bytes(data_dir.join("mini-window.json"), 512);
        let saved = file
            .read()
            .ok()
            .flatten()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .filter(Area::valid);
        Self {
            window: None,
            native: None,
            active: false,
            file,
            saved,
        }
    }

    pub fn window(&self) -> Option<&Window> {
        self.window.as_ref()
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    /// The window that has the page.
    pub fn active_window<'a>(&'a self, main: &'a Window) -> &'a Window {
        self.window.as_ref().filter(|_| self.active).unwrap_or(main)
    }

    /// Makes the window when there is none yet. Only the loop can, so it does this before it passes the page's wish on.
    pub fn ensure<T: 'static>(&mut self, target: &EventLoopWindowTarget<T>) {
        if self.window.is_some() {
            return;
        }
        let window = WindowBuilder::new()
            .with_title("Banana Mini Player")
            .with_min_inner_size(LogicalSize::new(MINI_MIN.0, MINI_MIN.1))
            .with_inner_size(LogicalSize::new(MINI_SIZE.0, MINI_SIZE.1))
            .with_maximizable(false)
            // As the main window's (mac.rs).
            .with_titlebar_transparent(true)
            .with_title_hidden(true)
            .with_visible(false)
            .build(target);
        match window {
            Ok(window) => self.window = Some(window),
            Err(error) => log(&format!("mini window failed: {error}")),
        }
    }

    pub fn paint(&self, frame: Frame) {
        if let Some(window) = &self.window {
            window.set_background_color(Some(frame.background()));
        }
    }

    /// Moves the page to the window that `mode` asks for. When that fails, the page stays where it is.
    pub fn apply(
        &mut self,
        main: &Window,
        page: &WebView,
        mode: WindowMode,
        show: bool,
    ) -> Result<(), &'static str> {
        if self.active == mode.mini {
            if self.active
                && let Some(window) = &self.window
            {
                window.set_always_on_top(mode.on_top);
            }
            return Ok(());
        }
        let mini = self.window.as_ref().ok_or("no mini window")?;
        let (old, new) = if mode.mini {
            (main, mini)
        } else {
            (mini, main)
        };
        let from = page.ns_window();
        let left = area_of(&from);
        page.reparent(new.ns_window().cast())
            .map_err(|_| "move the page")?;
        self.active = mode.mini;
        // A dialog on the window that goes away would go with it and never say that it closed. The core waits for that before
        // it opens the next one. So it ends here with nothing picked, as by its Cancel button. A page that was made anew is in
        // the main window from the start, so `from` is not always the window that goes.
        let hides = if mode.mini {
            Some(&from)
        } else {
            self.native.as_ref()
        };
        if let Some(window) = hides
            && let Some(sheet) = window.attachedSheet()
        {
            window.endSheet(&sheet);
        }
        let native = page.ns_window();
        let first = mode.mini && self.native.is_none();
        if first && let Some(thread) = MainThreadMarker::new() {
            // Around the page tao's own view would take every key that the page leaves alone, and WebKit would not give it back
            // to the menus: no Command+Q, no Command+C. The main window has a view of wry's there.
            let holder = NSView::new(thread);
            native.setContentView(Some(&holder));
            holder.addSubview(&page.webview());
        }
        // wry leaves the page as large as it was. From here on it follows the window by itself.
        if let Some(content) = native.contentView() {
            page.webview().setFrame(content.bounds());
        }
        let displays = displays();
        if first {
            // There is no full screen for a player this small. The menu would offer it otherwise.
            native.setCollectionBehavior(NSWindowCollectionBehavior::FullScreenNone);
            let place = first_place(self.saved, area_of(&native), &left, &displays);
            put(&native, place);
            self.native = Some(native);
        } else {
            let was = area_of(&native);
            let place = next_place(was, &displays);
            if place != was {
                put(&native, place);
            }
        }
        if mode.mini {
            new.set_always_on_top(mode.on_top);
        }
        // Before the window is there, as when it comes back from the Dock.
        let _ = page.focus();
        if show {
            new.set_visible(true);
            new.set_minimized(false);
        }
        old.set_visible(false);
        if !mode.mini {
            old.set_always_on_top(false);
            self.remember();
        }
        Ok(())
    }

    /// Saves where the listener has put the mini window.
    pub fn remember(&mut self) {
        if self.window.as_ref().is_none_or(Window::is_minimized) {
            return;
        }
        let place = self.native.as_deref().map(area_of).filter(Area::valid);
        if place != self.saved
            && let Some(place) = place
            && let Ok(bytes) = serde_json::to_vec(&place)
            && self.file.write_atomic(&bytes).is_ok()
        {
            self.saved = Some(place);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const fn area(x: f64, y: f64, width: f64, height: f64) -> Area {
        Area {
            x,
            y,
            width,
            height,
        }
    }

    /// A MacBook with the Dock at the bottom, and a large screen to its right.
    const LAPTOP: Display = Display {
        whole: area(0.0, 0.0, 1512.0, 982.0),
        free: area(0.0, 70.0, 1512.0, 879.0),
    };
    const DESK: Display = Display {
        whole: area(1512.0, -200.0, 2560.0, 1440.0),
        free: area(1512.0, -200.0, 2560.0, 1415.0),
    };
    const NEW: Area = area(566.0, 500.0, 380.0, 204.0);

    #[test]
    fn the_first_one_is_at_the_bottom_right_of_the_screen_with_the_main_window() {
        let on = |main| first_place(None, NEW, &main, &[LAPTOP, DESK]);
        let left = area(73.0, 60.0, 1366.0, 888.0);
        assert_eq!(on(left), area(1108.0, 94.0, 380.0, 204.0));
        let right = area(1600.0, 100.0, 1366.0, 888.0);
        assert_eq!(on(right), area(3668.0, -176.0, 380.0, 204.0));
        // Most of the window is on the right one.
        let across = area(1400.0, 100.0, 1366.0, 888.0);
        assert_eq!(on(across), on(right));
        assert_eq!(first_place(None, NEW, &left, &[]), NEW, "nothing is known");
    }

    #[test]
    fn the_next_run_opens_it_where_it_was_as_a_whole_on_a_screen_that_is_there() {
        let on = |saved, displays: &[Display]| first_place(Some(saved), NEW, &NEW, displays);
        let both = [LAPTOP, DESK];
        let there = area(1700.0, 900.0, 460.0, 218.0);
        assert_eq!(on(there, &both), there);
        assert_eq!(on(there, &[]), there);
        // Its screen is gone.
        assert_eq!(on(there, &[LAPTOP]), area(1052.0, 731.0, 460.0, 218.0));
        // Partly beyond the edges, and under the Dock.
        assert_eq!(
            on(area(-250.0, 10.0, 380.0, 204.0), &both),
            area(0.0, 70.0, 380.0, 204.0)
        );
        // Larger than the screen: the title bar shows.
        assert_eq!(
            on(area(-50.0, -40.0, 2000.0, 1200.0), &[LAPTOP]),
            area(0.0, -251.0, 2000.0, 1200.0)
        );
    }

    #[test]
    fn a_window_stays_where_the_listener_put_it_as_long_as_that_screen_is_there() {
        let both = [LAPTOP, DESK];
        for here in [
            area(1700.0, 900.0, 380.0, 204.0),
            // Partly beyond the edge, across both screens, and behind the Dock.
            area(-150.0, 300.0, 380.0, 204.0),
            area(1400.0, 300.0, 1366.0, 888.0),
            area(300.0, 0.0, 380.0, 204.0),
        ] {
            assert_eq!(next_place(here, &both), here);
        }
        let main = area(1600.0, -100.0, 1366.0, 888.0);
        assert_eq!(
            next_place(main, &[LAPTOP]),
            area(146.0, 61.0, 1366.0, 888.0)
        );
        assert_eq!(next_place(main, &[]), main);
    }

    /// macOS says nothing of a dialog whose window was hidden, and then no further one opens. No window can open in a unit
    /// test, so this reads the code: the dialog ends, whichever way the page moves, and before its window is hidden.
    #[test]
    fn a_dialog_ends_before_its_window_is_hidden() {
        let source = include_str!("mac_mini.rs");
        let code: Vec<_> = source
            .split("#[cfg(test)]")
            .next()
            .unwrap()
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .flat_map(str::split_whitespace)
            .collect();
        let code = code.join(" ");
        let moved = "self.active = mode.mini; \
                     let hides = if mode.mini { Some(&from) } else { self.native.as_ref() }; \
                     if let Some(window) = hides && let Some(sheet) = window.attachedSheet() \
                     { window.endSheet(&sheet); }";
        let ended = code.find(moved);
        assert!(ended.is_some());
        assert!(code.find("let from = page.ns_window();") < code.find("page.reparent("));
        assert!(ended < code.find("new.set_visible(true)"));
        assert!(ended < code.find("old.set_visible(false)"));
    }

    #[test]
    fn a_file_that_is_damaged_or_empty_counts_as_none() {
        let dir = std::env::temp_dir().join(format!("banana-mini-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("mini-window.json");
        let read = || MiniWindow::new(&dir).saved;
        assert_eq!(read(), None, "there is none yet");
        let good = r#"{"x":-1800,"y":100.5,"width":410.0,"height":186}"#;
        fs::write(&file, good).unwrap();
        assert_eq!(read(), Some(area(-1800.0, 100.5, 410.0, 186.0)));
        for bad in [
            "",
            "null",
            "{",
            r#"{"x":0,"y":0,"width":380}"#,
            r#"{"x":"0","y":0,"width":380,"height":176}"#,
            r#"{"x":0,"y":0,"width":290,"height":176}"#,
            r#"{"x":0,"y":0,"width":380,"height":9000}"#,
            r#"{"x":1e300,"y":0,"width":380,"height":176}"#,
        ] {
            fs::write(&file, bad).unwrap();
            assert_eq!(read(), None, "{bad}");
        }
        fs::remove_dir_all(&dir).unwrap();
    }
}
