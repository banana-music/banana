//! The mini player has a separate window that hosts the existing page while it is open.
use std::path::Path;

use banana_store::{FileBackend, PrefsBackend};
use banana_win32::window_chrome;
use serde::{Deserialize, Serialize};
use tao::{
    dpi::{LogicalSize, PhysicalPosition},
    event_loop::EventLoopWindowTarget,
    platform::windows::{IconExtWindows, WindowBuilderExtWindows, WindowExtWindows},
    window::{Icon, Window, WindowBuilder},
};
use wry::{WebView, WebViewExtWindows};

use crate::shell::APP_ICON_ORDINAL;

const MINI_SIZE: (f64, f64) = (380.0, 176.0);
const MINI_MIN: (f64, f64) = (300.0, 140.0);
const MINI_MARGIN: f64 = 24.0;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
struct Geometry {
    x: i32,
    y: i32,
    width: f64,
    height: f64,
}

impl Geometry {
    fn read(window: &Window) -> Option<Self> {
        if window.is_minimized() {
            return None;
        }
        let position = window.outer_position().ok()?;
        let size = window.inner_size().to_logical::<f64>(window.scale_factor());
        let value = Self {
            x: position.x,
            y: position.y,
            width: size.width,
            height: size.height,
        };
        value.valid().then_some(value)
    }

    fn valid(&self) -> bool {
        (MINI_MIN.0..=8192.0).contains(&self.width) && (MINI_MIN.1..=8192.0).contains(&self.height)
    }
}

#[derive(Debug)]
pub struct WindowModes {
    mini: Option<Window>,
    active: bool,
    file: FileBackend,
    saved: Option<Geometry>,
}

impl WindowModes {
    pub fn new(app_dir: &Path) -> Self {
        let file = FileBackend::with_max_bytes(app_dir.join("mini-window.json"), 512);
        let saved = file
            .read()
            .ok()
            .flatten()
            .and_then(|bytes| serde_json::from_slice::<Geometry>(&bytes).ok())
            .filter(Geometry::valid);
        Self {
            mini: None,
            active: false,
            file,
            saved,
        }
    }

    pub fn active_window<'a>(&'a self, main: &'a Window) -> &'a Window {
        if self.active
            && let Some(window) = &self.mini
        {
            return window;
        }
        main
    }

    pub fn mini(&self) -> Option<&Window> {
        self.mini.as_ref()
    }

    pub fn is_mini(&self) -> bool {
        self.active
    }

    pub fn ensure_mini<T: 'static>(
        &mut self,
        target: &EventLoopWindowTarget<T>,
        main: &Window,
        light: bool,
    ) -> Result<(), &'static str> {
        if self.mini.is_some() {
            return Ok(());
        }
        let theme = window_chrome::for_theme(light);
        let icon = Icon::from_resource(APP_ICON_ORDINAL, None).ok();
        let mut builder = WindowBuilder::new()
            .with_title("Banana Mini Player")
            .with_window_icon(icon.clone())
            .with_taskbar_icon(icon)
            .with_min_inner_size(LogicalSize::new(MINI_MIN.0, MINI_MIN.1))
            .with_inner_size(LogicalSize::new(MINI_SIZE.0, MINI_SIZE.1))
            .with_maximizable(false)
            .with_visible(false)
            .with_background_color(theme.background);
        let work_area = banana_win32::work_area::of_window(main);
        if let Some(saved) = self.saved {
            builder = builder
                .with_position(PhysicalPosition::new(saved.x, saved.y))
                .with_inner_size(LogicalSize::new(saved.width, saved.height));
        } else if let Some((left, top, _, _)) = work_area {
            builder = builder.with_position(PhysicalPosition::new(left, top));
        }
        let window = builder.build(target).map_err(|_| "create mini window")?;
        window_chrome::apply(&window, light);
        if let Some((left, top, right, bottom)) = banana_win32::work_area::of_window(&window) {
            let size = window.outer_size();
            let right_edge = right.saturating_sub(size.width as i32).max(left);
            let bottom_edge = bottom.saturating_sub(size.height as i32).max(top);
            let margin = (MINI_MARGIN * window.scale_factor()) as i32;
            let at = self.saved.map_or_else(
                || {
                    PhysicalPosition::new(
                        (right_edge - margin).max(left),
                        (bottom_edge - margin).max(top),
                    )
                },
                |saved| {
                    PhysicalPosition::new(
                        saved.x.clamp(left, right_edge),
                        saved.y.clamp(top, bottom_edge),
                    )
                },
            );
            window.set_outer_position(at);
        }
        self.mini = Some(window);
        Ok(())
    }

    /// Move the existing WebView between windows. A failed move leaves its former parent visible.
    pub fn apply(
        &mut self,
        main: &Window,
        webview: &WebView,
        mini: bool,
        on_top: bool,
        show: bool,
    ) -> Result<(), &'static str> {
        if self.active != mini {
            let compact = self.mini.as_ref().ok_or("missing mini window")?;
            let (old, new) = if mini {
                (main, compact)
            } else {
                (compact, main)
            };
            webview
                .reparent(new.hwnd())
                .map_err(|_| "move mini web view")?;
            self.active = mini;
            if mini {
                new.set_always_on_top(on_top);
            }
            if show {
                new.set_visible(true);
                new.set_minimized(false);
                new.set_focus();
            }
            old.set_visible(false);
            if !mini {
                old.set_always_on_top(false);
                self.remember();
            }
        } else if mini && let Some(window) = &self.mini {
            window.set_always_on_top(on_top);
        }
        Ok(())
    }

    pub fn remember(&mut self) {
        let Some(geometry) = self.mini.as_ref().and_then(Geometry::read) else {
            return;
        };
        if self.saved != Some(geometry)
            && let Ok(bytes) = serde_json::to_vec(&geometry)
            && self.file.write_atomic(&bytes).is_ok()
        {
            self.saved = Some(geometry);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Geometry;

    #[test]
    fn remembers_geometry_on_monitors_left_of_the_primary_display() {
        let geometry: Geometry =
            serde_json::from_str(r#"{"x":-1800,"y":100,"width":410.0,"height":186.0}"#).unwrap();
        assert!(geometry.valid());
        let saved = serde_json::to_vec(&geometry).unwrap();
        let restored: Geometry = serde_json::from_slice(&saved).unwrap();
        assert_eq!(geometry, restored);
    }

    #[test]
    fn rejects_geometries_outside_the_supported_size_range() {
        let mut geometry = Geometry {
            x: 0,
            y: 0,
            width: 290.0,
            height: 140.0,
        };
        assert!(!geometry.valid());
        geometry.width = 380.0;
        geometry.height = 9000.0;
        assert!(!geometry.valid());
    }
}
