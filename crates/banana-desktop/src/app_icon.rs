//! Banana's icon on its windows, at the size Windows draws it. Asked for its default size instead, Windows hands out a larger
//! picture on a scaled screen and shrinks that one for the taskbar.

use crate::shell::APP_ICON_ORDINAL;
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

/// Gives the window the icons for its screen's scaling. A build without the embedded icon keeps the default.
pub fn apply(window: &Window, scale: f64) {
    let icon = |px| {
        let size = at_scale(px, scale);
        Icon::from_resource(APP_ICON_ORDINAL, Some(PhysicalSize::new(size, size))).ok()
    };
    window.set_window_icon(icon(TITLE_BAR_PX));
    window.set_taskbar_icon(icon(TASKBAR_PX));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icon_file_has_the_exact_size_for_the_usual_scalings() {
        let ico = include_bytes!("../../../assets/brand/app-icons/windows/icon-yellow.ico");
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
