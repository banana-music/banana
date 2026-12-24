//! Non-Windows placeholder for the Credential Manager functions.

use std::io;

use zeroize::Zeroizing;

/// Longest target name accepted on Windows.
pub const MAX_TARGET_CHARS: usize = 128;
/// Largest value Windows stores in a generic credential.
pub const MAX_CREDENTIAL_BYTES: usize = 2560;

fn unsupported() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "Credential Manager exists only on Windows",
    )
}

pub fn read_generic_credential(_target: &str) -> io::Result<Option<Zeroizing<Vec<u8>>>> {
    Err(unsupported())
}

pub fn write_generic_credential(_target: &str, _comment: &str, _value: &[u8]) -> io::Result<()> {
    Err(unsupported())
}

pub fn delete_generic_credential(_target: &str) -> io::Result<bool> {
    Err(unsupported())
}

/// No system random source without Windows here.
pub fn random_bytes<const N: usize>() -> Option<zeroize::Zeroizing<[u8; N]>> {
    None
}
