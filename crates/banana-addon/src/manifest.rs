//! `addon.json`: what an add-on says about itself. Every field is checked here; an add-on whose manifest fails any
//! check is listed as invalid and never started.

use banana_core::track::PlainText;
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

pub const MANIFEST_FILE: &str = "addon.json";
pub const MAX_MANIFEST_BYTES: usize = 16 * 1024;
/// 600 characters of three bytes, the most a letter of any script in everyday use takes. The list of 16 add-ons still
/// fits one page message.
pub const MAX_DISCLAIMER_BYTES: usize = 1800;
/// The manifest schema this Banana reads. A higher one needs a newer Banana.
pub const SCHEMA: u32 = 1;

/// What kind of add-on it is. Only providers exist now. A theme (data only: CSS custom properties and pictures, no
/// executable) is reserved: it would get its own variant with a `theme` object instead of `provider`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Provider,
}

/// What a provider add-on can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Capability {
    /// Serves the search source named by `source`.
    Search,
    /// Turns a pasted link of its source into tracks.
    Resolve,
    /// Serves artist and album/playlist browse pages for `source`.
    Browse,
    /// Plays its own tracks (wired with the first add-on that needs it).
    Play,
    /// Has a sign-in state Settings can show and change.
    Account,
    /// Lists all of an artist's tracks, a page at a time (`artistTracks`). Only with `browse`.
    BrowseTracks,
    /// Finds artists and albums/playlists for a query too, asked for with a request of its own so that they never hold
    /// up the tracks. Needs `search`. A Banana that does not know it refuses the manifest, and its update check never
    /// offers such an add-on.
    CatalogSearch,
    /// Lists the signed-in account's own library, a page at a time (`library`). Needs `account`. As with `catalogSearch`, a
    /// Banana that does not know it refuses the manifest.
    Library,
    /// Names songs similar to one of its tracks (`related`), which Autoplay and a search pick add to Up next. A Banana
    /// that does not know it refuses the manifest, and its update check never offers such an add-on.
    Related,
    /// Has shelves for Banana's Home, asked for one at a time (`home`). As with `catalogSearch`, a Banana that does not
    /// know it refuses the manifest.
    Home,
    /// Is told when an Apple Music or Spotify song starts, pauses, resumes, jumps and ends. Needs `account`, and Banana
    /// tells only a signed official release, while its account is signed in. A Banana that does not know it refuses the
    /// manifest.
    Listen,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawManifest {
    schema: u32,
    id: String,
    name: String,
    version: String,
    kind: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    disclaimer: Option<String>,
    #[serde(default)]
    homepage: Option<String>,
    #[serde(default)]
    provider: Option<RawProvider>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawProvider {
    source: String,
    executable: String,
    capabilities: Vec<Capability>,
}

/// A manifest that passed every check. Text is cleaned for the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub id: String,
    pub name: PlainText,
    pub version: String,
    pub kind: Kind,
    pub description: Option<PlainText>,
    pub disclaimer: String,
    pub homepage: Option<String>,
    pub provider: Provider,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Provider {
    pub source: String,
    /// Relative to the add-on folder, normal components only.
    pub executable: PathBuf,
    /// Sorted, without repeats.
    pub capabilities: Vec<Capability>,
}

/// Why a manifest was refused. Fixed words, so nothing from the file reaches a log or the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ManifestError {
    /// Not readable JSON of the right shape, or a field out of bounds.
    Invalid,
    /// Written for a newer schema.
    NewerSchema,
}

pub fn is_addon_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    (1..=40).contains(&bytes.len())
        && bytes[0].is_ascii_lowercase() | bytes[0].is_ascii_digit()
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

pub fn is_source(source: &str) -> bool {
    let bytes = source.as_bytes();
    (2..=24).contains(&bytes.len())
        && bytes[0].is_ascii_lowercase()
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// Text of 1 to `max_chars` characters that is still not blank once control characters are removed.
fn text(value: &str, max_chars: usize) -> Option<PlainText> {
    let value = value.trim();
    let count = value.chars().count();
    if !(1..=max_chars).contains(&count) {
        return None;
    }
    let clean = PlainText::sanitize(value);
    (!clean.as_str().is_empty()).then_some(clean)
}

/// The disclaimer, cleaned like [`text`] but never cut: up to 600 characters in at most [`MAX_DISCLAIMER_BYTES`].
fn disclaimer(value: &str) -> Option<String> {
    let value = value.trim();
    if value.chars().count() > 600 || value.len() > MAX_DISCLAIMER_BYTES {
        return None;
    }
    let clean: String = value.chars().filter(|c| !c.is_control()).collect();
    let clean = clean.trim();
    (!clean.is_empty()).then(|| clean.to_owned())
}

/// 1 to 20 characters of letters, digits, `.`, `+` and `-`.
pub(crate) fn is_version(version: &str) -> bool {
    (1..=20).contains(&version.len())
        && version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'+' | b'-'))
}

/// Where the program is in the add-on's folder. On Windows its name ends in `.exe`. On a Mac it never does, so an add-on
/// made for Windows is refused there before anything tries to open it.
pub(crate) fn executable(mac: bool, value: &str) -> Option<PathBuf> {
    let for_windows = value.to_ascii_lowercase().ends_with(".exe");
    if value.len() > 200 || for_windows == mac || value.contains(':') {
        return None;
    }
    let path = Path::new(value);
    let normal = path.components().all(|c| matches!(c, Component::Normal(_)));
    (normal && path.components().next().is_some()).then(|| path.to_path_buf())
}

fn homepage(value: &str) -> Option<String> {
    let ok = value.len() <= 200
        && value.starts_with("https://")
        && value.len() > "https://".len()
        && value.chars().all(|c| c.is_ascii_graphic());
    ok.then(|| value.to_owned())
}

/// Reads and checks a manifest. `folder_name` is the name of the folder it was found in, which must equal the id.
pub fn parse_manifest(bytes: &[u8], folder_name: &str) -> Result<Manifest, ManifestError> {
    if bytes.len() > MAX_MANIFEST_BYTES {
        return Err(ManifestError::Invalid);
    }
    // Look at the schema first, so a newer manifest says so instead of failing on fields this Banana does not know.
    let schema = serde_json::from_slice::<serde_json::Value>(bytes)
        .ok()
        .and_then(|value| value.get("schema").and_then(serde_json::Value::as_u64));
    if schema.is_some_and(|schema| schema > u64::from(SCHEMA)) {
        return Err(ManifestError::NewerSchema);
    }
    let raw: RawManifest = serde_json::from_slice(bytes).map_err(|_| ManifestError::Invalid)?;
    let bad = ManifestError::Invalid;
    if raw.schema != SCHEMA || !is_addon_id(&raw.id) || raw.id != folder_name {
        return Err(bad);
    }
    let name = text(&raw.name, 60).ok_or(bad)?;
    if !is_version(&raw.version) || raw.kind != "provider" {
        return Err(bad);
    }
    let description = match raw.description.as_deref() {
        Some(value) => Some(text(value, 300).ok_or(bad)?),
        None => None,
    };
    let disclaimer = disclaimer(raw.disclaimer.as_deref().ok_or(bad)?).ok_or(bad)?;
    let homepage = match raw.homepage.as_deref() {
        Some(value) => Some(homepage(value).ok_or(bad)?),
        None => None,
    };
    let provider = raw.provider.ok_or(bad)?;
    if !is_source(&provider.source) || provider.capabilities.is_empty() {
        return Err(bad);
    }
    // Artists and albums only ever add to the tracks of a search.
    if provider.capabilities.contains(&Capability::CatalogSearch)
        && !provider.capabilities.contains(&Capability::Search)
    {
        return Err(bad);
    }
    // Plays are told only to a connected account.
    if provider.capabilities.contains(&Capability::Listen)
        && !provider.capabilities.contains(&Capability::Account)
    {
        return Err(bad);
    }
    // A library belongs to an account.
    if provider.capabilities.contains(&Capability::Library)
        && !provider.capabilities.contains(&Capability::Account)
    {
        return Err(bad);
    }
    let mut capabilities = provider.capabilities;
    capabilities.sort();
    capabilities.dedup();
    Ok(Manifest {
        id: raw.id,
        name,
        version: raw.version,
        kind: Kind::Provider,
        description,
        disclaimer,
        homepage,
        provider: Provider {
            source: provider.source,
            executable: executable(cfg!(target_os = "macos"), &provider.executable).ok_or(bad)?,
            capabilities,
        },
    })
}
