//! Native error message box.
//!
//! On Windows this calls `MessageBoxW` with `MB_OK | MB_ICONERROR`. Other
//! hosts write `title: text` to stderr so the crate still compiles there.

#[cfg(not(windows))]
use std::io::Write as _;
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    IDYES, MB_DEFBUTTON2, MB_ICONERROR, MB_ICONWARNING, MB_OK, MB_SETFOREGROUND, MB_YESNO,
    MessageBoxW,
};
#[cfg(windows)]
use windows::core::HSTRING;

/// Shows a blocking native error message box with the given `title` and `text`.
///
/// On Windows the box has one OK button and the error icon. On other hosts
/// this writes `title: text` to stderr and returns immediately.
#[cfg(windows)]
#[allow(unsafe_code)]
pub fn message_box(title: &str, text: &str) {
    let text = HSTRING::from(text);
    let title = HSTRING::from(title);
    // SAFETY: `text` and `title` are owned, NUL-terminated UTF-16 HSTRINGs that
    // live until after MessageBoxW returns; the call copies what it needs and
    // keeps no pointer, and the null owner handle asks for a top-level box.
    unsafe {
        let _ = MessageBoxW(None, &text, &title, MB_OK | MB_ICONERROR);
    }
}

/// Asks a yes or no question in a native warning box and waits for the answer. No is the default button. Without
/// Win32 the answer is always no.
#[cfg(windows)]
#[allow(unsafe_code)]
pub fn ask_box(title: &str, text: &str) -> bool {
    let text = HSTRING::from(text);
    let title = HSTRING::from(title);
    let style = MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2 | MB_SETFOREGROUND;
    // SAFETY: as in `message_box`: both strings live until the call returns.
    unsafe { MessageBoxW(None, &text, &title, style) == IDYES }
}

#[cfg(not(windows))]
pub fn ask_box(title: &str, text: &str) -> bool {
    message_box(title, text);
    false
}

/// Writes `title: text` to stderr on hosts without Win32.
#[cfg(not(windows))]
pub fn message_box(title: &str, text: &str) {
    let _ = writeln!(std::io::stderr(), "{title}: {text}");
}
