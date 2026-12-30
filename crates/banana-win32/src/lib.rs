//! banana-win32: the native Windows message box, the single-instance guard,
//! the activation message helpers used by the Banana desktop shell, opening a
//! web link in the default browser, the
//! kill-on-close job object that keeps a helper process from outliving Banana, the spawn that puts the helper in that job
//! from its first instruction, one generic Credential Manager entry per name for local secrets, and a recursive folder-change watch
//! that is polled, never waited on, the names of the helpers in the Volume mixer, and the hook for WebView2's report of a failed process.
//! On a Mac it also gives the icon in the Dock its menu, through the Objective-C runtime.
//!
//! This crate is the only workspace member allowed to call Win32 functions
//! directly. Every `unsafe` block sits behind a function-level
//! `#[allow(unsafe_code)]` and a `// SAFETY:` comment naming its invariant.

mod activation;
#[cfg(windows)]
pub mod audio_sessions;
mod browser;
#[cfg(windows)]
pub mod code_signature;
#[cfg(not(windows))]
#[path = "code_signature_stub.rs"]
pub mod code_signature;
#[cfg(all(test, windows))]
mod code_signature_tests;
#[cfg(windows)]
mod credential;
#[cfg(windows)]
pub use credential::playlist_genre_key;
#[cfg(not(windows))]
#[path = "credential_stub.rs"]
mod credential;
#[cfg(all(test, windows))]
mod credential_tests;
#[cfg(windows)]
pub mod directory_changes;
#[cfg(target_os = "macos")]
pub mod dock_menu;
#[cfg(windows)]
pub mod exclusive_audio;
#[cfg(windows)]
mod instance;
#[cfg(not(windows))]
#[path = "instance_stub.rs"]
mod instance;
#[cfg(windows)]
mod job;
#[cfg(target_os = "macos")]
#[path = "job_mac.rs"]
mod job;
#[cfg(not(any(windows, target_os = "macos")))]
#[path = "job_stub.rs"]
mod job;
#[cfg(windows)]
pub mod link;
mod message_box;
#[cfg(windows)]
pub mod sandbox;
#[cfg(all(test, windows))]
mod sandbox_tests;
#[cfg(windows)]
mod small_picture;
#[cfg(target_os = "macos")]
#[path = "small_picture_mac.rs"]
mod small_picture;
#[cfg(not(any(windows, target_os = "macos")))]
#[path = "small_picture_stub.rs"]
mod small_picture;
#[cfg(windows)]
mod spawn;
#[cfg(target_os = "macos")]
#[path = "spawn_mac.rs"]
mod spawn;
#[cfg(not(any(windows, target_os = "macos")))]
#[path = "spawn_stub.rs"]
mod spawn;
#[cfg(windows)]
mod startup;
#[cfg(not(windows))]
#[path = "startup_stub.rs"]
mod startup;
#[cfg(windows)]
pub mod taskbar;
#[cfg(windows)]
pub mod webview_audio;
#[cfg(windows)]
pub mod webview_failure;
#[cfg(windows)]
pub mod window_chrome;
#[cfg(windows)]
pub mod work_area;

#[cfg(all(test, target_os = "macos"))]
mod job_mac_tests;
#[cfg(all(test, windows))]
mod job_tests;
#[cfg(all(test, windows))]
mod spawn_tests;
#[cfg(all(test, windows))]
mod startup_tests;
#[cfg(all(test, windows))]
mod tests;

#[cfg(windows)]
pub use activation::is_message_ref;
pub use activation::{
    activate_message_id, guard_loop_window, install_activation_hook, is_message, is_message_id,
};
pub use browser::{open_folder, open_https_url};
pub use credential::{
    MAX_CREDENTIAL_BYTES, MAX_TARGET_CHARS, delete_generic_credential, random_bytes,
    read_generic_credential, write_generic_credential,
};
pub use instance::Win32InstanceGuard;
pub use job::KillOnCloseJob;
pub use message_box::{ask_box, message_box};
pub use small_picture::small_jpeg;
#[cfg(windows)]
pub use spawn::spawn_sandboxed_in_job;
pub use spawn::{
    ChildProcess, SpawnGuard, SpawnRequest, SpawnedProcess, spawn_guard, spawn_in_job,
};
pub use startup::{RUN_KEY, delete_empty_key, delete_run_value, read_run_value, write_run_value};
