//! Which add-ons the user turned on, and what the page is told about each.
//!
//! `addons.json` maps an add-on id to the SHA-256 of its executable as it was when the user turned it on. A file that
//! changed since then is not started until the user turns it on again.

use crate::discover::{Discovered, Problem, executable_path, hash_file};
use crate::manifest::{Capability, Kind};
use banana_core::track::PlainText;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};

pub const ENABLED_FILE: &str = "addons.json";
pub const MAX_ENABLED_BYTES: usize = 8 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Enabled {
    enabled: BTreeMap<String, String>,
}

impl Enabled {
    /// The saved choices. A damaged or oversized file is read as nothing turned on.
    pub fn parse(bytes: &[u8]) -> Self {
        if bytes.len() > MAX_ENABLED_BYTES {
            return Self::default();
        }
        let parsed: Self = serde_json::from_slice(bytes).unwrap_or_default();
        let valid = parsed.enabled.iter().all(|(id, hash)| {
            crate::manifest::is_addon_id(id)
                && hash.len() == 64
                && hash
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        });
        if valid { parsed } else { Self::default() }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        serde_json::to_vec_pretty(self).unwrap_or_default()
    }

    pub fn pinned(&self, id: &str) -> Option<&str> {
        self.enabled.get(id).map(String::as_str)
    }

    pub fn turn_on(&mut self, id: &str, hash: String) {
        self.enabled.insert(id.to_owned(), hash);
    }

    /// Returns true when something changed.
    pub fn turn_off(&mut self, id: &str) -> bool {
        self.enabled.remove(id).is_some()
    }

    /// Drops the entries of add-ons that are no longer installed. Returns true when something changed.
    pub fn retain_installed(&mut self, installed: &[Discovered]) -> bool {
        let before = self.enabled.len();
        self.enabled
            .retain(|id, _| installed.iter().any(|found| &found.id == id));
        before != self.enabled.len()
    }

    /// Whether `found` may start now: turned on, valid, and its executable is the one the user agreed to.
    pub fn check(&self, found: &Discovered) -> Check {
        let manifest = match &found.manifest {
            Ok(manifest) => manifest,
            Err(problem) => return Check::Invalid(*problem),
        };
        let Some(pinned) = self.pinned(&found.id) else {
            return Check::Off;
        };
        let Ok(exe) = executable_path(&found.folder, manifest) else {
            return Check::Invalid(Problem::Executable);
        };
        match hash_file(&exe) {
            Ok(hash) if hash == pinned => Check::Ready(exe),
            Ok(_) => Check::Changed,
            Err(_) => Check::Invalid(Problem::Executable),
        }
    }
}

/// The outcome of [`Enabled::check`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Check {
    Invalid(Problem),
    Off,
    Changed,
    Ready(PathBuf),
}

/// An add-on's state as the page shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AddonState {
    Off,
    Starting,
    On,
    Failed,
    Changed,
    Invalid,
}

/// What the page gets for one add-on (the `addons` message). Text was cleaned when the manifest was read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddonView {
    pub id: String,
    pub name: PlainText,
    pub version: String,
    pub kind: Option<Kind>,
    pub source: Option<String>,
    pub capabilities: Vec<Capability>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<PlainText>,
    pub disclaimer: Option<PlainText>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    pub state: AddonState,
    /// A fixed code: `manifest`, `executable`, `tooMany`, `newerSchema`, `didNotStart`, `stopped`, `sourceTaken`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<&'static str>,
}

/// The page's view of `found` in `state`. An add-on whose manifest failed shows its folder name and nothing else.
pub fn view(found: &Discovered, state: AddonState, problem: Option<&'static str>) -> AddonView {
    match &found.manifest {
        Ok(manifest) => AddonView {
            id: found.id.clone(),
            name: manifest.name.clone(),
            version: manifest.version.clone(),
            kind: Some(manifest.kind),
            source: Some(manifest.provider.source.clone()),
            capabilities: manifest.provider.capabilities.clone(),
            description: manifest.description.clone(),
            disclaimer: Some(manifest.disclaimer.clone()),
            homepage: manifest.homepage.clone(),
            state,
            problem,
        },
        Err(invalid) => AddonView {
            id: found.id.clone(),
            name: PlainText::sanitize(&found.id),
            version: String::new(),
            kind: None,
            source: None,
            capabilities: Vec::new(),
            description: None,
            disclaimer: None,
            homepage: None,
            state: AddonState::Invalid,
            problem: Some(problem.unwrap_or(invalid.code())),
        },
    }
}
