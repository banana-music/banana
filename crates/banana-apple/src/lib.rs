//! banana-apple: the host side of the Apple Music helper (`apps/apple-player`).
//!
//! The helper is a castLabs Electron process that runs Apple's MusicKit JS. This crate spawns and supervises it, speaks its
//! NDJSON protocol with typed, strictly validated messages, and fetches album art for it. The desktop's Apple module connects
//! it to the player and the UI.
//!
//! * [`protocol`]: commands and events (`apps/apple-player/PROTOCOL.md`), unknown fields rejected.
//! * [`framing`]: line reader with a hard cap, blank-line skipping and an event rate limiter.
//! * [`machine`]: the pure session state machine (ready wait, configure once, crash and restart contract, token renewal).
//! * [`integrity`]: the check of the packaged helper's files before every start.
//! * [`process`]: spawn hygiene (absolute paths, environment allowlist, job object) and the pipes.
//! * [`supervisor`]: the thread that drives the machine, the process and the token source.
//! * [`art`]: artwork download, validation and the in-memory store for the `/art/<hex>` route.
//! * [`motion`]: the download of an artist page's motion header clip.

pub mod art;
pub mod framing;
pub mod integrity;
pub mod machine;
pub mod motion;
pub mod process;
pub mod protocol;
pub mod supervisor;

/// Master gate. When on, Banana may start the helper once it is located. The Apple tests keep every reference to this crate
/// inside the desktop's Apple module.
pub const APPLE_HOST_ENABLED: bool = true;

#[cfg(test)]
mod tests;
