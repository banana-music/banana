//! Who signed an executable, by Windows' own Authenticode check.
//!
//! The file is opened first and held open without write or delete sharing ([`HeldFile`]), so nobody can change, replace
//! or rename it while it is checked and then started. The check runs on that open handle, so the bytes that are checked
//! are the bytes that Windows starts.

use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::Security::Cryptography::{
    CERT_CONTEXT, CERT_NAME_ATTR_TYPE, CertGetNameStringW, szOID_COUNTRY_NAME,
    szOID_ORGANIZATION_NAME,
};
use windows::Win32::Security::WinTrust::{
    WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO,
    WTD_CACHE_ONLY_URL_RETRIEVAL, WTD_CHOICE_FILE, WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE,
    WTD_STATEACTION_VERIFY, WTD_UI_NONE, WTHelperGetProvSignerFromChain,
    WTHelperProvDataFromStateData, WinVerifyTrust,
};
use windows::core::{GUID, PCSTR, PCWSTR};

/// `FILE_SHARE_READ`: others may read the file while it is held, but not write, delete or rename it.
const SHARE_READ: u32 = 0x1;

/// An executable opened so that it can't change until this is dropped.
#[derive(Debug)]
pub struct HeldFile {
    file: File,
    path: PathBuf,
}

impl HeldFile {
    /// Opens `path` for reading and keeps others from writing, deleting or renaming it.
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .share_mode(SHARE_READ)
            .open(path)?;
        Ok(Self {
            file,
            path: path.to_path_buf(),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// The organization (`O`) and country (`C`) of the certificate that signed a file Windows trusts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signer {
    pub organization: String,
    pub country: String,
}

/// Checks the file's Authenticode signature the way Windows does for a download, without asking anything online, and
/// returns its signer. An unsigned file, a broken signature or a certificate Windows does not trust is an error.
#[allow(unsafe_code)]
pub fn verified_signer(held: &HeldFile) -> io::Result<Signer> {
    let path: Vec<u16> = held
        .path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut file_info = WINTRUST_FILE_INFO {
        cbStruct: struct_size::<WINTRUST_FILE_INFO>()?,
        pcwszFilePath: PCWSTR(path.as_ptr()),
        hFile: HANDLE(held.file.as_raw_handle()),
        pgKnownSubject: std::ptr::null_mut(),
    };
    let mut data = WINTRUST_DATA {
        cbStruct: struct_size::<WINTRUST_DATA>()?,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 {
            pFile: &mut file_info,
        },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
        ..Default::default()
    };
    let mut action: GUID = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: `data` and the `file_info` and `path` it points to live until both calls below have returned, `action` is a
    // valid GUID, and no window is asked for. The handle in `file_info` is `held`'s open file.
    let status = unsafe {
        WinVerifyTrust(
            HWND::default(),
            &mut action,
            (&mut data as *mut WINTRUST_DATA).cast::<c_void>(),
        )
    };
    let signer = if status == 0 {
        // SAFETY: a successful verify left its state in `data.hWVTStateData`, which stays valid until the close below.
        unsafe { signer_of(data.hWVTStateData) }
    } else {
        Err(io::Error::other(format!(
            "the signature is not trusted (0x{:08x})",
            u32::from_ne_bytes(status.to_ne_bytes())
        )))
    };
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    // SAFETY: the same structure, now asking Windows to free the state of the verify above.
    let _ = unsafe {
        WinVerifyTrust(
            HWND::default(),
            &mut action,
            (&mut data as *mut WINTRUST_DATA).cast::<c_void>(),
        )
    };
    signer
}

/// The first signer's certificate in the state of a successful verify.
///
/// # Safety
/// `state` must be the `hWVTStateData` of a successful `WinVerifyTrust` that has not been closed yet.
#[allow(unsafe_code)]
unsafe fn signer_of(state: HANDLE) -> io::Result<Signer> {
    let missing = || io::Error::other("the signature names no signer");
    // SAFETY: the caller passes the open state of a successful verify.
    let provider = unsafe { WTHelperProvDataFromStateData(state) };
    if provider.is_null() {
        return Err(missing());
    }
    // SAFETY: `provider` is non-null provider data owned by that state.
    let signer = unsafe { WTHelperGetProvSignerFromChain(provider, 0, false, 0) };
    if signer.is_null() {
        return Err(missing());
    }
    // SAFETY: `signer` is non-null and owned by the same state.
    let signer = unsafe { &*signer };
    if signer.csCertChain == 0 || signer.pasCertChain.is_null() {
        return Err(missing());
    }
    // SAFETY: the chain holds `csCertChain` (at least one) entries; the first is the signer's own certificate.
    let cert = unsafe { (*signer.pasCertChain).pCert };
    if cert.is_null() {
        return Err(missing());
    }
    // SAFETY: `cert` is a certificate context owned by the state, valid until it is closed.
    let organization = unsafe { attribute(cert, szOID_ORGANIZATION_NAME) };
    // SAFETY: as above.
    let country = unsafe { attribute(cert, szOID_COUNTRY_NAME) };
    Ok(Signer {
        organization,
        country,
    })
}

/// One attribute of the certificate's subject, or an empty string when it has none.
///
/// # Safety
/// `cert` must be a valid certificate context.
#[allow(unsafe_code)]
unsafe fn attribute(cert: *const CERT_CONTEXT, oid: PCSTR) -> String {
    let kind = Some(oid.0.cast::<c_void>());
    // SAFETY: the caller passes a valid certificate; without a buffer the call only returns the length, with its nul.
    let length = unsafe { CertGetNameStringW(cert, CERT_NAME_ATTR_TYPE, 0, kind, None) } as usize;
    if length <= 1 {
        return String::new();
    }
    let mut name = vec![0u16; length];
    // SAFETY: as above, with a buffer of exactly the length asked for.
    let written =
        unsafe { CertGetNameStringW(cert, CERT_NAME_ATTR_TYPE, 0, kind, Some(&mut name)) } as usize;
    String::from_utf16_lossy(&name[..written.saturating_sub(1).min(length)])
}

fn struct_size<T>() -> io::Result<u32> {
    u32::try_from(size_of::<T>()).map_err(|_| io::Error::other("structure size"))
}
