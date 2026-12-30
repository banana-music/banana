//! The official add-ons Banana can install, and the checks on what their releases carry.
//!
//! Each release holds a file list (`banana-addon.json`), an Ed25519 signature over its exact bytes, and every listed
//! file as its own asset. An add-on that also runs on a Mac has a second list, with a signature of its own, for the Mac's
//! files (`banana-addon-macos.json`). There is no archive to unpack: Banana writes only the files the signed list names,
//! each with the size and SHA-256 it names. This module is data and parsing only; fetching and writing is the desktop's
//! job.

use crate::manifest::{MANIFEST_FILE, is_version};
use crate::protocol::version_at_least;
use serde::Deserialize;
use std::{collections::BTreeSet, path::PathBuf};
use webpki::aws_lc_rs::ED25519;

/// One add-on Banana lists. The page names it by `id`; the repository is never taken from the page or the network.
#[derive(Debug, PartialEq, Eq)]
pub struct Official {
    pub id: &'static str,
    /// `owner/name` on GitHub.
    pub repo: &'static str,
    /// Shown on the card before install. After install the manifest's own text is shown.
    pub name: &'static str,
    pub source: &'static str,
    pub disclaimer: &'static str,
    /// The oldest release Banana may freshly install, as dotted numbers. A signed release below this, even one served
    /// as the newest, is refused. An add-on already on disk keeps working, and can update to an allowed release.
    pub min_version: &'static str,
}

impl Official {
    /// True when `version` is at or above this add-on's lowest allowed version. A suffix after `-` or `+` is ignored;
    /// a version that is not dotted numbers is not allowed.
    pub fn allows_install(&self, version: &str) -> bool {
        version_at_least(version, self.min_version)
    }
}

pub const CATALOG: &[Official] = &[
    Official {
        id: "soundcloud-web",
        repo: "banana-music/banana-soundcloud",
        name: "SoundCloud (unofficial)",
        source: "soundcloud",
        disclaimer: "Unofficial. Use at your own risk.",
        // 0.2.0 is the newest public release (2026-12-21). Older releases such as 0.1.1 are not installed again.
        min_version: "0.2.0",
    },
    Official {
        id: "spotify-librespot",
        repo: "banana-music/banana-spotify",
        name: "Spotify (unofficial)",
        source: "spotify",
        disclaimer: "Unofficial. Needs Premium. Use at your own risk.",
        // 0.1.0 is the first public release (2026-12-23).
        min_version: "0.1.0",
    },
    Official {
        id: "lastfm",
        repo: "banana-music/banana-lastfm",
        name: "Last.fm",
        source: "lastfm",
        disclaimer: "Sends the Apple Music and Spotify songs you play to Last.fm.",
        min_version: "0.1.0",
    },
];

/// The official add-on with `id`, if Banana lists one.
pub fn official(id: &str) -> Option<&'static Official> {
    CATALOG.iter().find(|one| one.id == id)
}

/// The Ed25519 public key every official release is signed with. Changing it needs a new Banana release.
pub const PUBLIC_KEY: [u8; 32] = [
    0x81, 0x1d, 0x69, 0x97, 0x72, 0x08, 0x63, 0x08, 0xae, 0xbe, 0x7b, 0x2c, 0x09, 0x47, 0x7c, 0x92,
    0x93, 0x20, 0xb0, 0x61, 0xdb, 0xf4, 0x06, 0x76, 0x3c, 0xef, 0x61, 0xf9, 0x0c, 0xc6, 0x06, 0x42,
];

/// The release asset that lists the files for this system. One system never asks for the other's.
pub const INDEX_ASSET: &str = list_assets(cfg!(target_os = "macos"))[0];
/// The release asset with the signature over [`INDEX_ASSET`].
pub const SIGNATURE_ASSET: &str = list_assets(cfg!(target_os = "macos"))[1];
pub const SIGNATURE_BYTES: usize = 64;
pub const MAX_INDEX_BYTES: usize = 64 * 1024;
pub const MAX_PACKAGE_FILES: usize = 32;
pub const MAX_PACKAGE_FILE_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_PACKAGE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_ASSET_NAME_BYTES: usize = 100;
const MAX_TAG_BYTES: usize = 40;
pub(crate) const MAX_PATH_BYTES: usize = 200;

/// The file list of a release and its signature, as each system's are called.
pub(crate) const fn list_assets(mac: bool) -> [&'static str; 2] {
    if mac {
        ["banana-addon-macos.json", "banana-addon-macos.json.sig"]
    } else {
        ["banana-addon.json", "banana-addon.json.sig"]
    }
}

/// Where GitHub serves a release asset from, directly or after a redirect.
const DOWNLOAD_HOSTS: [&str; 3] = [
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];

/// A release's signed file list, after every check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageIndex {
    pub version: String,
    pub files: Vec<PackageFile>,
}

/// One file of a release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageFile {
    /// The asset's name on the release.
    pub asset: String,
    /// Where it goes inside the add-on folder: normal components only.
    pub path: PathBuf,
    pub size: u64,
    /// Lowercase hex.
    pub sha256: String,
}

/// Why a file list was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndexError {
    /// The signature is not ours over these bytes.
    Signature,
    /// The signature is fine and the list is not.
    Package,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawIndex {
    schema: u32,
    id: String,
    version: String,
    files: Vec<RawFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    asset: String,
    path: String,
    size: u64,
    sha256: String,
}

/// Whether `signature` is a good one over exactly `message`: [`is_signed`] in the app, a stand-in in installer tests.
pub type SignatureCheck = fn(message: &[u8], signature: &[u8]) -> bool;

/// True when `signature` is the add-on key's over exactly `message`. Verification only: nothing here can sign.
pub fn is_signed(message: &[u8], signature: &[u8]) -> bool {
    is_signed_by(&PUBLIC_KEY, message, signature)
}

pub fn is_signed_by(public_key: &[u8], message: &[u8], signature: &[u8]) -> bool {
    ED25519
        .verify_signature(public_key, message, signature)
        .is_ok()
}

/// Checks the signature over the exact `bytes`, then reads them as the file list of add-on `id`. Nothing in the list is
/// looked at before the signature holds.
pub fn open_index(
    signed: SignatureCheck,
    id: &str,
    bytes: &[u8],
    signature: &[u8],
) -> Result<PackageIndex, IndexError> {
    if signature.len() != SIGNATURE_BYTES || !signed(bytes, signature) {
        return Err(IndexError::Signature);
    }
    parse_index(id, bytes).ok_or(IndexError::Package)
}

pub(crate) fn parse_index(id: &str, bytes: &[u8]) -> Option<PackageIndex> {
    if bytes.len() > MAX_INDEX_BYTES {
        return None;
    }
    let raw: RawIndex = serde_json::from_slice(bytes).ok()?;
    // The id is signed with the rest, so one add-on's release cannot be served as another's.
    if raw.schema != 1
        || raw.id != id
        || !is_version(&raw.version)
        || !(1..=MAX_PACKAGE_FILES).contains(&raw.files.len())
    {
        return None;
    }
    let mut assets = BTreeSet::new();
    // Lowercase, since Windows does not tell `A` from `a`.
    let mut paths = BTreeSet::new();
    let mut total = 0u64;
    let mut files = Vec::with_capacity(raw.files.len());
    for file in raw.files {
        total = total.checked_add(file.size)?;
        let ok = is_asset_name(&file.asset)
            // Neither system's list or signature is a file of the add-on.
            && [false, true]
                .into_iter()
                .all(|mac| !list_assets(mac).contains(&file.asset.as_str()))
            && assets.insert(file.asset.clone())
            && file.size <= MAX_PACKAGE_FILE_BYTES
            && total <= MAX_PACKAGE_BYTES
            && is_sha256(&file.sha256)
            && paths.insert(file.path.to_ascii_lowercase());
        if !ok {
            return None;
        }
        files.push(PackageFile {
            path: package_path(&file.path)?,
            asset: file.asset,
            size: file.size,
            sha256: file.sha256,
        });
    }
    // A file cannot also be a folder another file sits in.
    let nested = paths.iter().any(|path| {
        path.match_indices('/')
            .any(|(at, _)| paths.contains(&path[..at]))
    });
    if nested || !paths.contains(MANIFEST_FILE) {
        return None;
    }
    Some(PackageIndex {
        version: raw.version,
        files,
    })
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn is_asset_name(name: &str) -> bool {
    (1..=MAX_ASSET_NAME_BYTES).contains(&name.len())
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// A path inside the add-on folder, `/` separated. Stricter than Windows needs: ASCII only, no device names, and no
/// part that Windows would silently change (a trailing dot or space).
fn package_path(value: &str) -> Option<PathBuf> {
    if value.len() > MAX_PATH_BYTES {
        return None;
    }
    let ok = value.split('/').all(|part| {
        !part.is_empty()
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b" ._-+".contains(&b))
            && !part.ends_with('.')
            && !part.ends_with(' ')
            && !is_device_name(part)
    });
    ok.then(|| value.split('/').collect())
}

fn is_device_name(part: &str) -> bool {
    let stem = part.split('.').next().unwrap_or(part).trim_end();
    let stem = stem.to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit())
}

/// True when `installed` is a later version than `offered`, by their dotted numbers. A version that is not dotted
/// numbers is never later.
pub fn is_later_version(installed: &str, offered: &str) -> bool {
    fn numbers(version: &str) -> Option<Vec<u64>> {
        let mut numbers: Vec<u64> = version
            .split('.')
            .map(|part| part.parse().ok())
            .collect::<Option<_>>()?;
        while numbers.last() == Some(&0) {
            numbers.pop();
        }
        Some(numbers)
    }
    matches!((numbers(installed), numbers(offered)), (Some(a), Some(b)) if a > b)
}

/// The page that sends on to the newest full release of `repo`. It is asked rather than GitHub's API, which answers
/// only 60 requests an hour from one IP address, and people behind a shared address use that up.
pub fn latest_release_url(repo: &str) -> String {
    format!("https://github.com/{repo}/releases/latest")
}

/// Reads where [`latest_release_url`] sends on to: the tag of the newest full release, or `Some(None)` when the
/// repository has none. `None` for any other address. The tag is not checked here.
pub fn latest_release_tag<'a>(repo: &str, location: &'a str) -> Option<Option<&'a str>> {
    let rest = location
        .strip_prefix("https://github.com/")?
        .strip_prefix(repo)?
        .strip_prefix("/releases")?;
    if rest.is_empty() {
        return Some(None);
    }
    rest.strip_prefix("/tag/").map(Some)
}

/// The download address of asset `asset` of release `tag`, or `None` for a tag or name with anything in it that could
/// change which file the address names.
pub fn asset_url(repo: &str, tag: &str, asset: &str) -> Option<String> {
    let tag_ok = (1..=MAX_TAG_BYTES).contains(&tag.len())
        && !tag.starts_with('.')
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    (tag_ok && is_asset_name(asset))
        .then(|| format!("https://github.com/{repo}/releases/download/{tag}/{asset}"))
}

/// True for an `https` address on a host GitHub serves release files from, with no user, port or anything odd in front
/// of the path.
pub fn is_download_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    DOWNLOAD_HOSTS.contains(&host) && url.bytes().all(|b| b.is_ascii_graphic())
}
