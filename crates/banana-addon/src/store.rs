//! Which add-ons the user turned on, and what the page is told about each.
//!
//! `addons.json` maps an add-on id to the SHA-256 of its executable as it was when the user turned it on. A file that
//! changed since then is not started until the user turns it on again.

use crate::catalog::{Official, official};
use crate::discover::{
    Discovered, Problem, digest_of, executable_path, folder_digest, folder_files, hash_file,
};
use crate::manifest::{Capability, Kind};
use banana_core::track::PlainText;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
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
    /// What Banana itself installed of each add-on from a signed official release, recorded once the signature, size,
    /// hash and manifest checks passed. Nothing else writes here, so a folder copied in by hand never has an entry, even
    /// when it uses an official id. See [`Enabled::is_verified`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    verified: BTreeMap<String, Release>,
}

/// The record of one signed release as installed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    /// The SHA-256 of its executable, as the signed list names it.
    pub executable: String,
    /// The digest of the whole signed file list ([`crate::package_digest`]).
    pub package: String,
}

fn is_hash(hash: &str) -> bool {
    hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

impl Enabled {
    /// The saved choices. A damaged or oversized file is read as nothing turned on.
    pub fn parse(bytes: &[u8]) -> Self {
        if bytes.len() > MAX_ENABLED_BYTES {
            return Self::default();
        }
        let parsed: Self = serde_json::from_slice(bytes).unwrap_or_default();
        let valid = parsed
            .enabled
            .iter()
            .all(|(id, hash)| crate::manifest::is_addon_id(id) && is_hash(hash))
            && parsed.verified.iter().all(|(id, release)| {
                crate::manifest::is_addon_id(id)
                    && is_hash(&release.executable)
                    && is_hash(&release.package)
            })
            && parsed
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

    /// Records that Banana installed an official release of `id`, after every check on the release passed. Called by the
    /// installer only, for official ids only.
    pub fn mark_verified(&mut self, id: &str, release: Release) {
        self.verified.insert(id.to_owned(), release);
    }

    /// Whether `id` is on, pinned to the executable that a signed official release delivered, and `folder` holds
    /// exactly that release's files right now. A folder copied in by hand has no record. A file changed, removed or
    /// added after the install, such as a library beside the program that Windows would load with it, changes the
    /// digest. Reads every file, so ask it before starting the add-on.
    pub fn is_verified(&self, id: &str, folder: &Path) -> bool {
        let (Some(pin), Some(release)) = (self.enabled.get(id), self.verified.get(id)) else {
            return false;
        };
        *pin == release.executable && folder_digest(folder).as_ref() == Some(&release.package)
    }

    /// Whether Banana installed `found` from a signed release and, when it could be started, its folder still holds that
    /// release. Unlike [`Enabled::is_verified`] it also answers for an add-on that is off, so the page can say where one
    /// came from before the user turns it on. One that cannot be loaded, such as after a virus scanner took its program,
    /// is judged by the record alone. Reads every file of a folder that has a record.
    pub fn from_release(&self, found: &Discovered) -> bool {
        self.verified.get(&found.id).is_some_and(|release| {
            found.manifest.is_err()
                || folder_digest(&found.folder).as_ref() == Some(&release.package)
        })
    }

    /// Forgets that `id` was installed from a release. Returns true when something changed.
    pub fn forget_verified(&mut self, id: &str) -> bool {
        self.verified.remove(id).is_some()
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

    /// Forgets the choices of every add-on for which `deleted` holds. Returns the ids of those that had a sandbox, whose
    /// AppContainer profile the caller removes; each stays listed until [`Enabled::sandbox_removed`], so one that could
    /// not be removed is tried again. `changed` means the file must be saved.
    pub fn remove_deleted(&mut self, deleted: impl Fn(&str) -> bool) -> Removed {
        let before = self.enabled.len() + self.verified.len();
        self.enabled.retain(|id, _| !deleted(id));
        self.verified.retain(|id, _| !deleted(id));
        let sandboxes: Vec<String> = self
            .sandboxed
            .iter()
            .filter(|id| deleted(id))
            .cloned()
            .collect();
        Removed {
            changed: before != self.enabled.len() + self.verified.len(),
            sandboxes,
        }
    }

    /// Whether `id` was ever turned on and its sandbox is not known to be gone.
    pub fn has_sandbox(&self, id: &str) -> bool {
        self.sandboxed.contains(id)
    }

    /// The sandbox of a deleted add-on is gone. The file must be saved.
    pub fn sandbox_removed(&mut self, id: &str) {
        self.sandboxed.remove(id);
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
    /// [`Enabled::check`] and [`Enabled::is_verified`] for a start, from one read of the files. The second value is true
    /// only together with [`Check::Ready`].
    pub fn check_start(&self, found: &Discovered) -> (Check, bool) {
        // Only an add-on that Banana installed and that is pinned to that release has files to compare.
        let release = self
            .verified
            .get(&found.id)
            .filter(|release| self.pinned(&found.id) == Some(&release.executable));
        let files = release.and_then(|_| folder_files(&found.folder));
        let check = self.check_with(found, |exe| {
            match files
                .as_deref()
                .and_then(|files| hash_in(files, &found.folder, exe))
            {
                Some(hash) => Ok(hash),
                None => hash_file(exe),
            }
        });
        let verified = matches!(check, Check::Ready(_))
            && release
                .zip(files.as_deref().and_then(digest_of))
                .is_some_and(|(release, digest)| digest == release.package);
        (check, verified)
    }

    /// Whether `found` may start now: turned on, valid, and its executable is the one the user agreed to.
    pub fn check(&self, found: &Discovered) -> Check {
        self.check_with(found, hash_file)
    }

    fn check_with(
        &self,
        found: &Discovered,
        hash: impl FnOnce(&Path) -> std::io::Result<String>,
    ) -> Check {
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
        match hash(&exe) {
            Ok(hash) if hash == pinned => Check::Ready(exe),
            Ok(_) => Check::Changed,
            Err(_) => Check::Invalid(Problem::Executable),
        }
    }
}

/// The hash that `files` of `folder` have for `exe`, which is a full path with links followed. `None` when it isn't one of
/// them.
fn hash_in(files: &[(PathBuf, String)], folder: &Path, exe: &Path) -> Option<String> {
    let root = std::fs::canonicalize(folder).ok()?;
    let inside = exe.strip_prefix(root).ok()?;
    files
        .iter()
        .find(|(path, _)| path == inside)
        .map(|(_, hash)| hash.clone())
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
    pub disclaimer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    /// Banana lists this id and can install it.
    pub official: bool,
    /// The user turned it on: it has a pinned hash. It can be true while `state` is `invalid` or `changed`.
    pub enabled: bool,
    pub state: AddonState,
    /// A fixed code: `manifest`, `executable`, `tooMany`, `newerSchema`, `didNotStart`, `stopped`, `sourceTaken`,
    /// `notPublished`, `notForMac`, `unreachable`, `rateLimited`, `refused`, `downloadFailed`, `badSignature`, `badPackage`,
    /// `oldDataNotRemoved`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<&'static str>,
    /// A fixed code about the last request, not a fault: `upToDate`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notice: Option<&'static str>,
    /// A newer signed release of this official add-on is out, found by the check at launch. The page offers Update.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub update: bool,
    /// This add-on has an official id, but its files are not a signed release that Banana installed. The page says so
    /// and offers Reinstall.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unverified: bool,
    /// Whether a running add-on takes the listener's choice of quality. Left out until it said its `hello`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quality: Option<bool>,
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
    /// A fixed code for the last thing that did not work: `signInFailed`, `signInOffline`, `signInLimited`,
    /// `signInPremium`, `signOutFailed` or `sessionRestoreFailed`.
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
            unverified: false,
            quality: None,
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
            unverified: false,
            quality: None,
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
        disclaimer: Some(listed.disclaimer.to_owned()),
        homepage: None,
        official: true,
        enabled: false,
        state,
        problem,
        notice: None,
        update: false,
        unverified: false,
        quality: None,
        account: None,
    }
}
