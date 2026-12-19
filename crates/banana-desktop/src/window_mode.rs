//! The mini player's native window handling. The page asks for it with the local `windowMode` op (bridge.rs); this module
//! shrinks the one window into a compact player, keeps it above other windows when asked, and puts the normal window back
//! exactly as it was. Playback is never touched: the page stays loaded in the same web view.
use tao::{
    dpi::{LogicalSize, PhysicalPosition},
    window::Window,
};

/// The mini player's inner size, its smallest size, and the normal window's smallest size (the same 720 by 560 the window is
/// built with). All logical pixels.
pub const MINI_SIZE: (f64, f64) = (380.0, 176.0);
pub const MINI_MIN: (f64, f64) = (300.0, 140.0);
pub const NORMAL_MIN: (f64, f64) = (720.0, 560.0);
/// The gap the mini player keeps from the usable screen's right and bottom edges the first time it opens.
pub const MINI_MARGIN: (f64, f64) = (24.0, 24.0);

/// What leaving the mini player puts back.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NormalWindow {
    /// Logical, so a restore on a screen with another scale factor comes back the same size on screen.
    pub size: LogicalSize<f64>,
    pub position: Option<PhysicalPosition<i32>>,
    pub maximized: bool,
}

/// The state the mini player keeps between calls.
#[derive(Debug, Default)]
pub struct WindowModes {
    /// The window as it was before the mini player shrank it; `Some` while the mini player is on.
    normal: Option<NormalWindow>,
    /// Where the mini player last sat, so it comes back to the same spot.
    mini_at: Option<PhysicalPosition<i32>>,
}

impl WindowModes {
    pub fn is_mini(&self) -> bool {
        self.normal.is_some()
    }

    /// Moves the window into the mini player (`mini`, always on top when `on_top`), or puts the normal window back (size,
    /// place and maximized state). Asking again for the mode it is already in only updates the pin.
    pub fn apply(&mut self, window: &Window, mini: bool, on_top: bool) {
        if mini {
            if self.normal.is_none() {
                // Take the window out of the maximized state first: the size to come back to is the restored one.
                let maximized = window.is_maximized();
                if maximized {
                    window.set_maximized(false);
                }
                self.normal = Some(NormalWindow {
                    size: window.inner_size().to_logical(window.scale_factor()),
                    position: window.outer_position().ok(),
                    maximized,
                });
                // The smallest size goes down before the size does, so the window can reach the mini size.
                window.set_min_inner_size(Some(LogicalSize::new(MINI_MIN.0, MINI_MIN.1)));
                window.set_inner_size(LogicalSize::new(MINI_SIZE.0, MINI_SIZE.1));
                if let Some(at) = self.mini_at.or_else(|| corner(window)) {
                    window.set_outer_position(at);
                }
            }
            window.set_always_on_top(on_top);
        } else if let Some(normal) = self.normal.take() {
            self.mini_at = window.outer_position().ok();
            window.set_always_on_top(false);
            // The smallest size goes back up first, then the old size, place and state.
            window.set_min_inner_size(Some(LogicalSize::new(NORMAL_MIN.0, NORMAL_MIN.1)));
            window.set_inner_size(normal.size);
            if let Some(at) = normal.position {
                window.set_outer_position(at);
            }
            if normal.maximized {
                window.set_maximized(true);
            }
        }
    }
}

/// The bottom right corner of the usable screen (the work area, clear of a taskbar on any side), for the mini player's first
/// place. Without a work area it falls back to the whole monitor.
fn corner(window: &Window) -> Option<PhysicalPosition<i32>> {
    let (left, top, right, bottom) = match banana_win32::work_area::of_window(window) {
        Some(area) => area,
        None => {
            let monitor = window.current_monitor()?;
            let (at, size) = (monitor.position(), monitor.size());
            (
                at.x,
                at.y,
                at.x + i32::try_from(size.width).ok()?,
                at.y + i32::try_from(size.height).ok()?,
            )
        }
    };
    let (size, scale) = (window.outer_size(), window.scale_factor());
    let x = right - i32::try_from(size.width).ok()? - (MINI_MARGIN.0 * scale) as i32;
    let y = bottom - i32::try_from(size.height).ok()? - (MINI_MARGIN.1 * scale) as i32;
    Some(PhysicalPosition::new(x.max(left), y.max(top)))
}
