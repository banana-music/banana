//! Per-user `banana://` URL protocol registration under `HKEY_CURRENT_USER\Software\Classes`.
//!
//! Registering under `HKCU\Software\Classes\banana` needs no administrator rights and lets Windows
//! launch Banana with a `banana://soundcloud/callback?...` argument when the browser finishes
//! SoundCloud sign-in. The base subkey is parameterized so tests use a throwaway key and never
//! touch the user's real registration.

use std::io;
use std::path::Path;

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
    REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::core::PCWSTR;

/// The per-user registry key that registers the `banana://` URL protocol.
pub const BANANA_PROTOCOL_KEY: &str = r"Software\Classes\banana";
const MAX_KEY_CHARS: usize = 512;
const MAX_DATA_CHARS: usize = 4096;

fn wide_non_empty(text: &str, what: &str, max: usize) -> io::Result<Vec<u16>> {
    if text.is_empty() || text.chars().count() > max || text.chars().any(|c| c == '\0') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{what} is empty, too long or holds a NUL"),
        ));
    }
    Ok(text.encode_utf16().chain(std::iter::once(0)).collect())
}

fn wide_allow_empty(text: &str, what: &str, max: usize) -> io::Result<Vec<u16>> {
    if text.chars().count() > max || text.chars().any(|c| c == '\0') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{what} is too long or holds a NUL"),
        ));
    }
    Ok(text.encode_utf16().chain(std::iter::once(0)).collect())
}

fn win32_err(error: WIN32_ERROR) -> io::Error {
    io::Error::from_raw_os_error(i32::try_from(error.0).unwrap_or(i32::MAX))
}

fn is_missing(error: WIN32_ERROR) -> bool {
    error == ERROR_FILE_NOT_FOUND || error == ERROR_PATH_NOT_FOUND
}

struct Key(HKEY);

impl Drop for Key {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // SAFETY: `self.0` came from a successful RegOpenKeyExW or RegCreateKeyExW and is closed once here.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

#[allow(unsafe_code)]
fn set_sz(subkey: &str, name: Option<&str>, data: &str) -> io::Result<()> {
    let subkey = wide_non_empty(subkey, "key", MAX_KEY_CHARS)?;
    let name_wide = match name {
        Some(n) => Some(wide_non_empty(n, "value name", MAX_KEY_CHARS)?),
        None => None,
    };
    let data = wide_allow_empty(data, "value", MAX_DATA_CHARS)?;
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
        return Err(win32_err(created));
    }
    let key = Key(key);
    let value_name = name_wide
        .as_ref()
        .map_or(PCWSTR::null(), |buf| PCWSTR(buf.as_ptr()));
    // SAFETY: `data` is a NUL-terminated UTF-16 buffer; we pass its exact byte length and Windows copies it.
    let bytes = unsafe { std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), data.len() * 2) };
    // SAFETY: `key.0` is open for writing and `value_name` is either null (default value) or a live UTF-16 string.
    let status = unsafe { RegSetValueExW(key.0, value_name, None, REG_SZ, Some(bytes)) };
    if status.0 == 0 {
        Ok(())
    } else {
        Err(win32_err(status))
    }
}

#[allow(unsafe_code)]
fn read_default_sz(subkey: &str) -> io::Result<Option<String>> {
    let subkey = wide_non_empty(subkey, "key", MAX_KEY_CHARS)?;
    let mut handle = HKEY::default();
    // SAFETY: `subkey` is NUL-terminated UTF-16 that outlives the call and `handle` is a valid out pointer.
    let opened = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            None,
            KEY_QUERY_VALUE,
            &raw mut handle,
        )
    };
    if is_missing(opened) {
        return Ok(None);
    }
    if opened.0 != 0 {
        return Err(win32_err(opened));
    }
    let key = Key(handle);
    let mut kind = REG_VALUE_TYPE(0);
    let mut bytes = 0u32;
    // SAFETY: `key.0` is open and null value name queries the default value's size and type.
    let probe = unsafe {
        RegQueryValueExW(
            key.0,
            PCWSTR::null(),
            None,
            Some(&raw mut kind),
            None,
            Some(&raw mut bytes),
        )
    };
    if is_missing(probe) {
        return Ok(None);
    }
    if probe.0 != 0 {
        return Err(win32_err(probe));
    }
    if kind != REG_SZ
        || bytes == 0
        || usize::try_from(bytes).unwrap_or(usize::MAX) > MAX_DATA_CHARS * 2
    {
        return Ok(None);
    }
    let mut buffer = vec![0u16; (bytes as usize).div_ceil(2)];
    let mut capacity = bytes;
    // SAFETY: `buffer` holds at least `capacity` bytes and stays alive for the call.
    let read = unsafe {
        RegQueryValueExW(
            key.0,
            PCWSTR::null(),
            None,
            None,
            Some(buffer.as_mut_ptr().cast::<u8>()),
            Some(&raw mut capacity),
        )
    };
    if is_missing(read) {
        return Ok(None);
    }
    if read.0 != 0 {
        return Err(win32_err(read));
    }
    let units = (capacity as usize / 2).min(buffer.len());
    let text = &buffer[..units];
    let end = text.iter().position(|&u| u == 0).unwrap_or(text.len());
    Ok(Some(String::from_utf16_lossy(&text[..end])))
}

/// Registers `HKEY_CURRENT_USER\<base_subkey>` as a URL protocol handler that launches `exe` with `"%1"`.
pub fn register_url_protocol(base_subkey: &str, exe: &Path) -> io::Result<()> {
    let exe_str = exe.to_str().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "executable path is not valid UTF-8",
        )
    })?;
    if !exe.is_absolute() || exe_str.contains('"') || exe_str.chars().any(char::is_control) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "executable path must be absolute without quotes or control characters",
        ));
    }
    let command = format!("\"{exe_str}\" \"%1\"");
    let command_key = format!(r"{base_subkey}\shell\open\command");
    set_sz(base_subkey, None, "URL:Banana Protocol")?;
    set_sz(base_subkey, Some("URL Protocol"), "")?;
    set_sz(&command_key, None, &command)?;
    Ok(())
}

/// Reads the registered `shell\open\command` default value under `HKEY_CURRENT_USER\<base_subkey>`.
pub fn read_url_protocol_command(base_subkey: &str) -> io::Result<Option<String>> {
    let command_key = format!(r"{base_subkey}\shell\open\command");
    read_default_sz(&command_key)
}
