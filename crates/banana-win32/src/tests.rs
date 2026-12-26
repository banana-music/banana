//! Windows-only tests for the native helpers.

use std::cell::Cell;
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::{Mutex, MutexGuard};

use banana_os::InstanceOutcome;
use tao::event::Event;
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::platform::run_return::EventLoopExtRunReturn;
use tao::platform::windows::EventLoopBuilderExtWindows;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    IsWindow, MSG, PostMessageW, PostThreadMessageW, SendMessageW, WM_CLOSE, WM_QUIT,
};

use crate::activation::{LOOP_WINDOW_CLASS, loop_windows};
use crate::{
    Win32InstanceGuard, activate_message_id, guard_loop_window, install_activation_hook,
    is_message, is_message_id, is_message_ref,
};

/// Serializes guard tests because the named mutexes are process-wide.
static GUARD_TEST_LOCK: Mutex<()> = Mutex::new(());

fn guard_lock() -> MutexGuard<'static, ()> {
    GUARD_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Unique per test and per process, so the named mutex only sees guards created
/// by that test. The guard tests call `acquire_with` with a local counter, so
/// they never run `forward_activate`, never search for or post to any window,
/// and cannot affect a real Banana process.
fn unique_app_id(label: &str) -> String {
    format!("w3b-{label}-{}", std::process::id())
}

#[test]
fn guard_lifecycle_primary_forwarded_then_primary_after_drop() {
    let _lock = guard_lock();
    let app_id = unique_app_id("lifecycle");

    let mut first = Win32InstanceGuard::new();
    let mut first_forwards = 0u32;
    assert_eq!(
        first.acquire_with(&app_id, || first_forwards += 1),
        Ok(InstanceOutcome::Primary)
    );
    assert_eq!(first_forwards, 0, "the primary must not forward");

    let mut second = Win32InstanceGuard::new();
    let mut second_forwards = 0u32;
    assert_eq!(
        second.acquire_with(&app_id, || second_forwards += 1),
        Ok(InstanceOutcome::ForwardedToPrimary)
    );
    assert_eq!(second_forwards, 1, "a duplicate must forward exactly once");
    drop(second);

    drop(first);
    let mut third = Win32InstanceGuard::new();
    let mut third_forwards = 0u32;
    assert_eq!(
        third.acquire_with(&app_id, || third_forwards += 1),
        Ok(InstanceOutcome::Primary)
    );
    assert_eq!(third_forwards, 0, "a released mutex must not forward");
}

#[test]
fn an_instance_started_while_the_primary_ends_waits_and_takes_over() {
    let _lock = guard_lock();
    let app_id = unique_app_id("ending");

    let mut first = Win32InstanceGuard::new();
    assert_eq!(
        first.acquire_with(&app_id, || {}),
        Ok(InstanceOutcome::Primary)
    );
    first.ending(&app_id);
    let started = std::time::Instant::now();
    let next = {
        let app_id = app_id.clone();
        std::thread::spawn(move || {
            let mut forwards = 0u32;
            let outcome = Win32InstanceGuard::new().acquire_with(&app_id, || forwards += 1);
            (outcome, forwards, started.elapsed())
        })
    };
    std::thread::sleep(std::time::Duration::from_millis(200));
    drop(first);
    let (outcome, forwards, waited) = next.join().unwrap();
    assert_eq!(outcome, Ok(InstanceOutcome::Primary));
    assert_eq!(forwards, 0, "no window is left to wake");
    assert!(waited >= std::time::Duration::from_millis(200));

    // The mark goes with the primary that set it.
    let mut second = Win32InstanceGuard::new();
    assert_eq!(
        second.acquire_with(&app_id, || {}),
        Ok(InstanceOutcome::Primary)
    );
    let mut forwards = 0u32;
    assert_eq!(
        Win32InstanceGuard::new().acquire_with(&app_id, || forwards += 1),
        Ok(InstanceOutcome::ForwardedToPrimary)
    );
    assert_eq!(forwards, 1);
}

#[test]
fn guard_reacquire_releases_previous_handle() {
    let _lock = guard_lock();
    let app_id = unique_app_id("reacquire");

    let mut guard = Win32InstanceGuard::new();
    let mut guard_forwards = 0u32;
    assert_eq!(
        guard.acquire_with(&app_id, || guard_forwards += 1),
        Ok(InstanceOutcome::Primary)
    );
    assert_eq!(
        guard.acquire_with(&app_id, || guard_forwards += 1),
        Ok(InstanceOutcome::Primary)
    );
    assert_eq!(guard_forwards, 0, "the owner re-acquiring must not forward");

    let mut other = Win32InstanceGuard::new();
    let mut other_forwards = 0u32;
    assert_eq!(
        other.acquire_with(&app_id, || other_forwards += 1),
        Ok(InstanceOutcome::ForwardedToPrimary)
    );
    assert_eq!(other_forwards, 1, "a duplicate must forward exactly once");
    drop(other);

    drop(guard);
    let mut after_drop = Win32InstanceGuard::new();
    let mut after_forwards = 0u32;
    assert_eq!(
        after_drop.acquire_with(&app_id, || after_forwards += 1),
        Ok(InstanceOutcome::Primary)
    );
    assert_eq!(after_forwards, 0, "a released mutex must not forward");
}

#[test]
fn activate_message_id_is_nonzero_stable_and_registered() {
    let first = activate_message_id();
    let second = activate_message_id();
    assert_ne!(first, 0, "RegisterWindowMessageW did not return an id");
    assert_eq!(first, second);
    assert!(
        (0xC000..=0xFFFF).contains(&first),
        "registered message id {first:#06X} is outside 0xC000..=0xFFFF"
    );
}

#[test]
#[allow(unsafe_code)]
fn is_message_matches_registered_id_only() {
    let id = activate_message_id();
    assert_ne!(id, 0, "RegisterWindowMessageW did not return an id");
    let other_id = if id == u32::MAX { id - 1 } else { id + 1 };

    let matching = MSG {
        message: id,
        ..MSG::default()
    };
    let other = MSG {
        message: other_id,
        ..MSG::default()
    };
    let zero = MSG::default();

    assert!(is_message_id(id, id));
    assert!(!is_message_id(other_id, id));
    assert!(!is_message_id(0, 0));
    assert!(!is_message_id(id, 0));

    assert!(is_message_ref(&matching, id));
    assert!(!is_message_ref(&other, id));
    assert!(!is_message_ref(&zero, 0));
    assert!(!is_message_ref(&zero, id));

    let matching_ptr = std::ptr::from_ref(&matching).cast::<c_void>();
    let other_ptr = std::ptr::from_ref(&other).cast::<c_void>();
    let null_ptr = std::ptr::null::<c_void>();

    // SAFETY: `matching_ptr` comes from a live, initialized `MSG` local that
    // outlives the call and is only read as one `MSG`.
    assert!(unsafe { is_message(matching_ptr, id) });
    // SAFETY: `other_ptr` comes from a live, initialized `MSG` local that
    // outlives the call and is only read as one `MSG`.
    assert!(!unsafe { is_message(other_ptr, id) });
    // SAFETY: a null pointer is explicitly allowed and never dereferenced.
    assert!(!unsafe { is_message(null_ptr, id) });
    // SAFETY: `matching_ptr` comes from a live, initialized `MSG` local; id 0
    // is a valid argument and must never match.
    assert!(!unsafe { is_message(matching_ptr, 0) });
}

#[test]
fn activation_hook_installs_on_tao_builder_without_running_event_loop() {
    let id = activate_message_id();
    assert_ne!(id, 0, "RegisterWindowMessageW did not return an id");

    let activations = Rc::new(Cell::new(0_u32));
    let hook_activations = Rc::clone(&activations);
    let mut builder = EventLoopBuilder::<()>::with_user_event();
    install_activation_hook(
        &mut builder,
        id,
        move || {
            hook_activations.set(hook_activations.get() + 1);
        },
        |_| {},
    );

    assert_eq!(
        activations.get(),
        0,
        "installing the hook must not invoke it"
    );
}

#[test]
#[allow(unsafe_code)]
fn a_close_posted_to_tao_s_hidden_window_leaves_the_loop_working() {
    let closes = Rc::new(Cell::new(0_u32));
    let seen = Rc::clone(&closes);
    let mut builder = EventLoopBuilder::<()>::with_user_event();
    builder.with_any_thread(true);
    install_activation_hook(
        &mut builder,
        activate_message_id(),
        || {},
        move |_| {
            seen.set(seen.get() + 1);
        },
    );
    let mut event_loop = builder.build();
    let helpers = loop_windows();
    assert_eq!(
        helpers.len(),
        1,
        "tao's hidden window not found as {LOOP_WINDOW_CLASS:?}"
    );
    let helper = helpers[0];

    // As .NET's CloseMainWindow or taskkill without /F does. The event after it goes through the same window.
    // SAFETY: plain message post to a window of this thread; no pointers are passed.
    unsafe { PostMessageW(Some(helper), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
    event_loop.create_proxy().send_event(()).unwrap();

    // Without the guard the loop would wait forever; this ends it after a while so the test fails instead.
    // SAFETY: no arguments; it only reads the calling thread's id.
    let thread = unsafe { GetCurrentThreadId() };
    let (done, finished) = std::sync::mpsc::channel::<()>();
    let watchdog = std::thread::spawn(move || {
        if finished
            .recv_timeout(std::time::Duration::from_secs(10))
            .is_err()
        {
            // SAFETY: plain thread message with no pointers; the test thread still runs its loop here.
            let _ = unsafe { PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
        }
    });
    let mut got_event = false;
    event_loop.run_return(|event, _, control_flow| {
        if let Event::UserEvent(()) = event {
            got_event = true;
            *control_flow = ControlFlow::Exit;
        }
    });
    let _ = done.send(());
    watchdog.join().unwrap();

    assert!(got_event, "the event after the close never arrived");
    // SAFETY: IsWindow only reads the handle and accepts any value.
    let still_there = unsafe { IsWindow(Some(helper)) }.as_bool();
    assert!(still_there, "the hidden window was closed");
    assert_eq!(
        closes.get(),
        0,
        "a close of the hidden window is not a close of Banana"
    );
}

#[test]
#[allow(unsafe_code)]
fn a_close_sent_straight_to_tao_s_hidden_window_leaves_it_in_place() {
    let mut builder = EventLoopBuilder::<()>::with_user_event();
    builder.with_any_thread(true);
    let _event_loop = builder.build();
    let helpers = loop_windows();
    assert_eq!(
        helpers.len(),
        1,
        "tao's hidden window not found as {LOOP_WINDOW_CLASS:?}"
    );
    assert!(
        guard_loop_window(),
        "the guard was not put on the hidden window"
    );

    // As while Windows runs its own loop (a drag or an open menu): the close reaches the window without the hook.
    // SAFETY: plain message to a window of this thread; no pointers are passed.
    let _ = unsafe { SendMessageW(helpers[0], WM_CLOSE, Some(WPARAM(0)), Some(LPARAM(0))) };
    // SAFETY: IsWindow only reads the handle and accepts any value.
    let still_there = unsafe { IsWindow(Some(helpers[0])) }.as_bool();
    assert!(still_there, "the hidden window was closed");
}
