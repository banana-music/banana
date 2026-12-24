//! Banana's icon on its windows, at the size Windows draws it. Asked for its default size instead, Windows hands out a larger
//! picture on a scaled screen and shrinks that one for the taskbar. The Christmas theme brings its own icon.

use crate::shell::{APP_ICON_ORDINAL, CHRISTMAS_ICON_ORDINAL};
use banana_win32::window_chrome::Frame;
use tao::{
    dpi::PhysicalSize,
    platform::windows::{IconExtWindows, WindowExtWindows},
    window::{Icon, Window},
};

/// The sizes at 100% scaling.
const TITLE_BAR_PX: f64 = 16.0;
const TASKBAR_PX: f64 = 24.0;

fn at_scale(px: f64, scale: f64) -> u32 {
    (px * scale).round() as u32
}

/// The icon resource for the window's theme.
pub fn ordinal(frame: Frame) -> u16 {
    if frame == Frame::Christmas {
        CHRISTMAS_ICON_ORDINAL
    } else {
        APP_ICON_ORDINAL
    }
}

/// Gives the window the icons for its screen's scaling and theme. A build without the embedded icon keeps the default.
pub fn apply(window: &Window, scale: f64, frame: Frame) {
    let icon = |px| {
        let size = at_scale(px, scale);
        Icon::from_resource(ordinal(frame), Some(PhysicalSize::new(size, size))).ok()
    };
    window.set_window_icon(icon(TITLE_BAR_PX));
    window.set_taskbar_icon(icon(TASKBAR_PX));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icon_files_have_the_exact_size_for_the_usual_scalings() {
        let yellow: &[u8] =
            include_bytes!("../../../assets/brand/app-icons/windows/icon-yellow.ico");
        let christmas: &[u8] = include_bytes!(
            "../../../assets/brand/seasonal/christmas-ice/app-icons/windows/icon-frozen-app.ico"
        );
        for ico in [yellow, christmas] {
            let count = usize::from(u16::from_le_bytes([ico[4], ico[5]]));
            let sizes: Vec<u32> = (0..count).map(|i| u32::from(ico[6 + i * 16])).collect();
            for scale in [1.0, 1.25, 1.5, 2.0] {
                for px in [TITLE_BAR_PX, TASKBAR_PX] {
                    let size = at_scale(px, scale);
                    assert!(sizes.contains(&size), "no {size} px picture: {sizes:?}");
                }
            }
        }
    }

    #[test]
    fn only_christmas_changes_the_icon() {
        assert_eq!(ordinal(Frame::Christmas), CHRISTMAS_ICON_ORDINAL);
        for frame in [Frame::Dark, Frame::Light, Frame::Black] {
            assert_eq!(ordinal(frame), APP_ICON_ORDINAL);
        }
    }
}
