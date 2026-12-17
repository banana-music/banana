//! Dormant desktop-side setup for the Apple Music helper.

pub(crate) mod locate;
/// The developer token store. Public for the `banana-musickit-token` importer; nothing else uses it while the gates are off.
pub mod token;

#[cfg(test)]
mod token_tests;
