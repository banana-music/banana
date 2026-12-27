//! Windows single-instance guard backed by a per-session named mutex.
//!
//! The first instance creates `Local\Banana.Instance.<app_id>` and keeps the
//! mutex handle for as long as its guard lives. A later instance detects
//! `ERROR_ALREADY_EXISTS`, closes its duplicate handle, posts the activation
//! message to the primary's `Banana.Main` window, and returns
//! `ForwardedToPrimary`. Only the registered message id crosses instances: no
//! command line, file, or pipe data is sent.

use banana_os::{InstanceGuard, InstanceOutcome, OsError};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, WPARAM,
};
use windows::Win32::System::Threading::{CreateMutexW, OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW};
use windows::core::HSTRING;

use std::time::{Duration, Instant};

use crate::activate_message_id;

/// Prefix of the per-session mutex name, followed by the application id.
const MUTEX_NAME_PREFIX: &str = "Local\\Banana.Instance.";
/// Prefix of the mutex that is there while the primary ends, after its window is gone.
const ENDING_NAME_PREFIX: &str = "Local\\Banana.Ending.";
/// How long a new instance waits for one that ends, and how often it looks.
const ENDING_LIMIT: Duration = Duration::from_secs(10);
const ENDING_POLL: Duration = Duration::from_millis(50);
/// Window class of the primary instance's top-level window.
pub(crate) const MAIN_WINDOW_CLASS: &str = "Banana.Main";

/// Single-instance guard backed by the `Local\Banana.Instance.<app_id>` mutex.
///
/// The first guard to acquire an `app_id` becomes the primary and keeps the
/// mutex handle until it is dropped. A guard that sees the mutex already exists
/// closes its duplicate handle and asks the primary window to activate, then
/// returns [`InstanceOutcome::ForwardedToPrimary`] whether or not that window
/// was found. While the primary ends (see [`Win32InstanceGuard::ending`]) it
/// waits for that instead and becomes the primary.
///
/// A second `acquire` on a guard that already owns the primary mutex first
/// releases the handle it holds, so the repeated call behaves like a fresh
/// acquisition and the guard never keeps two handles.
///
/// Known limit: another process in the same session can create the mutex first
/// and block Banana from starting. That is accepted because it requires code
/// already running as the user.
#[derive(Debug, Default)]
pub struct Win32InstanceGuard {
    /// Owned mutex handle while this guard is primary; `None` otherwise.
    mutex: Option<HANDLE>,
    /// The mutex of [`Win32InstanceGuard::ending`], once it was called.
    ending: Option<HANDLE>,
}

impl Win32InstanceGuard {
    /// Creates a guard that owns no mutex until [`InstanceGuard::acquire`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Closes the owned mutex handles, if any. Safe to call more than once.
    fn release(&mut self) {
        for handle in [self.mutex.take(), self.ending.take()]
            .into_iter()
            .flatten()
        {
            close_handle(handle);
        }
    }

    /// The primary ends and its window is going: an instance started from now on
    /// waits until this process is gone, instead of waking a window that no
    /// longer shows. Without the mutex it starts nothing, as before.
    pub fn ending(&mut self, app_id: &str) {
        if self.mutex.is_some() && self.ending.is_none() {
            self.ending = create_mutex(ENDING_NAME_PREFIX, app_id).map(|(handle, _)| handle);
        }
    }

    /// Runs the mutex logic for `app_id` and calls `forward` only when
    /// another instance already owns the mutex. Production passes
    /// [`forward_activate`] through [`InstanceGuard::acquire`]; tests pass a
    /// local closure so they never search for or post to a window.
    pub(crate) fn acquire_with<F: FnOnce()>(
        &mut self,
        app_id: &str,
        forward: F,
    ) -> Result<InstanceOutcome, OsError> {
        // A guard owns at most one handle, so release a previous primary handle
        // before acquiring again.
        self.release();

        let until = Instant::now() + ENDING_LIMIT;
        loop {
            // Looked at first: a primary that is gone right after it leaves the
            // name free, and one that isn't ending has a window to wake.
            let ending = is_ending(app_id);
            let Some((handle, already_exists)) = create_mutex(MUTEX_NAME_PREFIX, app_id) else {
                return Err(OsError::Unavailable);
            };
            if !already_exists {
                self.mutex = Some(handle);
                return Ok(InstanceOutcome::Primary);
            }
            // The named mutex already exists: close our duplicate handle and
            // let the caller forward the activation request, which sends only
            // the registered id.
            close_handle(handle);
            if !ending || Instant::now() >= until {
                forward();
                return Ok(InstanceOutcome::ForwardedToPrimary);
            }
            std::thread::sleep(ENDING_POLL);
        }
    }
}

/// Creates or opens a named mutex without owning it. The second value says
/// whether it was there already.
#[allow(unsafe_code)]
fn create_mutex(prefix: &str, app_id: &str) -> Option<(HANDLE, bool)> {
    let name = HSTRING::from(format!("{prefix}{app_id}"));
    // SAFETY: `name` is an owned, NUL-terminated UTF-16 HSTRING that lives
    // for the call; no security attributes are passed and the mutex is not
    // requested as initially owned, so the call retains neither pointer nor
    // ownership on success.
    let handle = unsafe { CreateMutexW(None, false, &name) }.ok()?;
    if handle.0.is_null() {
        return None;
    }
    // SAFETY: GetLastError takes no pointers and simply reads the calling
    // thread's last-error code, which CreateMutexW has just set.
    let already_exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    Some((handle, already_exists))
}

/// Whether the primary for `app_id` is ending.
#[allow(unsafe_code)]
fn is_ending(app_id: &str) -> bool {
    let name = HSTRING::from(format!("{ENDING_NAME_PREFIX}{app_id}"));
    // SAFETY: `name` is an owned, NUL-terminated UTF-16 HSTRING that lives for
    // the call; the handle asked for is not inherited and is closed below.
    match unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &name) } {
        Ok(handle) => {
            close_handle(handle);
            true
        }
        Err(_) => false,
    }
}

impl InstanceGuard for Win32InstanceGuard {
    fn acquire(&mut self, app_id: &str) -> Result<InstanceOutcome, OsError> {
        self.acquire_with(app_id, forward_activate)
    }
}

impl Drop for Win32InstanceGuard {
    fn drop(&mut self) {
        self.release();
    }
}

/// Closes `handle` once when it is non-null.
#[allow(unsafe_code)]
fn close_handle(handle: HANDLE) {
    if handle.0.is_null() {
        return;
    }
    // SAFETY: `handle` is a non-null mutex handle that this guard owns and has
    // not closed yet; CloseHandle is called exactly once for it.
    let _ = unsafe { CloseHandle(handle) };
}

/// Posts the activation message to the primary window, if it exists.
#[allow(unsafe_code)]
fn forward_activate() {
    let class = HSTRING::from(MAIN_WINDOW_CLASS);
    // SAFETY: `class` is an owned, NUL-terminated UTF-16 HSTRING alive for the
    // call; FindWindowW only reads it and returns a plain window handle.
    let window = unsafe { FindWindowW(&class, None) };
    let Ok(hwnd) = window else {
        return;
    };
    if hwnd.0.is_null() {
        return;
    }
    let message_id = activate_message_id();
    if message_id == 0 {
        // Registration failed; a zero id must never be posted.
        return;
    }
    post_activate(hwnd, message_id);
}

/// Posts the activation message to `hwnd` without waiting for a reply.
#[allow(unsafe_code)]
fn post_activate(hwnd: HWND, message_id: u32) {
    // SAFETY: `hwnd` is a top-level window handle just returned by FindWindowW
    // (PostMessageW fails harmlessly if it closed meanwhile); wParam and lParam
    // are zero, so no pointer or data crosses processes, and PostMessageW is
    // asynchronous and never waits for the target thread.
    let _ = unsafe { PostMessageW(Some(hwnd), message_id, WPARAM(0), LPARAM(0)) };
}
