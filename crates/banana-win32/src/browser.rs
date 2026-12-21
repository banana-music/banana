//! Opens a web address in the user's default browser.

use std::io;

/// Opens `url` with the program registered for `https`. Anything that does not start with `https://` is refused, so a
/// string can never be taken as a file or program to run. Callers check the rest of the address.
#[cfg(windows)]
#[allow(unsafe_code)]
pub fn open_https_url(url: &str) -> io::Result<()> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, PCWSTR, w};

    if !url.starts_with("https://") || url.contains('\0') {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let url = HSTRING::from(url);
    // SAFETY: the verb is a static string and `url` is an owned, NUL-terminated UTF-16 HSTRING without inner NULs that
    // lives until after the call returns. No window, parameters or directory are passed, and no pointer is kept.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &url,
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    // ShellExecuteW reports success as a value above 32.
    if result.0 as usize > 32 {
        Ok(())
    } else {
        Err(io::Error::other("the link could not be opened"))
    }
}

/// Hosts without Win32 have no shell to ask.
#[cfg(not(windows))]
pub fn open_https_url(_url: &str) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_addresses_are_handed_to_the_shell() {
        for url in [
            "",
            "http://example.com",
            "file:///C:/Windows/System32/calc.exe",
            "C:\\Windows\\System32\\calc.exe",
            "HTTPS://example.com",
            "https://example.com/\0",
        ] {
            assert!(open_https_url(url).is_err(), "{url:?}");
        }
    }
}
