//! Single-instance delivery of `banana://soundcloud/callback?...` URLs on Windows.
//!
//! When the user finishes SoundCloud OAuth in their browser, Windows launches a second copy of
//! Banana with the callback URL as an argument. That second copy sees the primary instance mutex,
//! sends the validated callback URL over a local-only named pipe (`PIPE_REJECT_REMOTE_CLIENTS`),
//! and exits. Only URLs matching [`SOUNDCLOUD_CALLBACK_PREFIX`] within [`MAX_CALLBACK_BYTES`] are
//! sent or accepted.

use std::io;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GENERIC_WRITE, HANDLE,
    INVALID_HANDLE_VALUE,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_NONE, FlushFileBuffers, OPEN_EXISTING,
    PIPE_ACCESS_INBOUND, ReadFile, WriteFile,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT, WaitNamedPipeW,
};
use windows::core::PCWSTR;

/// The only URL prefix delivered across instances for OAuth sign-in.
pub const SOUNDCLOUD_CALLBACK_PREFIX: &str = "banana://soundcloud/callback?";
/// Hard byte cap on any callback URL crossing the pipe.
pub const MAX_CALLBACK_BYTES: usize = 8192;
const PIPE_NAME_PREFIX: &str = r"\\.\pipe\Banana.Callback.";
const PIPE_WAIT_MS: u32 = 500;

/// True when `value` is a bounded, control-free `banana://soundcloud/callback?...` URL.
pub fn is_soundcloud_callback(value: &str) -> bool {
    value.starts_with(SOUNDCLOUD_CALLBACK_PREFIX)
        && value.len() <= MAX_CALLBACK_BYTES
        && !value.chars().any(char::is_control)
}

/// Extracts the first valid SoundCloud callback URL from command-line arguments (skipping argv[0]).
pub fn extract_callback_arg<I>(args: I) -> Option<String>
where
    I: IntoIterator<Item = String>,
{
    args.into_iter()
        .skip(1)
        .find(|arg| is_soundcloud_callback(arg))
}

fn wide_pipe_name(app_id: &str) -> io::Result<Vec<u16>> {
    if app_id.is_empty()
        || app_id.len() > 128
        || !app_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid callback pipe app id",
        ));
    }
    Ok(format!("{PIPE_NAME_PREFIX}{app_id}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect())
}

#[allow(unsafe_code)]
fn close_handle(handle: HANDLE) {
    if !handle.is_invalid() && !handle.0.is_null() {
        // SAFETY: `handle` is an owned Win32 handle that has not been closed yet.
        let _ = unsafe { CloseHandle(handle) };
    }
}

/// Sends a validated SoundCloud callback URL to the running primary instance for `app_id`.
/// Returns `true` when the bytes were written to the primary's pipe.
#[allow(unsafe_code)]
pub fn send_callback_to_primary(app_id: &str, callback: &str) -> bool {
    if !is_soundcloud_callback(callback) {
        return false;
    }
    let Ok(name) = wide_pipe_name(app_id) else {
        return false;
    };
    send_raw_to_pipe(&name, callback.as_bytes())
}

#[allow(unsafe_code)]
fn send_raw_to_pipe(name: &[u16], payload: &[u8]) -> bool {
    let mut handle = open_pipe_for_write(name);
    if handle.is_err() {
        // SAFETY: `name` is a NUL-terminated UTF-16 pipe path alive for the call.
        let waited = unsafe { WaitNamedPipeW(PCWSTR(name.as_ptr()), PIPE_WAIT_MS) };
        if waited.as_bool() {
            handle = open_pipe_for_write(name);
        }
    }
    let Ok(handle) = handle else {
        return false;
    };
    let mut written = 0u32;
    // SAFETY: `handle` is an open writable pipe, `payload` is alive for the call, and `written` is a valid out pointer.
    let ok = unsafe { WriteFile(handle, Some(payload), Some(&raw mut written), None) }.is_ok()
        && written as usize == payload.len();
    if ok {
        // SAFETY: `handle` is an open writable pipe; flushing waits for the server to read the bytes before closing.
        let _ = unsafe { FlushFileBuffers(handle) };
    }
    close_handle(handle);
    ok
}

#[allow(unsafe_code)]
fn open_pipe_for_write(name: &[u16]) -> Result<HANDLE, windows::core::Error> {
    // SAFETY: `name` is a NUL-terminated UTF-16 pipe path alive for the call.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(name.as_ptr()),
            GENERIC_WRITE.0,
            FILE_SHARE_NONE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
    }?;
    if handle == INVALID_HANDLE_VALUE {
        return Err(windows::core::Error::from(ERROR_PIPE_BUSY));
    }
    Ok(handle)
}

/// Local-only named pipe listener owned by the primary instance. Dropping it stops the worker thread.
pub struct CallbackListener {
    pipe_name: Vec<u16>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for CallbackListener {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallbackListener").finish_non_exhaustive()
    }
}

impl CallbackListener {
    /// Starts listening on `\\.\pipe\Banana.Callback.<app_id>` and calls `on_callback` for each
    /// validated `banana://soundcloud/callback?...` URL received.
    #[allow(unsafe_code)]
    pub fn start(
        app_id: &str,
        mut on_callback: impl FnMut(String) + Send + 'static,
    ) -> io::Result<Self> {
        let pipe_name = wide_pipe_name(app_id)?;
        let handle = create_pipe_instance(&pipe_name)?;
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let raw_handle = handle.0 as usize;
        let worker = thread::Builder::new()
            .name("banana-callback-pipe".into())
            .spawn(move || {
                let handle = HANDLE(raw_handle as *mut std::ffi::c_void);
                let mut buffer = vec![0u8; MAX_CALLBACK_BYTES + 1];
                while !stop_flag.load(Ordering::Acquire) {
                    // SAFETY: `handle` is an open server-side named pipe created by this thread's owner.
                    let connected = unsafe { ConnectNamedPipe(handle, None) };
                    let is_connected = match connected {
                        Ok(()) => true,
                        Err(err) => {
                            err.code() == ERROR_PIPE_CONNECTED.to_hresult()
                                || err.code() == ERROR_NO_DATA.to_hresult()
                        }
                    };
                    if !is_connected {
                        continue;
                    }
                    if stop_flag.load(Ordering::Acquire) {
                        // SAFETY: `handle` is connected; disconnect before exiting.
                        let _ = unsafe { DisconnectNamedPipe(handle) };
                        break;
                    }
                    let mut total = 0usize;
                    while total < buffer.len() {
                        let mut read = 0u32;
                        // SAFETY: `handle` is a connected readable pipe and the remaining slice of `buffer` is valid.
                        let ok = unsafe {
                            ReadFile(
                                handle,
                                Some(&mut buffer[total..]),
                                Some(&raw mut read),
                                None,
                            )
                        }
                        .is_ok();
                        if !ok || read == 0 {
                            break;
                        }
                        total += read as usize;
                    }
                    // SAFETY: `handle` is a server-side named pipe; disconnect so the next client can connect.
                    let _ = unsafe { DisconnectNamedPipe(handle) };
                    if total > 0
                        && total <= MAX_CALLBACK_BYTES
                        && let Ok(text) = std::str::from_utf8(&buffer[..total])
                        && is_soundcloud_callback(text)
                    {
                        on_callback(text.to_owned());
                    }
                }
                close_handle(handle);
            })
            .inspect_err(|_| close_handle(handle))?;

        Ok(Self {
            pipe_name,
            stop,
            worker: Some(worker),
        })
    }
}

impl Drop for CallbackListener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        // Wake a blocked ConnectNamedPipe call with an empty write, which the loop ignores.
        let _ = send_raw_to_pipe(&self.pipe_name, b"");
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[allow(unsafe_code)]
fn create_pipe_instance(name: &[u16]) -> io::Result<HANDLE> {
    // SAFETY: `name` is a NUL-terminated UTF-16 pipe name alive for the call. No remote clients are accepted.
    let handle = unsafe {
        CreateNamedPipeW(
            PCWSTR(name.as_ptr()),
            PIPE_ACCESS_INBOUND,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            0,
            u32::try_from(MAX_CALLBACK_BYTES).unwrap_or(8192),
            0,
            None,
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle.0.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(handle)
}
