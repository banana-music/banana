//! banana-apple: the host side of the Apple Music helper (`apps/apple-player`).
//!
//! The helper is a castLabs Electron process that runs Apple's MusicKit JS. This crate spawns and supervises it, speaks its
//! NDJSON protocol with typed, strictly validated messages, and fetches album art for it. It is **dormant**: no other crate
//! uses it, and [`APPLE_HOST_ENABLED`] stays `false` until a later change connects it to the player and the UI.
//!
//! * [`protocol`]: commands and events (`apps/apple-player/PROTOCOL.md`), unknown fields rejected.
//! * [`framing`]: line reader with a hard cap, blank-line skipping and an event rate limiter.
//! * [`machine`]: the pure session state machine (ready wait, configure once, crash and restart contract, token renewal).
//! * [`process`]: spawn hygiene (absolute paths, environment allowlist, job object) and the pipes.
//! * [`supervisor`]: the thread that drives the machine, the process and the token source.
//! * [`art`]: artwork download, validation and the in-memory store for the `/art/<hex>` route.
//! * [`motion`]: the download of an artist page's motion header clip.

pub mod art;
pub mod framing;
pub mod machine;
pub mod motion;
pub mod process;
pub mod protocol;
pub mod supervisor;

/// Master gate. While `false` nothing in Banana starts the helper, and `tests::dormant` checks that no other crate or UI file
/// refers to this crate. Flip it together with that test, in the change that wires Apple Music into the player.
pub const APPLE_HOST_ENABLED: bool = false;

#[cfg(test)]
mod tests;
