//! A recursive, non-blocking watch on one folder: `ReadDirectoryChangesW` with an overlapped read that is checked, never waited on.

use std::{
    cell::UnsafeCell,
    ffi::OsString,
    fmt,
    fs::{File, OpenOptions},
    io,
    os::windows::{
        ffi::OsStringExt,
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Foundation::{ERROR_IO_INCOMPLETE, ERROR_NOTIFY_ENUM_DIR, HANDLE},
        Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_ACTION_MODIFIED, FILE_FLAG_BACKUP_SEMANTICS,
            FILE_FLAG_OVERLAPPED, FILE_FLAGS_AND_ATTRIBUTES, FILE_LIST_DIRECTORY,
            FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME,
            FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FILE_SHARE_DELETE,
            FILE_SHARE_READ, FILE_SHARE_WRITE, GetFileInformationByHandle, ReadDirectoryChangesW,
        },
        System::{
            IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
            Threading::CreateEventW,
        },
    },
    core::PCWSTR,
};

// Windows caps notification buffers on network shares at 64 KiB.
const BUFFER_BYTES: usize = 64 * 1024;

/// The next batch, or a request to enumerate again after a notification gap.
#[derive(Debug)]
pub enum Changes {
    /// Each changed path, and whether something there was only written to: not added, removed or renamed.
    Paths(Vec<(PathBuf, bool)>),
    /// Notifications were dropped (the buffer overflowed or was empty): the folder has to be read again.
    Lost,
}

#[repr(align(4))]
struct Buffer([u8; BUFFER_BYTES]);

/// Which folder this is: the volume serial number and the folder index on that volume.
type FolderId = (u32, u64);

/// A pending recursive directory read. The buffers stay valid until cancellation completes.
pub struct DirectoryWatch {
    root: PathBuf,
    id: FolderId,
    directory: File,
    _event: OwnedHandle,
    // These allocations stay fixed and are written by Windows until the request completes.
    buffer: Box<UnsafeCell<Buffer>>,
    request: Box<UnsafeCell<OVERLAPPED>>,
    pending: bool,
}

impl fmt::Debug for DirectoryWatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DirectoryWatch").finish_non_exhaustive()
    }
}

fn open_folder(path: &Path, flags: FILE_FLAGS_AND_ATTRIBUTES) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(FILE_LIST_DIRECTORY.0)
        .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE).0)
        .custom_flags(flags.0)
        .open(path)
}

#[allow(unsafe_code)]
fn folder_id(directory: &File) -> io::Result<FolderId> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is an open file owned by `directory` and `info` is a writable record of the right type.
    unsafe { GetFileInformationByHandle(HANDLE(directory.as_raw_handle()), &mut info) }
        .map_err(os_error)?;
    Ok((
        info.dwVolumeSerialNumber,
        (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
    ))
}

fn os_error(error: windows::core::Error) -> io::Error {
    // A Win32 error code travels in the low 16 bits of its HRESULT.
    io::Error::from_raw_os_error(i32::from(error.code().0 as u16))
}

impl DirectoryWatch {
    /// Opens `root` for watching. The folder stays deletable and renamable while it is watched.
    #[allow(unsafe_code)]
    pub fn open(root: PathBuf) -> io::Result<Self> {
        let directory = open_folder(&root, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED)?;
        let id = folder_id(&directory)?;
        // SAFETY: no attributes and no name: a new private manual-reset event.
        let handle =
            unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.map_err(os_error)?;
        // SAFETY: CreateEventW returned a fresh handle that nothing else owns.
        let event = unsafe { OwnedHandle::from_raw_handle(handle.0) };
        let mut watch = Self {
            root,
            id,
            directory,
            request: Box::new(UnsafeCell::new(OVERLAPPED {
                hEvent: HANDLE(event.as_raw_handle()),
                ..OVERLAPPED::default()
            })),
            _event: event,
            buffer: Box::new(UnsafeCell::new(Buffer([0; BUFFER_BYTES]))),
            pending: false,
        };
        watch.arm()?;
        Ok(watch)
    }

    /// Is `path` still the folder this watch follows? A folder renamed away and replaced by another one at the same path
    /// is not: the watch keeps following the old one. A volume that gives no folder index cannot tell, and says yes.
    pub fn is_same_folder_as(&self, path: &Path) -> bool {
        let Ok(directory) = open_folder(path, FILE_FLAG_BACKUP_SEMANTICS) else {
            return false;
        };
        folder_id(&directory)
            .is_ok_and(|id| id.0 == self.id.0 && (id.1 == 0 || self.id.1 == 0 || id.1 == self.id.1))
    }

    fn handle(&self) -> HANDLE {
        HANDLE(self.directory.as_raw_handle())
    }

    #[allow(unsafe_code)]
    fn arm(&mut self) -> io::Result<()> {
        let filter = FILE_NOTIFY_CHANGE_FILE_NAME
            | FILE_NOTIFY_CHANGE_DIR_NAME
            | FILE_NOTIFY_CHANGE_SIZE
            | FILE_NOTIFY_CHANGE_LAST_WRITE;
        // SAFETY: the buffer is aligned and the request is boxed. Both are owned by self and live until the
        // request completes: Drop cancels and waits before they are freed.
        unsafe {
            ReadDirectoryChangesW(
                self.handle(),
                self.buffer.get().cast(),
                BUFFER_BYTES as u32,
                true,
                filter,
                None,
                Some(self.request.get()),
                None,
            )
        }
        .map_err(os_error)?;
        self.pending = true;
        Ok(())
    }

    /// The finished batch, if there is one, and queues the next read. Never waits.
    #[allow(unsafe_code)]
    pub fn poll(&mut self) -> io::Result<Option<Changes>> {
        let mut bytes = 0;
        // SAFETY: this handle and request are the outstanding pair. `false` means do not wait.
        let done =
            unsafe { GetOverlappedResult(self.handle(), self.request.get(), &mut bytes, false) };
        let change = match done {
            Ok(()) => {
                self.pending = false;
                // SAFETY: the request completed and the next read is not queued yet.
                let buffer = unsafe { &(*self.buffer.get()).0 };
                match buffer.get(..bytes as usize) {
                    Some(records) if !records.is_empty() => read_paths(records, &self.root),
                    // A zero-length success is how Windows reports an overflowed buffer.
                    _ => Changes::Lost,
                }
            }
            Err(error) if error.code() == ERROR_IO_INCOMPLETE.to_hresult() => return Ok(None),
            Err(error) => {
                self.pending = false;
                if error.code() != ERROR_NOTIFY_ENUM_DIR.to_hresult() {
                    return Err(os_error(error));
                }
                Changes::Lost
            }
        };
        self.arm()?;
        Ok(Some(change))
    }
}

impl Drop for DirectoryWatch {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        if self.pending {
            let mut bytes = 0;
            // SAFETY: cancel this request, then wait for it to end before its memory is freed. A cancel can race a
            // normal completion, and a lost device completes it with an error: any result ends the request.
            unsafe {
                let _ = CancelIoEx(self.handle(), Some(self.request.get()));
                let _ = GetOverlappedResult(self.handle(), self.request.get(), &mut bytes, true);
            }
        }
    }
}

/// Reads the `FILE_NOTIFY_INFORMATION` records of one batch. Anything that does not parse counts as a gap.
fn read_paths(mut records: &[u8], root: &Path) -> Changes {
    let mut paths = Vec::new();
    loop {
        let Some(header) = records.first_chunk::<12>() else {
            return Changes::Lost;
        };
        let next = u32::from_le_bytes([header[0], header[1], header[2], header[3]]) as usize;
        let name_len = u32::from_le_bytes([header[8], header[9], header[10], header[11]]) as usize;
        let Some(name) = records.get(12..12usize.saturating_add(name_len)) else {
            return Changes::Lost;
        };
        if name_len == 0 || name_len % 2 != 0 {
            return Changes::Lost;
        }
        let wide: Vec<u16> = name
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        let action = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
        paths.push((
            root.join(OsString::from_wide(&wide)),
            action == FILE_ACTION_MODIFIED.0,
        ));
        if next == 0 {
            return Changes::Paths(paths);
        }
        if next < 12 + name_len || next >= records.len() {
            return Changes::Lost;
        }
        records = &records[next..];
    }
}
