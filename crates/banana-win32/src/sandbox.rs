//! An AppContainer for an add-on process.
//!
//! A process started in an AppContainer runs with a token that holds only the container's own SID and the capabilities
//! given at start. It cannot open the user's files, Banana's data folder or other add-ons: none of their ACLs name the
//! container. Banana grants the container read and execute on the add-on's own folder only ([`Sandbox::grant_read`]),
//! and gives it one capability, `internetClient`, so it can reach its service. It writes only inside its own folder
//! under `%LOCALAPPDATA%\Packages` ([`Sandbox::data_dir`]).

use std::ffi::c_void;
use std::io;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, HLOCAL, LocalFree, WIN32_ERROR};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, EXPLICIT_ACCESS_W, GRANT_ACCESS, GetNamedSecurityInfoW,
    NO_MULTIPLE_TRUSTEE, SE_FILE_OBJECT, SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_SID,
    TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
};
use windows::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeleteAppContainerProfile,
    DeriveAppContainerSidFromAppContainerName, GetAppContainerFolderPath,
};
use windows::Win32::Security::{
    ACL, CreateWellKnownSid, DACL_SECURITY_INFORMATION, FreeSid, PSECURITY_DESCRIPTOR, PSID,
    SECURITY_CAPABILITIES, SECURITY_MAX_SID_SIZE, SID_AND_ATTRIBUTES,
    SUB_CONTAINERS_AND_OBJECTS_INHERIT, WinCapabilityInternetClientSid,
};
use windows::Win32::Storage::FileSystem::{FILE_GENERIC_EXECUTE, FILE_GENERIC_READ};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::core::{HSTRING, PWSTR};

/// `SE_GROUP_ENABLED` (winnt.h): the capability is turned on in the token.
const SE_GROUP_ENABLED: u32 = 4;

/// An AppContainer profile: its SID, the one capability it starts with, and its own writable folder.
#[derive(Debug)]
pub struct Sandbox {
    /// Allocated by `CreateAppContainerProfile` or `DeriveAppContainerSidFromAppContainerName`; freed with `FreeSid`.
    sid: PSID,
    /// The `internetClient` capability SID, built in place.
    internet: Vec<u8>,
    data_dir: PathBuf,
}

// SAFETY: the SID is plain memory owned by this value alone, never shared and only freed in `Drop`.
#[allow(unsafe_code)]
unsafe impl Send for Sandbox {}

fn hresult_is(error: &windows::core::Error, code: WIN32_ERROR) -> bool {
    error.code() == code.to_hresult()
}

fn win32(code: WIN32_ERROR) -> io::Result<()> {
    if code.is_ok() {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code.0 as i32))
    }
}

impl Sandbox {
    /// Opens the AppContainer `name` (such as `Banana.Addon.soundcloud-web`), creating its profile the first time.
    #[allow(unsafe_code)]
    pub fn open(name: &str, display: &str) -> io::Result<Self> {
        let wide_name = HSTRING::from(name);
        let wide_display = HSTRING::from(display);
        // SAFETY: both strings are NUL-terminated HSTRINGs alive for the call; no capabilities are passed; on success the
        // call returns a SID that this value owns and frees once.
        let created =
            unsafe { CreateAppContainerProfile(&wide_name, &wide_display, &wide_display, None) };
        let sid = match created {
            Ok(sid) => sid,
            Err(error) if hresult_is(&error, ERROR_ALREADY_EXISTS) => {
                // SAFETY: `wide_name` is a NUL-terminated HSTRING alive for the call; the SID returned is owned here.
                unsafe { DeriveAppContainerSidFromAppContainerName(&wide_name) }
                    .map_err(io::Error::other)?
            }
            Err(error) => return Err(io::Error::other(error)),
        };
        // From here on the SID is owned by a value whose `Drop` frees it, also on the error paths below.
        let mut sandbox = Self {
            sid,
            internet: vec![0u8; SECURITY_MAX_SID_SIZE as usize],
            data_dir: PathBuf::new(),
        };
        let mut size = SECURITY_MAX_SID_SIZE;
        // SAFETY: `internet` is a writable buffer of `size` bytes, the largest a SID can be, alive for the call.
        unsafe {
            CreateWellKnownSid(
                WinCapabilityInternetClientSid,
                None,
                Some(PSID(sandbox.internet.as_mut_ptr().cast::<c_void>())),
                &mut size,
            )
        }
        .map_err(io::Error::other)?;
        sandbox.internet.truncate(size as usize);
        sandbox.data_dir = sandbox.folder()?;
        Ok(sandbox)
    }

    /// The container's own folder under `%LOCALAPPDATA%\Packages`, the one place it can write.
    #[allow(unsafe_code)]
    fn folder(&self) -> io::Result<PathBuf> {
        let mut text = PWSTR::null();
        // SAFETY: `self.sid` is a valid SID owned by `self`; `text` receives a LocalAlloc'd string freed below.
        unsafe { ConvertSidToStringSidW(self.sid, &mut text) }.map_err(io::Error::other)?;
        // SAFETY: `text` was just filled with a NUL-terminated string.
        let sid_text = unsafe { text.to_hstring() };
        // SAFETY: `text` came from ConvertSidToStringSidW, which documents LocalFree, and is freed exactly once.
        unsafe { LocalFree(Some(HLOCAL(text.0.cast()))) };
        // SAFETY: `sid_text` is a NUL-terminated HSTRING alive for the call; the path returned is CoTaskMemAlloc'd.
        let path = unsafe { GetAppContainerFolderPath(&sid_text) }.map_err(io::Error::other)?;
        // SAFETY: `path` was just filled with a NUL-terminated string.
        let folder = unsafe { path.to_string() }.map_err(io::Error::other);
        // SAFETY: `path` came from GetAppContainerFolderPath, which documents CoTaskMemFree, and is freed exactly once.
        unsafe { CoTaskMemFree(Some(path.0.cast_const().cast())) };
        Ok(PathBuf::from(folder?))
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// Lets the container read and run what is in `folder` and below it. Adds to the folder's existing ACL; nothing
    /// else changes, and doing it again changes nothing.
    #[allow(unsafe_code)]
    pub fn grant_read(&self, folder: &Path) -> io::Result<()> {
        let path = HSTRING::from(folder.as_os_str());
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: `path` is a NUL-terminated HSTRING alive for the call; `dacl` and `descriptor` are valid locations. The
        // DACL points into `descriptor`, which is freed with LocalFree below once the new ACL no longer needs it.
        win32(unsafe {
            GetNamedSecurityInfoW(
                &path,
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                None,
                None,
                Some(&mut dacl),
                None,
                &mut descriptor,
            )
        })?;
        let access = EXPLICIT_ACCESS_W {
            grfAccessPermissions: FILE_GENERIC_READ.0 | FILE_GENERIC_EXECUTE.0,
            grfAccessMode: GRANT_ACCESS,
            grfInheritance: SUB_CONTAINERS_AND_OBJECTS_INHERIT,
            Trustee: TRUSTEE_W {
                pMultipleTrustee: std::ptr::null_mut(),
                MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
                TrusteeForm: TRUSTEE_IS_SID,
                TrusteeType: TRUSTEE_IS_UNKNOWN,
                // With TRUSTEE_IS_SID the name field carries the SID pointer.
                ptstrName: PWSTR(self.sid.0.cast()),
            },
        };
        let mut updated: *mut ACL = std::ptr::null_mut();
        // SAFETY: `access` names a SID owned by `self`; `dacl` is the folder's current DACL (inside `descriptor`, still
        // alive); `updated` receives a LocalAlloc'd ACL freed below.
        let merged = win32(unsafe { SetEntriesInAclW(Some(&[access]), Some(dacl), &mut updated) });
        let result = merged.and_then(|()| {
            // SAFETY: `path` is alive; `updated` is the complete new DACL built above. Setting it also passes the
            // inheritable entry down to the files and folders below.
            win32(unsafe {
                SetNamedSecurityInfoW(
                    &path,
                    SE_FILE_OBJECT,
                    DACL_SECURITY_INFORMATION,
                    None,
                    None,
                    Some(updated),
                    None,
                )
            })
        });
        // SAFETY: both were LocalAlloc'd by the calls above (or are null, which LocalFree accepts) and are freed once.
        unsafe {
            LocalFree(Some(HLOCAL(updated.cast())));
            LocalFree(Some(HLOCAL(descriptor.0)));
        }
        result
    }

    /// What `CreateProcessW` needs to start a process in this container. The pointers inside stay valid while `self`
    /// and `capability` do.
    pub(crate) fn capabilities<'a>(
        &'a self,
        capability: &'a mut SID_AND_ATTRIBUTES,
    ) -> SECURITY_CAPABILITIES {
        *capability = SID_AND_ATTRIBUTES {
            Sid: PSID(self.internet.as_ptr().cast_mut().cast::<c_void>()),
            Attributes: SE_GROUP_ENABLED,
        };
        SECURITY_CAPABILITIES {
            AppContainerSid: self.sid,
            Capabilities: std::ptr::from_mut(capability),
            CapabilityCount: 1,
            Reserved: 0,
        }
    }
}

impl Drop for Sandbox {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // SAFETY: the SID came from CreateAppContainerProfile or DeriveAppContainerSidFromAppContainerName, which document
        // FreeSid, and is freed exactly once, here.
        unsafe { FreeSid(self.sid) };
    }
}

/// Removes the AppContainer profile `name` and its folder. Used when an add-on is uninstalled, and by tests.
#[allow(unsafe_code)]
pub fn delete_sandbox(name: &str) -> io::Result<()> {
    let wide = HSTRING::from(name);
    // SAFETY: `wide` is a NUL-terminated HSTRING alive for the call.
    unsafe { DeleteAppContainerProfile(&wide) }.map_err(io::Error::other)
}
