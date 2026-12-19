//! Values under a key of the current user's registry hive. Banana uses one of them, `Run`, to ask Windows to open it when
//! the user signs in. The key path is a parameter so tests can use a throwaway key and never touch the real `Run` key.

use std::io;

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
    REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW,
};
use windows::core::PCWSTR;

/// The per-user key whose values Windows runs at sign in. It needs no administrator rights.
pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Longest value or key name accepted here; Banana's are short and fixed.
const MAX_NAME_CHARS: usize = 256;
/// Longest string stored: a command line, far below the registry's own limit.
const MAX_DATA_CHARS: usize = 4096;

fn wide(text: &str, what: &str, max: usize) -> io::Result<Vec<u16>> {
    if text.is_empty() || text.chars().count() > max || text.chars().any(|c| c == '\0') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{what} is empty, too long or holds a NUL"),
        ));
    }
    Ok(text.encode_utf16().chain(std::iter::once(0)).collect())
}

fn code(error: WIN32_ERROR) -> io::Error {
    io::Error::from_raw_os_error(i32::try_from(error.0).unwrap_or(i32::MAX))
}

fn missing(error: WIN32_ERROR) -> bool {
    error == ERROR_FILE_NOT_FOUND || error == ERROR_PATH_NOT_FOUND
}

/// An open key that closes itself.
struct Key(HKEY);

impl Drop for Key {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // SAFETY: `self.0` came from a successful RegOpenKeyExW or RegCreateKeyExW and is closed exactly once, here.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

#[allow(unsafe_code)]
fn open(
    subkey: &[u16],
    access: windows::Win32::System::Registry::REG_SAM_FLAGS,
) -> Result<Key, WIN32_ERROR> {
    let mut key = HKEY::default();
    // SAFETY: `subkey` is NUL-terminated UTF-16 that outlives the call and `key` is a valid out pointer. Success hands
    // the handle to `Key`, which closes it.
    let result = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            None,
            access,
            &raw mut key,
        )
    };
    if result.0 == 0 {
        Ok(Key(key))
    } else {
        Err(result)
    }
}

/// Reads the string value `name` under `HKEY_CURRENT_USER\subkey`. `Ok(None)` when the key or the value is not there, or
/// holds something other than a string.
#[allow(unsafe_code)]
pub fn read_run_value(subkey: &str, name: &str) -> io::Result<Option<String>> {
    let subkey = wide(subkey, "key", MAX_NAME_CHARS * 4)?;
    let name = wide(name, "value name", MAX_NAME_CHARS)?;
    let key = match open(&subkey, KEY_QUERY_VALUE) {
        Ok(key) => key,
        Err(error) if missing(error) => return Ok(None),
        Err(error) => return Err(code(error)),
    };
    let mut kind = REG_VALUE_TYPE(0);
    let mut bytes = 0u32;
    // SAFETY: `key` is open, `name` is NUL-terminated UTF-16 that outlives the call, and the out pointers are valid. A null
    // data pointer asks only for the size.
    let size = unsafe {
        RegQueryValueExW(
            key.0,
            PCWSTR(name.as_ptr()),
            None,
            Some(&raw mut kind),
            None,
            Some(&raw mut bytes),
        )
    };
    if missing(size) {
        return Ok(None);
    }
    if size.0 != 0 {
        return Err(code(size));
    }
    if kind != REG_SZ
        || bytes == 0
        || usize::try_from(bytes).unwrap_or(usize::MAX) > MAX_DATA_CHARS * 2
    {
        return Ok(None);
    }
    let mut buffer = vec![0u16; (bytes as usize).div_ceil(2)];
    let mut capacity = bytes;
    // SAFETY: `buffer` holds at least `capacity` bytes and stays alive and unmoved for the call; `capacity` tells Windows
    // its size and receives the bytes written.
    let read = unsafe {
        RegQueryValueExW(
            key.0,
            PCWSTR(name.as_ptr()),
            None,
            None,
            Some(buffer.as_mut_ptr().cast::<u8>()),
            Some(&raw mut capacity),
        )
    };
    if missing(read) {
        return Ok(None);
    }
    if read.0 != 0 {
        return Err(code(read));
    }
    let units = (capacity as usize / 2).min(buffer.len());
    let text = &buffer[..units];
    let end = text.iter().position(|&u| u == 0).unwrap_or(text.len());
    Ok(Some(String::from_utf16_lossy(&text[..end])))
}

/// Creates the key if needed and sets the string value `name` to `data`.
#[allow(unsafe_code)]
pub fn write_run_value(subkey: &str, name: &str, data: &str) -> io::Result<()> {
    let subkey = wide(subkey, "key", MAX_NAME_CHARS * 4)?;
    let name = wide(name, "value name", MAX_NAME_CHARS)?;
    let data = wide(data, "value", MAX_DATA_CHARS)?;
    let mut key = HKEY::default();
    // SAFETY: `subkey` is NUL-terminated UTF-16 that outlives the call and `key` is a valid out pointer. No class, security
    // attributes or disposition are passed. Success hands the handle to `Key`, which closes it.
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
        return Err(code(created));
    }
    let key = Key(key);
    // SAFETY: `data` is a UTF-16 buffer; its bytes (including the closing NUL) are passed with their exact length and
    // are copied by Windows before the call returns.
    let bytes = unsafe { std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), data.len() * 2) };
    // SAFETY: `key` is open for writing and `name` is NUL-terminated UTF-16 that outlives the call.
    let set = unsafe { RegSetValueExW(key.0, PCWSTR(name.as_ptr()), None, REG_SZ, Some(bytes)) };
    if set.0 == 0 { Ok(()) } else { Err(code(set)) }
}

/// Deletes the value `name`. `false` when there was none (or no such key).
#[allow(unsafe_code)]
pub fn delete_run_value(subkey: &str, name: &str) -> io::Result<bool> {
    let subkey = wide(subkey, "key", MAX_NAME_CHARS * 4)?;
    let name = wide(name, "value name", MAX_NAME_CHARS)?;
    let key = match open(&subkey, KEY_SET_VALUE) {
        Ok(key) => key,
        Err(error) if missing(error) => return Ok(false),
        Err(error) => return Err(code(error)),
    };
    // SAFETY: `key` is open for writing and `name` is NUL-terminated UTF-16 that outlives the call.
    let deleted = unsafe { RegDeleteValueW(key.0, PCWSTR(name.as_ptr())) };
    if deleted.0 == 0 {
        Ok(true)
    } else if missing(deleted) {
        Ok(false)
    } else {
        Err(code(deleted))
    }
}

/// Removes an empty key that tests created under a throwaway name. It refuses anything under Windows' own
/// `CurrentVersion` branch, so it can never remove the `Run` key or the entries beside it.
///
/// # Errors
/// The key name is refused or Windows could not remove the key (for instance, it is not empty).
#[allow(unsafe_code)]
pub fn delete_empty_key(subkey: &str) -> io::Result<()> {
    use windows::Win32::System::Registry::RegDeleteKeyW;
    if subkey.to_ascii_lowercase().contains("currentversion") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "this key is not a throwaway key",
        ));
    }
    let subkey = wide(subkey, "key", MAX_NAME_CHARS * 4)?;
    // SAFETY: `subkey` is NUL-terminated UTF-16 that outlives the call.
    let deleted = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr())) };
    if deleted.0 == 0 || missing(deleted) {
        Ok(())
    } else {
        Err(code(deleted))
    }
}
