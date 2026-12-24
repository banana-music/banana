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

/// Derives a local key from Apple's library playlist ID. Windows keeps the install secret separate
/// from the WebView profile and from the Apple credentials that sign-out removes.
pub fn playlist_genre_key(id: &str) -> Option<String> {
    use std::fmt::Write as _;
    use std::sync::{Mutex, OnceLock};

    const TARGET: &str = "Banana.PlaylistGenre.v1";
    static KEY: OnceLock<Mutex<Option<Zeroizing<Vec<u8>>>>> = OnceLock::new();
    let mut key = KEY.get_or_init(|| Mutex::new(None)).lock().ok()?;
    if key.is_none() {
        *key = match read_generic_credential(TARGET).ok()? {
            Some(saved) if saved.len() == 32 => Some(saved),
            Some(_) => None,
            None => {
                let random = genre_secret()?;
                write_generic_credential(TARGET, "Banana playlist genre key", &random[..]).ok()?;
                Some(Zeroizing::new(random.to_vec()))
            }
        };
    }
    let digest = genre_hmac(key.as_ref()?, id.as_bytes())?;
    let mut encoded = String::with_capacity(64);
    for byte in digest {
        write!(encoded, "{byte:02x}").ok()?;
    }
    Some(encoded)
}

/// `N` bytes from the system's random source, for one-time secrets and ids. `None` if Windows refuses.
#[allow(unsafe_code)]
pub fn random_bytes<const N: usize>() -> Option<Zeroizing<[u8; N]>> {
    use windows::Win32::Security::Cryptography::{
        BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
    };

    let mut bytes = Zeroizing::new([0; N]);
    // SAFETY: the system RNG takes no algorithm handle and writes only into the supplied slice.
    unsafe { BCryptGenRandom(None, &mut bytes[..], BCRYPT_USE_SYSTEM_PREFERRED_RNG) }
        .ok()
        .ok()?;
    Some(bytes)
}

#[allow(unsafe_code)]
fn genre_secret() -> Option<Zeroizing<[u8; 32]>> {
    use windows::Win32::Security::Cryptography::{
        BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
    };

    let mut bytes = Zeroizing::new([0; 32]);
    // SAFETY: the system RNG takes no algorithm handle and writes only into the supplied slice.
    unsafe { BCryptGenRandom(None, &mut bytes[..], BCRYPT_USE_SYSTEM_PREFERRED_RNG) }
        .ok()
        .ok()?;
    Some(bytes)
}

#[allow(unsafe_code)]
fn genre_hmac(key: &[u8], id: &[u8]) -> Option<[u8; 32]> {
    use windows::Win32::Security::Cryptography::{BCRYPT_HMAC_SHA256_ALG_HANDLE, BCryptHash};

    let mut digest = [0; 32];
    // SAFETY: CNG owns the predefined HMAC handle. The key, input, and output slices live through this call.
    unsafe { BCryptHash(BCRYPT_HMAC_SHA256_ALG_HANDLE, Some(key), id, &mut digest) }
        .ok()
        .ok()?;
    Some(digest)
}

#[cfg(test)]
mod genre_key_tests {
    use super::genre_hmac;

    #[test]
    fn playlist_hmac_matches_the_rfc_4231_vector() {
        let expected = [
            0xb0, 0x34, 0x4c, 0x61, 0xd8, 0xdb, 0x38, 0x53, 0x5c, 0xa8, 0xaf, 0xce, 0xaf, 0x0b,
            0xf1, 0x2b, 0x88, 0x1d, 0xc2, 0x00, 0xc9, 0x83, 0x3d, 0xa7, 0x26, 0xe9, 0x37, 0x6c,
            0x2e, 0x32, 0xcf, 0xf7,
        ];
        assert_eq!(genre_hmac(&[0x0b; 20], b"Hi There"), Some(expected));
    }
}
