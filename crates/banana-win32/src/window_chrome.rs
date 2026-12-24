//! Native window frame colours and rounded corners.
//!
//! The page draws its own dark/light surfaces, so the Windows caption, frame and outer border are painted with the
//! same background and text colours instead of the system title bar colour. Windows 11 rounds the outer corners with
//! DWM's window corner preference and disables the system backdrop so no tinted Mica layer shows behind the edges.
//! Attributes the running Windows version does not know (older Windows 10 builds) return an error that is ignored;
//! the window then keeps its ordinary frame, while immersive dark mode still works from Windows 10 1809 on.

use std::ffi::c_void;

use tao::{platform::windows::WindowExtWindows, window::Window};
use windows::{
    Win32::{
        Foundation::HWND,
        Graphics::Dwm::{
            DWMSBT_NONE, DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_SYSTEMBACKDROP_TYPE,
            DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
            DWMWCP_ROUND, DWMWINDOWATTRIBUTE, DwmSetWindowAttribute,
        },
    },
    core::BOOL,
};

/// Window background for the dark theme, matching `--bg` in `ui/styles/tokens.css` (`#0E0D0B`).
pub const DARK_BACKGROUND: (u8, u8, u8, u8) = (14, 13, 11, 255);
/// Window background for the light theme, matching `--bg` in `ui/styles/tokens.css` (`#F7F3EA`).
pub const LIGHT_BACKGROUND: (u8, u8, u8, u8) = (247, 243, 234, 255);
/// Window background for the Blackout theme, matching `--bg` in `ui/js/logic/blackout.js` (`#000000`).
pub const BLACK_BACKGROUND: (u8, u8, u8, u8) = (0, 0, 0, 255);
/// Window background for the Christmas theme, matching `--bg` in `ui/js/logic/christmas.js` (`#0b1524`).
pub const CHRISTMAS_BACKGROUND: (u8, u8, u8, u8) = (11, 21, 36, 255);

/// `COLORREF` is `0x00BBGGRR`.
const fn colorref(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

/// One theme's native window colours: the page's background for caption, border and window brush, and the page's
/// primary text colour for the caption buttons/text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowChrome {
    pub background: (u8, u8, u8, u8),
    pub caption: u32,
    pub border: u32,
    pub text: u32,
    pub dark_mode: bool,
}

/// Dark palette: warm near-black surface and warm off-white text, dark system caption buttons.
pub const DARK: WindowChrome = WindowChrome {
    background: DARK_BACKGROUND,
    caption: colorref(14, 13, 11),
    border: colorref(14, 13, 11),
    text: colorref(245, 241, 230),
    dark_mode: true,
};

/// Light palette: warm cream surface and dark ink text, light system caption buttons.
pub const LIGHT: WindowChrome = WindowChrome {
    background: LIGHT_BACKGROUND,
    caption: colorref(247, 243, 234),
    border: colorref(247, 243, 234),
    text: colorref(26, 24, 19),
    dark_mode: false,
};

/// Blackout palette: true black surface and white text, dark system caption buttons.
pub const BLACK: WindowChrome = WindowChrome {
    background: BLACK_BACKGROUND,
    caption: colorref(0, 0, 0),
    border: colorref(0, 0, 0),
    text: colorref(255, 255, 255),
    dark_mode: true,
};

/// Christmas palette: night blue surface and snow white text, dark system caption buttons.
pub const CHRISTMAS: WindowChrome = WindowChrome {
    background: CHRISTMAS_BACKGROUND,
    caption: colorref(11, 21, 36),
    border: colorref(11, 21, 36),
    text: colorref(244, 248, 252),
    dark_mode: true,
};

/// Which palette the page asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Frame {
    #[default]
    Dark,
    Light,
    Black,
    Christmas,
}

/// The native chrome that matches the app's theme.
pub const fn for_theme(frame: Frame) -> WindowChrome {
    match frame {
        Frame::Dark => DARK,
        Frame::Light => LIGHT,
        Frame::Black => BLACK,
        Frame::Christmas => CHRISTMAS,
    }
}

/// The corner preference value for `DWMWA_WINDOW_CORNER_PREFERENCE` (Windows 11 `DWMWCP_ROUND`).
pub const CORNER_PREFERENCE: i32 = DWMWCP_ROUND.0;
/// The backdrop value for `DWMWA_SYSTEMBACKDROP_TYPE` (`DWMSBT_NONE`: solid, no Mica/acrylic tint).
pub const BACKDROP: i32 = DWMSBT_NONE.0;

/// Applies the palette for the chosen theme to the live window: caption, border, text, dark/light mode, rounded outer
/// corners and a solid (non-backdrop) frame. Unsupported attributes are ignored, so older Windows keeps its standard
/// square window with the requested dark/light mode where available.
pub fn apply(window: &Window, frame: Frame) {
    let chrome = for_theme(frame);
    let hwnd = HWND(window.hwnd() as *mut c_void);
    let dark = BOOL::from(chrome.dark_mode);
    let corner = DWMWCP_ROUND;
    let backdrop = DWMSBT_NONE;
    set(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark);
    set(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &corner);
    set(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &backdrop);
    set(hwnd, DWMWA_CAPTION_COLOR, &chrome.caption);
    set(hwnd, DWMWA_BORDER_COLOR, &chrome.border);
    set(hwnd, DWMWA_TEXT_COLOR, &chrome.text);
}

#[allow(unsafe_code)]
fn set<T>(hwnd: HWND, attribute: DWMWINDOWATTRIBUTE, value: &T) {
    // SAFETY: the HWND is the live Tao window on this UI thread, `value` points to an aligned T that outlives the
    // call, and its byte size is exactly what the DWM attribute expects for the fixed-size scalar attributes here.
    let _ = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            attribute,
            std::ptr::from_ref(value).cast::<c_void>(),
            std::mem::size_of::<T>() as u32,
        )
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palettes_match_the_app_surface_and_text_colours() {
        // The first value is the page's --bg and --text colour; COLORREF stores red in the low byte.
        assert_eq!(DARK.background, (14, 13, 11, 255));
        assert_eq!(DARK.caption, colorref(14, 13, 11));
        assert_eq!(
            DARK.border, DARK.caption,
            "no contrasting strip around the frame"
        );
        assert_eq!(DARK.text, colorref(245, 241, 230));
        assert!(std::hint::black_box(DARK).dark_mode);

        assert_eq!(LIGHT.background, (247, 243, 234, 255));
        assert_eq!(LIGHT.caption, colorref(247, 243, 234));
        assert_eq!(LIGHT.border, LIGHT.caption);
        assert_eq!(LIGHT.text, colorref(26, 24, 19));
        assert!(!std::hint::black_box(LIGHT).dark_mode);

        assert_eq!(BLACK.background, (0, 0, 0, 255));
        assert_eq!((BLACK.caption, BLACK.border), (0, 0));
        assert_eq!(BLACK.text, colorref(255, 255, 255));
        assert!(std::hint::black_box(BLACK).dark_mode);

        assert_eq!(for_theme(Frame::default()), DARK);
        assert_eq!(for_theme(Frame::Light), LIGHT);
        assert_eq!(for_theme(Frame::Black), BLACK);
        assert_eq!(for_theme(Frame::Christmas), CHRISTMAS);
        assert_ne!(
            std::hint::black_box(DARK).background,
            std::hint::black_box(LIGHT).background
        );
    }

    #[test]
    fn frame_uses_rounded_corners_solid_backdrop_and_distinct_text_per_theme() {
        assert_eq!(std::hint::black_box(CORNER_PREFERENCE), 2, "DWMWCP_ROUND");
        assert_eq!(std::hint::black_box(BACKDROP), 1, "DWMSBT_NONE");
        assert_ne!(
            std::hint::black_box(DARK).text,
            std::hint::black_box(LIGHT).text
        );
        assert_ne!(
            std::hint::black_box(DARK).dark_mode,
            std::hint::black_box(LIGHT).dark_mode
        );
    }
}
