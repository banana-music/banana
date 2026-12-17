//! One generic credential in Windows Credential Manager, per user, on this PC.
//!
//! Banana keeps the Apple Music developer token here, so it never sits in a file or in the repo. The credential is written
//! with `CRED_PERSIST_LOCAL_MACHINE`: it stays on this PC for this Windows user and does not roam with the profile. Values
//! are bytes: callers decide the encoding. Every copy this module makes is zeroised, and the buffer Windows returns is
//! wiped before it is freed.

use std::io;

use windows::Win32::Foundation::ERROR_NOT_FOUND;
use windows::Win32::Security::Credentials::{
    CRED_FLAGS, CRED_MAX_CREDENTIAL_BLOB_SIZE, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
    CREDENTIALW, CredDeleteW, CredFree, CredReadW, CredWriteW,
};
use windows::core::{PCWSTR, PWSTR};
use zeroize::Zeroizing;

/// Longest target name accepted here. Windows allows far more; Banana's names are short and fixed.
pub const MAX_TARGET_CHARS: usize = 128;
/// Largest value Windows stores in a generic credential.
pub const MAX_CREDENTIAL_BYTES: usize = CRED_MAX_CREDENTIAL_BLOB_SIZE as usize;

/// Targets are printable ASCII without spaces, 1 to [`MAX_TARGET_CHARS`] characters, so a name can never be confused with
/// another or carry control characters into the Credential Manager UI.
fn wide_target(target: &str) -> io::Result<Vec<u16>> {
    let ok = !target.is_empty()
        && target.len() <= MAX_TARGET_CHARS
        && target.bytes().all(|b| b.is_ascii_graphic());
    if !ok {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "credential target must be 1 to 128 printable ASCII characters",
        ));
    }
    Ok(target.encode_utf16().chain(std::iter::once(0)).collect())
}

fn is_not_found(error: &windows::core::Error) -> bool {
    error.code() == ERROR_NOT_FOUND.to_hresult()
}

/// Reads the value of the generic credential `target`. `Ok(None)` when there is none.
#[allow(unsafe_code)]
pub fn read_generic_credential(target: &str) -> io::Result<Option<Zeroizing<Vec<u8>>>> {
    let name = wide_target(target)?;
    let mut found: *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: `name` is a NUL-terminated UTF-16 string that outlives the call, and `found` is a valid out pointer. On
    // success Windows stores a pointer to a buffer it allocated, which is freed with CredFree below and nowhere else.
    let read = unsafe {
        CredReadW(
            PCWSTR(name.as_ptr()),
            CRED_TYPE_GENERIC,
            None,
            &raw mut found,
        )
    };
    match read {
        Err(error) if is_not_found(&error) => return Ok(None),
        Err(error) => return Err(io::Error::other(error)),
        Ok(()) => {}
    }
    if found.is_null() {
        return Err(io::Error::other("credential read returned no data"));
    }
    // SAFETY: `found` points to the CREDENTIALW that CredReadW allocated. Its blob pointer and size describe one buffer in
    // that same allocation, valid until CredFree. The bytes are copied out, then wiped in place, before the free.
    let value = unsafe {
        let credential = &*found;
        let len = credential.CredentialBlobSize as usize;
        let value = if len == 0 || credential.CredentialBlob.is_null() {
            Zeroizing::new(Vec::new())
        } else {
            let bytes = std::slice::from_raw_parts(credential.CredentialBlob, len);
            let copy = Zeroizing::new(bytes.to_vec());
            std::ptr::write_bytes(credential.CredentialBlob, 0, len);
            copy
        };
        CredFree(found.cast_const().cast());
        value
    };
    Ok(Some(value))
}

/// Creates or replaces the generic credential `target` with `value` (at most [`MAX_CREDENTIAL_BYTES`]).
#[allow(unsafe_code)]
pub fn write_generic_credential(target: &str, comment: &str, value: &[u8]) -> io::Result<()> {
    let mut name = wide_target(target)?;
    if value.len() > MAX_CREDENTIAL_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "credential value is too large",
        ));
    }
    let mut note: Vec<u16> = comment
        .chars()
        .filter(|c| !c.is_control())
        .take(256)
        .collect::<String>()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut blob = Zeroizing::new(value.to_vec());
    let size = u32::try_from(blob.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "credential value size"))?;
    let credential = CREDENTIALW {
        Flags: CRED_FLAGS(0),
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(name.as_mut_ptr()),
        Comment: PWSTR(note.as_mut_ptr()),
        CredentialBlobSize: size,
        CredentialBlob: if blob.is_empty() {
            std::ptr::null_mut()
        } else {
            blob.as_mut_ptr()
        },
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..CREDENTIALW::default()
    };
    // SAFETY: every pointer in `credential` points into `name`, `note` or `blob`, which are alive and unchanged until the
    // call returns. CredWriteW copies what it needs and keeps no pointer. No attributes are passed.
    unsafe { CredWriteW(&raw const credential, 0) }.map_err(io::Error::other)
}

/// Deletes the generic credential `target`. Returns `false` when there was none.
#[allow(unsafe_code)]
pub fn delete_generic_credential(target: &str) -> io::Result<bool> {
    let name = wide_target(target)?;
    // SAFETY: `name` is a NUL-terminated UTF-16 string that outlives the call; CredDeleteW keeps no pointer.
    match unsafe { CredDeleteW(PCWSTR(name.as_ptr()), CRED_TYPE_GENERIC, None) } {
        Ok(()) => Ok(true),
        Err(error) if is_not_found(&error) => Ok(false),
        Err(error) => Err(io::Error::other(error)),
    }
}
