//! banana-win32: the native Windows message box, the single-instance guard,
//! the activation message helpers used by the Banana desktop shell, and the
//! kill-on-close job object that keeps a helper process from outliving Banana, the spawn that puts the helper in that job
//! from its first instruction, one generic Credential Manager entry per name for local secrets, and a recursive folder-change watch
//! that is polled, never waited on.
//!
//! This crate is the only workspace member allowed to call Win32 functions
//! directly. Every `unsafe` block sits behind a function-level
//! `#[allow(unsafe_code)]` and a `// SAFETY:` comment naming its invariant.

mod activation;
#[cfg(windows)]
mod callback;
#[cfg(not(windows))]
#[path = "callback_stub.rs"]
mod callback;
#[cfg(all(test, windows))]
mod callback_tests;
#[cfg(windows)]
mod credential;
#[cfg(not(windows))]
#[path = "credential_stub.rs"]
mod credential;
#[cfg(all(test, windows))]
mod credential_tests;
#[cfg(windows)]
pub mod directory_changes;
#[cfg(windows)]
pub mod exclusive_audio;
#[cfg(windows)]
mod instance;
#[cfg(not(windows))]
#[path = "instance_stub.rs"]
mod instance;
#[cfg(windows)]
mod job;
#[cfg(not(windows))]
#[path = "job_stub.rs"]
mod job;
mod message_box;
#[cfg(windows)]
mod protocol;
#[cfg(not(windows))]
#[path = "protocol_stub.rs"]
mod protocol;
#[cfg(windows)]
mod spawn;
#[cfg(not(windows))]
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
pub mod window_chrome;
#[cfg(windows)]
pub mod work_area;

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
pub use activation::{activate_message_id, install_activation_hook, is_message, is_message_id};
pub use callback::{
    CallbackListener, MAX_CALLBACK_BYTES, SOUNDCLOUD_CALLBACK_PREFIX, extract_callback_arg,
    is_soundcloud_callback, send_callback_to_primary,
};
pub use credential::{
    MAX_CREDENTIAL_BYTES, MAX_TARGET_CHARS, delete_generic_credential, read_generic_credential,
    write_generic_credential,
};
pub use instance::Win32InstanceGuard;
pub use job::KillOnCloseJob;
pub use message_box::message_box;
pub use protocol::{BANANA_PROTOCOL_KEY, read_url_protocol_command, register_url_protocol};
pub use spawn::{
    ChildProcess, SpawnGuard, SpawnRequest, SpawnedProcess, spawn_guard, spawn_in_job,
};
pub use startup::{RUN_KEY, delete_empty_key, delete_run_value, read_run_value, write_run_value};
