//! Non-Windows placeholder for the single-instance guard.

use banana_os::{InstanceGuard, InstanceOutcome, OsError};

/// Non-Windows placeholder that always reports the platform as unavailable.
///
/// Single-instance takeover uses the Win32 named mutex and window messages, so
/// it exists only on Windows. Keeping this stub lets the crate build elsewhere.
#[derive(Debug, Default)]
pub struct Win32InstanceGuard;

impl Win32InstanceGuard {
    /// Creates a guard that owns no mutex.
    pub fn new() -> Self {
        Self
    }

    /// Nothing to mark: no instance is ever primary here.
    pub fn ending(&mut self, _app_id: &str) {}
}

impl InstanceGuard for Win32InstanceGuard {
    fn acquire(&mut self, _app_id: &str) -> Result<InstanceOutcome, OsError> {
        Err(OsError::Unavailable)
    }
}
