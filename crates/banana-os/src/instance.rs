//! Single-instance guard contract and an in-process mock.

use crate::OsError;
use std::collections::BTreeSet;
use std::sync::{LazyLock, Mutex};

/// Whether this process became the primary instance or handed off to it.
#[derive(Debug, PartialEq, Eq)]
pub enum InstanceOutcome {
    Primary,
    ForwardedToPrimary,
}

/// Single-instance boundary.
pub trait InstanceGuard {
    /// Second instance: sends Activate to the primary over the private pipe and exits.
    fn acquire(&mut self, app_id: &str) -> Result<InstanceOutcome, OsError>;
}

/// Process-wide registry shared by every mock guard, so a second guard in the
/// same test process sees the first one as primary.
static RUNNING: LazyLock<Mutex<BTreeSet<String>>> = LazyLock::new(|| Mutex::new(BTreeSet::new()));

/// Test double backed by the shared in-process registry.
#[derive(Debug, Default)]
pub struct MockInstanceGuard;

impl InstanceGuard for MockInstanceGuard {
    fn acquire(&mut self, app_id: &str) -> Result<InstanceOutcome, OsError> {
        let mut running = RUNNING.lock().map_err(|_| OsError::Unavailable)?;
        if running.contains(app_id) {
            Ok(InstanceOutcome::ForwardedToPrimary)
        } else {
            running.insert(app_id.to_owned());
            Ok(InstanceOutcome::Primary)
        }
    }
}
