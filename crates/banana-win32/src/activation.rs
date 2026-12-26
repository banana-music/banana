//! Activation message registration and matching.
//!
//! The primary instance registers `Banana.Activate.v1` as a window message. A
//! second instance posts that id (with zero parameters, so no data crosses
//! processes) to the primary window. The primary's tao message hook checks
//! incoming messages with [`is_message`] or [`is_message_ref`], or let
//! [`install_activation_hook`] install that check on a tao event loop builder.

use std::ffi::c_void;

#[cfg(windows)]
use tao::event_loop::EventLoopBuilder;
#[cfg(windows)]
use tao::platform::windows::EventLoopBuilderExtWindows;
#[cfg(windows)]
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
#[cfg(windows)]
use windows::Win32::System::Threading::GetCurrentThreadId;
#[cfg(windows)]
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    EnumThreadWindows, GetClassNameW, MSG, PBT_APMRESUMEAUTOMATIC, RegisterWindowMessageW,
    WM_CLOSE, WM_NCDESTROY, WM_POWERBROADCAST,
};
#[cfg(windows)]
use windows::core::BOOL;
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

/// Installs the activation message hook on a tao event loop builder.
///
/// The hook calls `on_activate` and returns `true`, skipping tao dispatch,
/// when the message id matches `message_id`. Every other message returns
/// `false`. An id of `0` never matches, so a failed registration is inert.
///
/// A tao builder holds one message hook, so this one also reports each
/// `WM_CLOSE` taken from the queue to `on_posted_close` with its window.
/// Another program posts it; a close button or Alt+F4 sends it to the window,
/// which never passes here. The message is still dispatched, except to tao's
/// hidden loop window: closing that one would leave Banana unable to end.
///
/// This is the supported way for the desktop shell to watch for the
/// activation message: the raw `MSG` pointer stays inside this crate.
///
/// ```text
/// let slot: Rc<OnceCell<EventLoopProxy<UserEvent>>> = Rc::default();
/// let hook_slot = Rc::clone(&slot);
/// banana_win32::install_activation_hook(
///     &mut builder,
///     banana_win32::activate_message_id(),
///     move || {
///         if let Some(proxy) = hook_slot.get() {
///             let _ = proxy.send_event(UserEvent::Activate);
///         }
///     },
///     |window| posted_close.set(Some(window)),
/// );
/// let mut event_loop = builder.build();
/// let _ = slot.set(event_loop.create_proxy());
/// ```
#[cfg(windows)]
#[allow(unsafe_code)]
pub fn install_activation_hook<T: 'static>(
    builder: &mut EventLoopBuilder<T>,
    message_id: u32,
    mut on_activate: impl FnMut() + 'static,
    mut on_posted_close: impl FnMut(isize) + 'static,
) {
    builder.with_msg_hook(move |raw| {
        // SAFETY: tao calls this hook with a pointer to the stack MSG it is
        // about to dispatch. That pointer is valid only for the duration of
        // this call, and it is never stored or returned, so reading it here
        // through is_message is sound.
        if unsafe { is_message(raw, message_id) } {
            on_activate();
            return true;
        }
        // SAFETY: the same pointer, under the same contract as above.
        if let Some(message) = unsafe { raw.cast::<MSG>().as_ref() }
            && message.message == WM_CLOSE
        {
            // Closing tao's hidden window destroys it, and tao's loop runs through it, so Banana stops answering and
            // can't end. Nobody means to close it, but while Banana's window is minimized the hidden one is the
            // first visible window, which .NET's CloseMainWindow and taskkill without /F close instead.
            if is_loop_window(message.hwnd) {
                return true;
            }
            on_posted_close(message.hwnd.0 as isize);
        }
        false
    });
}

/// The class of the hidden window tao creates on the event loop's thread. tao 0.38 names it in
/// `platform_impl/windows/event_loop.rs`; a test fails if a tao update renames it.
#[cfg(windows)]
pub(crate) const LOOP_WINDOW_CLASS: &str = "Tao Thread Event Target";

/// Whether `window` is tao's hidden event loop window.
#[cfg(windows)]
#[allow(unsafe_code)]
pub(crate) fn is_loop_window(window: HWND) -> bool {
    let mut name = [0u16; 64];
    // SAFETY: `name` is a live, writable buffer and GetClassNameW writes at most its length, NUL included. A window
    // that is gone gives 0, which matches nothing.
    let written = unsafe { GetClassNameW(window, &mut name) };
    let written = usize::try_from(written).unwrap_or(0);
    written > 0 && String::from_utf16_lossy(&name[..written]) == LOOP_WINDOW_CLASS
}

/// Every window of the current thread whose class is tao's hidden loop window.
#[cfg(windows)]
#[allow(unsafe_code)]
pub(crate) fn loop_windows() -> Vec<HWND> {
    extern "system" fn collect(window: HWND, found: LPARAM) -> BOOL {
        if is_loop_window(window) {
            // SAFETY: `found` is the address of the Vec below, alive and not otherwise borrowed during the call.
            unsafe { &mut *(found.0 as *mut Vec<HWND>) }.push(window);
        }
        true.into()
    }
    let mut found: Vec<HWND> = Vec::new();
    // SAFETY: the callback only runs during this call, and the pointer it gets is to `found`, which outlives it.
    let _ = unsafe {
        EnumThreadWindows(
            GetCurrentThreadId(),
            Some(collect),
            LPARAM(std::ptr::from_mut(&mut found) as isize),
        )
    };
    found
}

/// Keeps tao's hidden loop window from being closed while Windows runs a loop of its own, as it does while the
/// window is dragged or resized or a menu is open. Then a close goes straight to the window and never passes the
/// hook of [`install_activation_hook`]. Call it on the event loop's thread after the loop is built. False when the
/// window was not found or the guard could not be put on it.
#[cfg(windows)]
#[allow(unsafe_code)]
pub fn guard_loop_window() -> bool {
    let windows = loop_windows();
    !windows.is_empty()
        && windows.into_iter().all(|window| {
            // SAFETY: the window belongs to this thread, and the procedure keeps no data, so nothing outlives it.
            unsafe { SetWindowSubclass(window, Some(loop_window_proc), LOOP_GUARD_ID, 0) }.as_bool()
        })
}

/// Non-Windows stub: there is no hidden loop window to guard.
#[cfg(not(windows))]
pub fn guard_loop_window() -> bool {
    true
}

#[cfg(windows)]
const LOOP_GUARD_ID: usize = 0x6c6f_6f70;

#[cfg(windows)]
#[allow(unsafe_code)]
unsafe extern "system" fn loop_window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if message == WM_CLOSE {
        return LRESULT(0);
    }
    if message == WM_NCDESTROY {
        // SAFETY: same window, procedure and id as installed; the window is going, so the guard goes with it.
        let _ = unsafe { RemoveWindowSubclass(window, Some(loop_window_proc), LOOP_GUARD_ID) };
    }
    // SAFETY: forward the original message in the active subclass chain.
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}

#[cfg(windows)]
struct ResumeCallback(Box<dyn Fn()>);

/// Runs on the window's thread when Windows resumes. The callback belongs to the window.
#[cfg(windows)]
#[allow(unsafe_code)]
pub fn watch_resume(window: &tao::window::Window, resumed: impl Fn() + 'static) -> bool {
    use tao::platform::windows::WindowExtWindows as _;

    let callback = std::rc::Rc::new(ResumeCallback(Box::new(resumed)));
    let id = std::rc::Rc::into_raw(callback) as usize;
    let hwnd = HWND(window.hwnd() as *mut std::ffi::c_void);
    // SAFETY: the window belongs to this thread. The subclass owns this reference until removal.
    if unsafe { SetWindowSubclass(hwnd, Some(resume_window_proc), id, id) }.as_bool() {
        true
    } else {
        // SAFETY: installation failed and the pointer belongs to this call.
        unsafe { drop(std::rc::Rc::from_raw(id as *const ResumeCallback)) };
        false
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
unsafe extern "system" fn resume_window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    let callback = data as *const ResumeCallback;
    if message == WM_POWERBROADCAST && wparam.0 == PBT_APMRESUMEAUTOMATIC as usize {
        // SAFETY: the subclass owns a live reference. Keep it through any nested dispatch.
        let callback = unsafe {
            std::rc::Rc::increment_strong_count(callback);
            std::rc::Rc::from_raw(callback)
        };
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (callback.0)()));
    }
    if message == WM_NCDESTROY {
        // SAFETY: this is the installed procedure and id. A successful removal returns ownership.
        if unsafe { RemoveWindowSubclass(window, Some(resume_window_proc), id) }.as_bool() {
            // SAFETY: the procedure will no longer receive messages with this reference.
            unsafe { drop(std::rc::Rc::from_raw(callback)) };
        }
    }
    // SAFETY: the message is forwarded unchanged down the active subclass chain.
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}

/// Non-Windows stub: tao message hooks are a Windows feature, so this does
/// nothing. The generic builder parameter keeps the stub free of tao's
/// Linux dependencies while still accepting any builder expression.
#[cfg(not(windows))]
pub fn install_activation_hook<B>(
    builder: &mut B,
    message_id: u32,
    on_activate: impl FnMut() + 'static,
    on_posted_close: impl FnMut(isize) + 'static,
) {
    let _ = (builder, message_id, on_activate, on_posted_close);
}
