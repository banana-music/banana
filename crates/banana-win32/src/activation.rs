//! Activation message registration and matching.
//!
//! The primary instance registers `Banana.Activate.v1` as a window message. A
//! second instance posts that id (with zero parameters, so no data crosses
//! processes) to the primary window. The primary's tao message hook checks
//! incoming messages with [`is_message`] or [`is_message_ref`].

use std::ffi::c_void;

#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{MSG, RegisterWindowMessageW};
#[cfg(windows)]
use windows::core::HSTRING;

/// Registered name of the activation message.
#[cfg(windows)]
const ACTIVATE_MESSAGE_NAME: &str = "Banana.Activate.v1";

/// Returns the registered window message id used to activate the primary instance.
///
/// Windows returns the same id for the same name within a session, normally in
/// the `0xC000..=0xFFFF` range. A return value of `0` means registration failed;
/// callers and [`is_message`] treat `0` as never matching, and the forwarding
/// path skips `PostMessageW` when it is `0`.
#[cfg(windows)]
#[allow(unsafe_code)]
pub fn activate_message_id() -> u32 {
    let name = HSTRING::from(ACTIVATE_MESSAGE_NAME);
    // SAFETY: `name` is an owned, NUL-terminated UTF-16 HSTRING that outlives
    // this call; RegisterWindowMessageW only reads it and returns a plain u32.
    unsafe { RegisterWindowMessageW(&name) }
}

/// Non-Windows stub: no window messages are registered, so the id is `0`.
#[cfg(not(windows))]
pub fn activate_message_id() -> u32 {
    0
}

/// Returns whether a raw message value equals the activation id `id`.
///
/// An `id` of `0` never matches, so a failed registration cannot accidentally
/// match `WM_NULL`.
pub fn is_message_id(message: u32, id: u32) -> bool {
    id != 0 && message == id
}

/// Returns whether `message`, borrowed from a tao message hook, carries the
/// activation id `id`. An `id` of `0` never matches.
#[cfg(windows)]
pub fn is_message_ref(message: &MSG, id: u32) -> bool {
    is_message_id(message.message, id)
}

/// Returns whether the raw pointer that tao hands to
/// `EventLoopBuilderExtWindows::with_msg_hook` points at a `MSG` carrying the
/// activation id `id`. Returns `false` for a null pointer or an `id` of `0`.
///
/// This is `unsafe` rather than a safe function because it dereferences a
/// caller-provided raw pointer; callers that already hold a `&MSG` can use the
/// safe [`is_message_ref`] instead.
///
/// # Safety
///
/// `raw` must be null or point to a valid, initialized `MSG` (as tao passes to
/// the Windows message hook) for the duration of this call. It is read as
/// exactly one `MSG` and no reference is kept.
#[cfg(windows)]
#[allow(unsafe_code)]
pub unsafe fn is_message(raw: *const c_void, id: u32) -> bool {
    if raw.is_null() || id == 0 {
        return false;
    }
    // SAFETY: the caller guarantees `raw` is non-null and points to a valid,
    // initialized `MSG`; we read exactly one `MSG` and retain no reference.
    let message = unsafe { &*raw.cast::<MSG>() };
    is_message_id(message.message, id)
}

/// Non-Windows stub: there is no Win32 message to inspect, so this is `false`.
///
/// # Safety
///
/// `raw` is never dereferenced on this platform; the same contract as on
/// Windows applies so callers can be written once.
#[cfg(not(windows))]
#[allow(unsafe_code)]
pub unsafe fn is_message(raw: *const c_void, id: u32) -> bool {
    let _ = (raw, id);
    false
}
