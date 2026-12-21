//! Which add-ons the user turned on, and what the page is told about each.
//!
//! `addons.json` maps an add-on id to the SHA-256 of its executable as it was when the user turned it on. A file that
//! changed since then is not started until the user turns it on again.

use crate::catalog::{Official, official};
use crate::discover::{Discovered, Problem, executable_path, hash_file};
use crate::manifest::{Capability, Kind};
use banana_core::track::PlainText;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

pub const ENABLED_FILE: &str = "addons.json";
pub const MAX_ENABLED_BYTES: usize = 8 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Enabled {
    enabled: BTreeMap<String, String>,
    /// Add-ons that were ever turned on, so they may have an AppContainer profile and data to remove once their folder
    /// is deleted. Turning one off keeps it here.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    sandboxed: BTreeSet<String>,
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
        }) && parsed
            .sandboxed
            .iter()
            .all(|id| crate::manifest::is_addon_id(id));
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
        self.sandboxed.insert(id.to_owned());
    }

    /// Keeps `id` on but has the user agree again before it next starts, because an update replaced its files: the pin
    /// becomes one no executable has. Returns false, changing nothing, when `id` is off.
    pub fn require_agreement(&mut self, id: &str) -> bool {
        match self.enabled.get_mut(id) {
            Some(pin) => {
                *pin = "0".repeat(64);
                true
            }
            None => false,
        }
    }

    /// Returns true when something changed.
    pub fn turn_off(&mut self, id: &str) -> bool {
        self.enabled.remove(id).is_some()
    }

    /// Forgets every add-on for which `deleted` holds: its pin, and that it had a sandbox. Returns the ids that had a
    /// sandbox, whose AppContainer profile the caller removes. Anything removed at all means the file must be saved.
    pub fn remove_deleted(&mut self, deleted: impl Fn(&str) -> bool) -> Removed {
        let before = self.enabled.len();
        self.enabled.retain(|id, _| !deleted(id));
        let sandboxes: Vec<String> = self
            .sandboxed
            .iter()
            .filter(|id| deleted(id))
            .cloned()
            .collect();
        for id in &sandboxes {
            self.sandboxed.remove(id);
        }
        Removed {
            changed: before != self.enabled.len() || !sandboxes.is_empty(),
            sandboxes,
        }
    }
}

/// What [`Enabled::remove_deleted`] removed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Removed {
    /// The saved file changed.
    pub changed: bool,
    /// Add-ons whose AppContainer profile should go too.
    pub sandboxes: Vec<String>,
}

impl Enabled {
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
    /// An official add-on that is not installed.
    Available,
    /// Being downloaded, to install or update it.
    Installing,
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
    /// Banana lists this id and can install it.
    pub official: bool,
    /// The user turned it on: it has a pinned hash. It can be true while `state` is `invalid` or `changed`.
    pub enabled: bool,
    pub state: AddonState,
    /// A fixed code: `manifest`, `executable`, `tooMany`, `newerSchema`, `didNotStart`, `stopped`, `sourceTaken`,
    /// `notPublished`, `downloadFailed`, `badSignature`, `badPackage`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<&'static str>,
    /// A fixed code about the last request, not a fault: `upToDate`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notice: Option<&'static str>,
    /// A newer signed release of this official add-on is out, found by the check at launch. The page offers Update.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub update: bool,
    /// The sign-in state of a running add-on that has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<AccountView>,
}

/// What the page shows of an add-on's account.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountView {
    pub state: AccountState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display: Option<PlainText>,
    /// `premium`: the service needs a paid account.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub needs: Option<&'static str>,
    /// The sign-in link and code, while a sign-in waits for the user. The page shows them; only Banana opens the link.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// True while a sign-in waits in Banana's own sign-in window rather than the user's browser. `openAddonSignIn`
    /// then brings that window to the front. Left out when false.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub window: bool,
    /// A fixed code for the last thing that did not work: `signInFailed`, `signOutFailed`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AccountState {
    /// Not answered yet.
    #[default]
    Checking,
    SignedOut,
    SigningIn,
    SignedIn,
}

/// The page's view of `found` in `state`. An add-on whose manifest failed shows its folder name and nothing else.
pub fn view(
    found: &Discovered,
    enabled: bool,
    state: AddonState,
    problem: Option<&'static str>,
) -> AddonView {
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
            official: official(&found.id).is_some(),
            enabled,
            state,
            problem,
            notice: None,
            update: false,
            account: None,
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
            official: official(&found.id).is_some(),
            enabled,
            state: AddonState::Invalid,
            problem: Some(problem.unwrap_or(invalid.code())),
            notice: None,
            update: false,
            account: None,
        },
    }
}

/// The card of an official add-on that is not installed.
pub fn catalog_view(
    listed: &Official,
    state: AddonState,
    problem: Option<&'static str>,
) -> AddonView {
    AddonView {
        id: listed.id.to_owned(),
        name: PlainText::sanitize(listed.name),
        version: String::new(),
        kind: Some(Kind::Provider),
        source: Some(listed.source.to_owned()),
        capabilities: Vec::new(),
        description: None,
        disclaimer: Some(PlainText::sanitize(listed.disclaimer)),
        homepage: None,
        official: true,
        enabled: false,
        state,
        problem,
        notice: None,
        update: false,
        account: None,
    }
}
