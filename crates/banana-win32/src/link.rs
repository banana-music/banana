//! Links that Windows hands to Banana (`banana-music://…`), from a browser or another program.
//!
//! - A Banana that is already running gets the link from the second start as `WM_COPYDATA`: at most [`MAX_LINK`] bytes
//!   under Banana's own tag, copied out at once. No message filter is changed, so only programs at Banana's own level
//!   or higher can send it, as for any window; lower ones can't. The receiver hands the bytes to a parser and nothing
//!   else.
//! - [`register_link_scheme`] tells Windows, for this user only, that Banana opens these links.

use std::cell::Cell;
use std::io;
use std::rc::Rc;

use tao::platform::windows::WindowExtWindows as _;
use tao::window::Window;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
    RegCreateKeyExW, RegSetValueExW,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, SMTO_ABORTIFHUNG, SMTO_BLOCK, SendMessageTimeoutW, WM_COPYDATA, WM_NCDESTROY,
};
use windows::core::{HSTRING, PCWSTR};

/// The most a link may carry between two Banana starts.
pub const MAX_LINK: usize = 64;
/// Banana's tag on the message, so a `WM_COPYDATA` of anything else is passed on untouched.
const LINK_TAG: usize = 0x424C_4E4B;
/// A running Banana that doesn't answer in this time is left alone.
const SEND_WAIT_MS: u32 = 2_000;

/// Sends `link` to the running Banana's main window. False when there is none, it didn't take it, or the link is too
/// long.
#[allow(unsafe_code)]
pub fn send_link(link: &str) -> bool {
    if link.is_empty() || link.len() > MAX_LINK {
        return false;
    }
    let class = HSTRING::from(crate::instance::MAIN_WINDOW_CLASS);
    // SAFETY: `class` is an owned, NUL-terminated UTF-16 string that outlives the call; FindWindowW only reads it.
    let Ok(window) = (unsafe { FindWindowW(&class, None) }) else {
        return false;
    };
    let data = COPYDATASTRUCT {
        dwData: LINK_TAG,
        cbData: u32::try_from(link.len()).unwrap_or(0),
        lpData: link.as_ptr().cast_mut().cast(),
    };
    let mut answer = 0usize;
    // SAFETY: `data` and the bytes it points at live until the call returns; Windows copies them into the receiver's
    // process before the receiver runs, and the receiver only reads them during the call.
    let sent = unsafe {
        SendMessageTimeoutW(
            window,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(std::ptr::from_ref(&data) as isize),
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            SEND_WAIT_MS,
            Some(&raw mut answer),
        )
    };
    sent.0 != 0 && answer == 1
}

/// Takes links that a later Banana start sends to `window` and hands each one, as text, to `on_link`.
pub struct LinkReceiver {
    window: Cell<HWND>,
    on_link: Box<dyn Fn(&str)>,
}

impl std::fmt::Debug for LinkReceiver {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LinkReceiver")
            .finish_non_exhaustive()
    }
}

impl LinkReceiver {
    /// Installs the receiver on `window`, which must belong to this thread. It removes itself when the window goes.
    #[allow(unsafe_code)]
    pub fn install(window: &Window, on_link: impl Fn(&str) + 'static) -> Result<(), &'static str> {
        let window = HWND(window.hwnd() as *mut std::ffi::c_void);
        let receiver = Rc::new(Self {
            window: Cell::new(window),
            on_link: Box::new(on_link),
        });
        let id = Rc::into_raw(receiver) as usize;
        // SAFETY: the HWND belongs to this thread. The reference given away lives until the subclass is removed.
        if !unsafe { SetWindowSubclass(window, Some(window_proc), id, id) }.as_bool() {
            // SAFETY: installation failed, so Windows does not own this reference.
            unsafe { drop(Rc::from_raw(id as *const Self)) };
            return Err("SetWindowSubclass");
        }
        Ok(())
    }

    #[allow(unsafe_code)]
    fn remove(&self) {
        let window = self.window.get();
        if window.0.is_null() {
            return;
        }
        let id = std::ptr::from_ref(self) as usize;
        // SAFETY: same thread and identity as installation.
        if unsafe { RemoveWindowSubclass(window, Some(window_proc), id) }.as_bool() {
            self.window.set(HWND::default());
            // SAFETY: removal succeeded, so Windows can no longer call with this reference.
            unsafe { drop(Rc::from_raw(id as *const Self)) };
        }
    }
}

/// The link in a `WM_COPYDATA`: only Banana's tag, at most [`MAX_LINK`] bytes, and ASCII text.
fn link_of(data: &COPYDATASTRUCT, bytes: &[u8]) -> Option<String> {
    (data.dwData == LINK_TAG && !bytes.is_empty() && bytes.len() <= MAX_LINK && bytes.is_ascii())
        .then(|| String::from_utf8(bytes.to_vec()).ok())
        .flatten()
}

#[allow(unsafe_code)]
unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    // SAFETY: the installed subclass owns one reference. Hold another for this call, since the handler or the window
    // procedure may destroy the window.
    let receiver = unsafe {
        Rc::increment_strong_count(data as *const LinkReceiver);
        Rc::from_raw(data as *const LinkReceiver)
    };
    if message == WM_NCDESTROY {
        receiver.remove();
    } else if message == WM_COPYDATA && lparam.0 != 0 {
        // SAFETY: for WM_COPYDATA Windows passes a COPYDATASTRUCT that stays valid during this call.
        let copied = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
        if copied.dwData == LINK_TAG {
            let len = usize::try_from(copied.cbData).unwrap_or(usize::MAX);
            let link = (!copied.lpData.is_null() && len <= MAX_LINK)
                .then(|| {
                    // SAFETY: Windows copied `cbData` bytes at `lpData` into this process for this call; at most
                    // MAX_LINK of them are read.
                    unsafe { std::slice::from_raw_parts(copied.lpData.cast::<u8>(), len) }
                })
                .and_then(|bytes| link_of(copied, bytes));
            let taken = link.is_some_and(|link| {
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (receiver.on_link)(&link)))
                    .is_ok()
            });
            return LRESULT(isize::from(taken));
        }
    }
    // SAFETY: forward the original message in the active subclass chain.
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}

struct Key(HKEY);

impl Drop for Key {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // SAFETY: the handle came from a successful RegCreateKeyExW and is closed once, here.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[allow(unsafe_code)]
fn set(subkey: &str, name: Option<&str>, value: &str) -> io::Result<()> {
    let subkey = wide(subkey);
    let name = name.map(wide);
    let value = wide(value);
    let mut key = HKEY::default();
    // SAFETY: `subkey` is NUL-terminated UTF-16 that outlives the call and `key` is a valid out pointer.
    let created = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &raw mut key,
            None,
        )
    };
    if created.0 != 0 {
        return Err(io::Error::from_raw_os_error(
            i32::try_from(created.0).unwrap_or(i32::MAX),
        ));
    }
    let key = Key(key);
    // SAFETY: `value` is a UTF-16 buffer passed with its exact byte length (closing NUL included).
    let bytes = unsafe { std::slice::from_raw_parts(value.as_ptr().cast::<u8>(), value.len() * 2) };
    let name = name
        .as_ref()
        .map_or(PCWSTR::null(), |name| PCWSTR(name.as_ptr()));
    // SAFETY: `key` is open for writing and `name` is NULL (the default value) or NUL-terminated UTF-16.
    let written = unsafe { RegSetValueExW(key.0, name, None, REG_SZ, Some(bytes)) };
    if written.0 == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(
            i32::try_from(written.0).unwrap_or(i32::MAX),
        ))
    }
}

/// Tells Windows, for this user, that `exe` opens `scheme://` links: `"exe" "%1"`. No administrator rights; nothing
/// outside `HKEY_CURRENT_USER\Software\Classes\<scheme>`.
pub fn register_link_scheme(scheme: &str, label: &str, exe: &str) -> io::Result<()> {
    let plain = !scheme.is_empty()
        && scheme.len() <= 32
        && scheme.bytes().all(|b| b.is_ascii_lowercase() || b == b'-');
    if !plain || exe.contains('"') || exe.is_empty() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let key = format!(r"Software\Classes\{scheme}");
    set(&key, None, label)?;
    set(&key, Some("URL Protocol"), "")?;
    set(
        &format!(r"{key}\shell\open\command"),
        None,
        &format!("\"{exe}\" \"%1\""),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_banana_s_tag_and_short_ascii_text_is_a_link() {
        let tagged = COPYDATASTRUCT {
            dwData: LINK_TAG,
            ..COPYDATASTRUCT::default()
        };
        assert_eq!(
            link_of(&tagged, b"banana-music://listen/K7MQ4-XP2RT9").as_deref(),
            Some("banana-music://listen/K7MQ4-XP2RT9")
        );
        assert_eq!(link_of(&tagged, &[b'a'; MAX_LINK + 1]), None);
        assert_eq!(link_of(&tagged, b""), None);
        assert_eq!(link_of(&tagged, "banana-music://ä".as_bytes()), None);
        let other = COPYDATASTRUCT {
            dwData: 1,
            ..COPYDATASTRUCT::default()
        };
        assert_eq!(link_of(&other, b"banana-music://listen/K7MQ4-XP2RT9"), None);
    }

    #[test]
    fn a_link_too_long_is_never_sent() {
        assert!(!send_link(&"a".repeat(MAX_LINK + 1)));
        assert!(!send_link(""));
    }

    #[test]
    fn the_scheme_and_program_must_be_plain() {
        for (scheme, exe) in [
            ("", "C:\\b.exe"),
            ("Banana", "C:\\b.exe"),
            ("a b", "C:\\b.exe"),
            ("banana-music", "C:\\\"x"),
            ("banana-music", ""),
        ] {
            assert!(
                register_link_scheme(scheme, "URL:Banana", exe).is_err(),
                "{scheme} {exe}"
            );
        }
    }
}
