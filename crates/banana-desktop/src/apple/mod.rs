//! Dormant desktop-side setup for the Apple Music helper.

/// Which cover belongs to which Apple item.
pub(crate) mod art_registry;
/// Catalog reads through the helper. Nothing outside tests uses it while the gates are off.
pub mod catalog;
pub(crate) mod engine;
pub(crate) mod locate;
/// The developer token store. Public for the `banana-musickit-token` importer; nothing else uses it while the gates are off.
pub mod token;
pub(crate) mod wiring;
pub(crate) mod worker;

#[cfg(test)]
mod catalog_tests;
#[cfg(test)]
mod token_tests;
