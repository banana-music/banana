//! banana-addon: the provider-neutral add-on interface. Optional providers that Banana does not ship (each in its own
//! repo) are installed by the user as a folder under `%LOCALAPPDATA%\Banana\addons\<id>\`. This crate holds everything
//! about them that needs no Windows call: the manifest and its checks, finding add-ons on disk, which ones the user
//! turned on (with the executable's pinned hash), the stdio protocol, how an add-on's tracks become Banana tracks, and
//! the official add-ons Banana can install with the checks on their signed releases.
//!
//! It never starts a process. `banana-desktop` does that, inside an AppContainer from `banana-win32`. The page never
//! sees an add-on's own data: only [`AddonView`] and tracks built and cleaned here. See `docs/addons.md`.

mod browse;
mod catalog;
mod discover;
mod manifest;
mod protocol;
mod store;
mod track;

#[cfg(test)]
mod catalog_tests;
#[cfg(test)]
mod tests;

pub use browse::{
    AddonArtist, AddonCollection, AddonCollectionSummary, AddonCredit, BrowseKind, CollectionKind,
    MAX_APPEARS_ON, MAX_COLLECTIONS, MAX_CREDITS, MAX_CURSOR_BYTES, MAX_REF_BYTES,
    ProviderArtistView, ProviderCollectionSummaryView, ProviderCollectionView, ProviderCredit,
    browse_ref, canonical_soundcloud_set, canonical_soundcloud_user, is_browse_ref, is_cursor,
    to_artist_view, to_collection_summary_view, to_collection_view, to_credits,
};
pub use catalog::{
    CATALOG, INDEX_ASSET, IndexError, MAX_INDEX_BYTES, MAX_PACKAGE_BYTES, MAX_PACKAGE_FILE_BYTES,
    MAX_PACKAGE_FILES, Official, PUBLIC_KEY, PackageFile, PackageIndex, SIGNATURE_ASSET,
    SIGNATURE_BYTES, SignatureCheck, asset_url, is_download_url, is_later_version, is_signed,
    latest_release_tag, latest_release_url, official, open_index,
};
pub use discover::{
    Discovered, MAX_ADDONS, MAX_EXECUTABLE_BYTES, Problem, discover, executable_path,
    folder_digest, hash_file, package_digest,
};
pub use manifest::{
    Capability, Kind, MANIFEST_FILE, MAX_MANIFEST_BYTES, Manifest, ManifestError, Provider, SCHEMA,
    is_addon_id, is_source, parse_manifest,
};
pub use protocol::{
    AccountAction, AccountNeed, AccountToken, AddonHomeRow, AddonMessage, ErrorCode, FEATURES,
    FEATURES_ENV, FailReason, FrameError, FrameReader, HomeShelf, HostMessage, LibraryList,
    MAX_ACCOUNT_TOKEN_BYTES, MAX_AUTH_URL_BYTES, MAX_FROM_ADDON, MAX_HOME_PICKS, MAX_HOME_ROWS,
    MAX_IN_FLIGHT, MAX_QUERY_BYTES, MAX_SEARCH_ARTISTS, MAX_SEARCH_COLLECTIONS, MAX_TO_ADDON,
    MAX_TRACKS, MAX_USER_CODE_CHARS, OutputDevice, PROTOCOL, PlaybackState, encode_frame,
    is_account_token, is_sign_in_url, version_at_least, write_message,
};
pub use store::{
    AccountState, AccountView, AddonState, AddonView, Check, ENABLED_FILE, Enabled,
    MAX_ENABLED_BYTES, Release, Removed, catalog_view, view,
};
pub use track::{AddonTrack, ProviderDate, to_date, to_track_meta};
