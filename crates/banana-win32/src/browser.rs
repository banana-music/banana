//! Opens a web address in the user's default browser, or a folder in Explorer.

use std::{io, path::Path};

/// Opens `url` with the program registered for `https`. Anything that does not start with `https://` is refused, so a
/// string can never be taken as a file or program to run. Callers check the rest of the address.
#[cfg(windows)]
pub fn open_https_url(url: &str) -> io::Result<()> {
    if !url.starts_with("https://") || url.contains('\0') {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    shell_open(std::ffi::OsStr::new(url))
}

/// Opens `folder` in Explorer. Anything that is not a full path to a folder is refused. The path goes to the shell with a
/// closing backslash, so it can only mean the folder, never a program beside it such as `themes.exe`.
#[cfg(windows)]
pub fn open_folder(folder: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;

    if !folder.is_absolute() || !folder.is_dir() || folder.as_os_str().encode_wide().any(|c| c == 0)
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    // Joining nothing adds the closing backslash.
    shell_open(folder.join("").as_os_str())
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn shell_open(target: &std::ffi::OsStr) -> io::Result<()> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, PCWSTR, w};

    let target = HSTRING::from(target);
    // SAFETY: the verb is a static string and `target` is an owned, NUL-terminated UTF-16 HSTRING that lives until after the
    // call returns; both callers refuse inner NULs. No window, parameters or directory are passed, and no pointer is kept.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &target,
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    // ShellExecuteW reports success as a value above 32.
    if result.0 as usize > 32 {
        Ok(())
    } else {
        Err(io::Error::other("the shell could not open it"))
    }
}

/// Hosts without Win32 have no shell to ask.
#[cfg(not(windows))]
pub fn open_https_url(_url: &str) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Hosts without Win32 have no Explorer.
#[cfg(not(windows))]
pub fn open_folder(_folder: &Path) -> io::Result<()> {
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

    #[test]
    fn only_a_full_path_to_a_folder_is_handed_to_the_shell() {
        let file = std::env::current_exe().expect("this test's own program");
        let missing = file.with_file_name("no such folder");
        for path in [Path::new(""), Path::new("."), &file, &missing] {
            assert!(open_folder(path).is_err(), "{path:?}");
        }
    }
}
