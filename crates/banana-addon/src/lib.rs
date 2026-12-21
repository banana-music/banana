//! banana-addon: the provider-neutral add-on interface. Optional providers that Banana does not ship (each in its own
//! repo) are installed by the user as a folder under `%LOCALAPPDATA%\Banana\addons\<id>\`. This crate holds everything
//! about them that needs no Windows call: the manifest and its checks, finding add-ons on disk, which ones the user
//! turned on (with the executable's pinned hash), the stdio protocol, and how an add-on's tracks become Banana tracks.
//!
//! It never starts a process. `banana-desktop` does that, inside an AppContainer from `banana-win32`. The page never
//! sees an add-on's own data: only [`AddonView`] and tracks built and cleaned here. See `docs/addons.md`.

mod discover;
mod manifest;
mod protocol;
mod store;
mod track;

#[cfg(test)]
mod tests;

pub use discover::{
    Discovered, MAX_ADDONS, MAX_EXECUTABLE_BYTES, Problem, discover, executable_path, hash_file,
};
pub use manifest::{
    Capability, Kind, MANIFEST_FILE, MAX_MANIFEST_BYTES, Manifest, ManifestError, Provider, SCHEMA,
    is_addon_id, is_source, parse_manifest,
};
pub use protocol::{
    AccountAction, AccountNeed, AddonMessage, ErrorCode, FrameError, FrameReader, HostMessage,
    MAX_FROM_ADDON, MAX_IN_FLIGHT, MAX_QUERY_BYTES, MAX_TO_ADDON, MAX_TRACKS, PROTOCOL,
    encode_frame, write_message,
};
pub use store::{
    AddonState, AddonView, Check, ENABLED_FILE, Enabled, MAX_ENABLED_BYTES, Removed, view,
};
pub use track::{AddonTrack, to_track_meta};
