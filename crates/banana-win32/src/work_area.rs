//! The usable area of the screen a window is on: the monitor minus the taskbar and any docked bars.

use std::ffi::c_void;

use tao::{platform::windows::WindowExtWindows, window::Window};
use windows::Win32::{
    Foundation::HWND,
    Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
};

/// The work area of the monitor nearest to the window as `(left, top, right, bottom)` in physical pixels of the virtual
/// screen, or `None` when Windows does not answer. The mini player uses it to sit clear of a taskbar on any side.
#[allow(unsafe_code)]
pub fn of_window(window: &Window) -> Option<(i32, i32, i32, i32)> {
    let hwnd = HWND(window.hwnd() as *mut c_void);
    // SAFETY: `hwnd` is the live window handle tao just returned and the call only reads it; with
    // MONITOR_DEFAULTTONEAREST it always answers with some monitor.
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    if monitor.is_invalid() {
        return None;
    }
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` is a valid, writable MONITORINFO whose `cbSize` is set, which is all the call requires of it.
    if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        return None;
    }
    let r = info.rcWork;
    Some((r.left, r.top, r.right, r.bottom))
}
