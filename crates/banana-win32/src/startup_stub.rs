//! Non-Windows placeholder for the registry values Banana uses to open at sign in.

use std::io;

/// The per-user key Windows runs at sign in.
pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

fn unsupported() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "the registry exists only on Windows",
    )
}

pub fn read_run_value(_subkey: &str, _name: &str) -> io::Result<Option<String>> {
    Err(unsupported())
}

pub fn write_run_value(_subkey: &str, _name: &str, _data: &str) -> io::Result<()> {
    Err(unsupported())
}

pub fn delete_run_value(_subkey: &str, _name: &str) -> io::Result<bool> {
    Err(unsupported())
}

pub fn delete_empty_key(_subkey: &str) -> io::Result<()> {
    Err(unsupported())
}
