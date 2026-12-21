//! Non-Windows stub for URL protocol registration.

use std::io;
use std::path::Path;

pub const BANANA_PROTOCOL_KEY: &str = r"Software\Classes\banana";

pub fn register_url_protocol(_base_subkey: &str, _exe: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "URL protocol registration requires Windows",
    ))
}

pub fn read_url_protocol_command(_base_subkey: &str) -> io::Result<Option<String>> {
    Ok(None)
}
