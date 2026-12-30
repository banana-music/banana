//! The theme gallery: the color themes in the official repository's newest release, and installing them into the themes
//! folder (docs/themes.md).
//!
//! Nothing is asked for until the listener opens the gallery. The release holds one file, [`INDEX_ASSET`], with every
//! theme inside it, so Banana never takes a file name or an address from it. All of it is untrusted: a theme has to pass
//! the same checks as one the listener copied into the folder by hand, and the folder name is a checked id.
//!
//! Only a theme that is exactly as the gallery wrote it is updated or removed. A theme the listener made or changed is
//! theirs, and nothing here touches it.

use crate::addons::install::{GitHub, Releases, latest_tag};
use crate::diag_log::DiagLog;
use crate::themes::{self, THEMES_DIR};
use banana_addon::{asset_url, is_download_url, is_later_version};
use banana_ipc::{
    GalleryAnswer, GalleryList, GalleryProblem, GalleryState, GalleryStatus, GalleryTheme, Theme,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

/// Whether Settings offers the gallery. A test build can point it at a stand-in server instead of GitHub (see [`source`]).
pub const PUBLIC: bool = true;
/// The one repository themes come from.
pub const REPO: &str = "banana-music/banana-themes";
/// The one release file that is read.
pub const INDEX_ASSET: &str = "themes.json";
const INDEX_SCHEMA: u64 = 1;
/// The largest list read. A full theme file is about 2 KB.
const MAX_INDEX_BYTES: usize = 512 * 1024;
const MAX_LISTED: usize = 100;
const MAX_REDIRECTS: usize = 3;
/// Kept beside an installed theme: what the gallery wrote, so a theme changed since then is left alone. It is written before
/// the theme and deleted after it, so a theme of the gallery is never without it.
const MARK_FILE: &str = "gallery.json";
/// What can be left of an install or a removal that stopped halfway, besides the theme.
const LEFTOVERS: [&str; 3] = [MARK_FILE, ".gallery.json.part", ".theme.json.part"];
/// The Finder of a Mac puts this file by itself in a folder it shows. Only there does it count as nobody's: on Windows it is a
/// file like any other.
const FINDER_FILE: &str = ".DS_Store";
const MAX_MARK_BYTES: usize = 1024;

/// Where the gallery's list comes from, or `None` while the gallery is off. A test build can point it at a stand-in server on
/// this computer with `BANANA_TEST_THEME_GALLERY=http://127.0.0.1:<port>`.
pub fn source(diag: &DiagLog) -> Option<Arc<dyn Releases>> {
    #[cfg(feature = "cdp-test")]
    if let Some(stand_in) = std::env::var("BANANA_TEST_THEME_GALLERY")
        .ok()
        .and_then(|base| StandIn::new(&base))
    {
        return Some(Arc::new(stand_in));
    }
    PUBLIC.then(|| {
        let github = GitHub::with_timeout(Duration::from_secs(30)).logging_to(diag.clone());
        Arc::new(github) as Arc<dyn Releases>
    })
}

/// One theme of the downloaded list.
#[derive(Clone, Debug)]
pub struct Entry {
    id: String,
    /// The `theme.json` to write.
    bytes: Vec<u8>,
    theme: Result<Theme, themes::Refusal>,
    name: String,
    author: String,
}

/// What opening the gallery came back with.
pub type Fetched = Result<Vec<Entry>, GalleryStatus>;

/// Reads the list of the newest release. A repository without a release is an empty gallery.
pub fn fetch(releases: &dyn Releases) -> Fetched {
    let unreachable = |_| GalleryStatus::Unreachable;
    let Some(tag) = latest_tag(releases, REPO).map_err(|failure| match failure {
        crate::addons::install::Failure::Download => GalleryStatus::Failed,
        _ => GalleryStatus::Unreachable,
    })?
    else {
        return Ok(Vec::new());
    };
    let mut url = asset_url(REPO, &tag, INDEX_ASSET).ok_or(GalleryStatus::Failed)?;
    for _ in 0..=MAX_REDIRECTS {
        if !is_download_url(&url) {
            break;
        }
        let reply = releases
            .get(&url, "application/octet-stream")
            .map_err(unreachable)?;
        match reply.status {
            200 => {
                let mut bytes = Vec::new();
                reply
                    .body
                    .take(MAX_INDEX_BYTES as u64 + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|_| GalleryStatus::Unreachable)?;
                return parse_index(&bytes);
            }
            301 | 302 | 303 | 307 | 308 => url = reply.location.ok_or(GalleryStatus::Failed)?,
            403 | 429 => return Err(GalleryStatus::Unreachable),
            _ => return Err(GalleryStatus::Failed),
        }
    }
    Err(GalleryStatus::Failed)
}

fn parse_index(bytes: &[u8]) -> Fetched {
    if bytes.len() > MAX_INDEX_BYTES {
        return Err(GalleryStatus::Failed);
    }
    let index: Value = serde_json::from_slice(bytes).map_err(|_| GalleryStatus::Failed)?;
    match index.get("schema").and_then(Value::as_u64) {
        Some(INDEX_SCHEMA) => {}
        Some(later) if later > INDEX_SCHEMA => return Err(GalleryStatus::Newer),
        _ => return Err(GalleryStatus::Failed),
    }
    let list = index
        .get("themes")
        .and_then(Value::as_array)
        .ok_or(GalleryStatus::Failed)?;
    let mut entries: Vec<Entry> = Vec::new();
    for value in list.iter().take(MAX_LISTED) {
        // Without a usable id there is no folder it could go to, so it is not listed at all.
        let Some(id) = value
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| themes::is_id(id))
        else {
            continue;
        };
        if entries.iter().any(|entry| entry.id == id) {
            continue;
        }
        let Ok(mut file) = serde_json::to_vec_pretty(value) else {
            continue;
        };
        file.push(b'\n');
        // A gallery theme may not pass for one of Banana's own. A hand-made one may keep such a name.
        let theme = themes::parse(&file, id).and_then(|theme| {
            if ["banana", "blackout", "christmas"]
                .iter()
                .any(|own| theme.name.eq_ignore_ascii_case(own))
            {
                Err((banana_ipc::ThemeProblem::BadText, Some("name".to_owned())))
            } else {
                Ok(theme)
            }
        });
        let said =
            |field: &str| themes::shown(value.get(field).and_then(Value::as_str).unwrap_or(""));
        let (name, author) = match &theme {
            Ok(theme) => (theme.name.clone(), theme.author.clone()),
            Err(_) => (said("name"), said("author")),
        };
        entries.push(Entry {
            id: id.to_owned(),
            name: if name.is_empty() { id.to_owned() } else { name },
            author,
            bytes: file,
            theme,
        });
    }
    Ok(entries)
}

/// What is in the themes folder under one id.
enum Local {
    /// No theme, at most [`LEFTOVERS`] and on a Mac the Finder's file.
    Nothing,
    /// As the gallery wrote it. `None` when this Banana refuses the file, which is still the gallery's to change or remove.
    Installed(Option<Box<Theme>>),
    /// Made or changed by the listener, or not something this can read.
    Own,
}

fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// A real file's bytes, at most `max` of them. A link is not followed.
fn small_file(path: &Path, max: usize) -> Option<Vec<u8>> {
    if !fs::symlink_metadata(path).is_ok_and(|found| found.is_file()) {
        return None;
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= max).then_some(bytes)
}

fn is_gone(path: &Path) -> bool {
    fs::symlink_metadata(path).is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
}

fn only_leftovers(mac: bool, folder: &Path) -> bool {
    fs::read_dir(folder).is_ok_and(|mut inside| {
        inside.all(|entry| {
            entry.is_ok_and(|entry| {
                let name = entry.file_name();
                LEFTOVERS.iter().any(|left| name == *left) || (mac && name == FINDER_FILE)
            })
        })
    })
}

fn local(mac: bool, themes_dir: &Path, id: &str) -> Local {
    let folder = themes_dir.join(id);
    match fs::symlink_metadata(&folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Local::Nothing,
        Ok(found) if found.is_dir() => {}
        // A link or a file: not ours to write through.
        _ => return Local::Own,
    }
    if only_leftovers(mac, &folder) {
        return Local::Nothing;
    }
    let mark = small_file(&folder.join(MARK_FILE), MAX_MARK_BYTES)
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    let file = small_file(&folder.join(themes::THEME_FILE), themes::MAX_THEME_BYTES);
    let (Some(mark), Some(file)) = (mark, file) else {
        return Local::Own;
    };
    // `before` is the theme that an update replaces. It is still there when the update stopped between its two files.
    let found = sha(&file);
    let ours = ["sha256", "before"]
        .iter()
        .any(|key| mark.get(key).and_then(Value::as_str) == Some(found.as_str()));
    if ours {
        Local::Installed(themes::parse(&file, id).ok().map(Box::new))
    } else {
        Local::Own
    }
}

/// Writes `bytes` to `folder/name` by way of a new file, so a half written one is never read.
fn put(folder: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    let part = folder.join(format!(".{name}.part"));
    let _ = fs::remove_file(&part);
    // `create_new` never writes through a link that is already there.
    let written = fs::File::options()
        .write(true)
        .create_new(true)
        .open(&part)
        .and_then(|mut file| file.write_all(bytes).and_then(|()| file.sync_all()))
        .and_then(|()| fs::rename(&part, folder.join(name)));
    if written.is_err() {
        let _ = fs::remove_file(&part);
    }
    written
}

/// The gallery of one run of Banana. The core thread owns it; only [`fetch`] runs elsewhere.
#[derive(Debug)]
pub struct Gallery {
    /// Whether this is a Mac, where the Finder's file is nobody's.
    mac: bool,
    themes_dir: PathBuf,
    entries: Vec<Entry>,
    status: GalleryStatus,
    opened: bool,
}

impl Gallery {
    pub fn new(data_dir: &Path) -> Self {
        Self::new_on(cfg!(target_os = "macos"), data_dir)
    }

    fn new_on(mac: bool, data_dir: &Path) -> Self {
        Self {
            mac,
            themes_dir: data_dir.join(THEMES_DIR),
            entries: Vec::new(),
            status: GalleryStatus::Ready,
            opened: false,
        }
    }

    fn local(&self, id: &str) -> Local {
        local(self.mac, &self.themes_dir, id)
    }

    /// The listener opened the gallery or asked again. True when a [`fetch`] should start.
    pub fn open(&mut self) -> bool {
        let start = self.status != GalleryStatus::Loading;
        self.status = GalleryStatus::Loading;
        self.opened = true;
        start
    }

    pub fn opened(&self) -> bool {
        self.opened
    }

    /// A failed look keeps the list of the one before.
    pub fn fetched(&mut self, result: Fetched) {
        match result {
            Ok(entries) => {
                self.entries = entries;
                self.status = GalleryStatus::Ready;
            }
            Err(status) => self.status = status,
        }
    }

    /// Installs or updates `id` from the list the listener is looking at.
    pub fn install(&mut self, id: &str) -> Result<(), GalleryProblem> {
        let Some(entry) = self.entries.iter().find(|entry| entry.id == id) else {
            return Ok(());
        };
        let Ok(theme) = &entry.theme else {
            return Ok(());
        };
        let new = match self.local(id) {
            Local::Nothing => true,
            Local::Installed(installed) if is_update(theme, installed.as_deref()) => false,
            _ => return Ok(()),
        };
        if new && self.folders() >= themes::MAX_THEMES {
            return Err(GalleryProblem::Full);
        }
        let folder = self.themes_dir.join(id);
        let mut mark = json!({ "sha256": sha(&entry.bytes) });
        if !new {
            let before = small_file(&folder.join(themes::THEME_FILE), themes::MAX_THEME_BYTES)
                .ok_or(GalleryProblem::NotWritten)?;
            mark["before"] = json!(sha(&before));
        }
        let written = fs::create_dir_all(&folder)
            .and_then(|()| put(&folder, MARK_FILE, mark.to_string().as_bytes()))
            .and_then(|()| put(&folder, themes::THEME_FILE, &entry.bytes));
        written.map_err(|_| {
            if new {
                delete(self.mac, &folder);
            }
            GalleryProblem::NotWritten
        })
    }

    pub fn remove(&mut self, id: &str) -> Result<(), GalleryProblem> {
        if !themes::is_id(id) || !matches!(self.local(id), Local::Installed(_)) {
            return Ok(());
        }
        let folder = self.themes_dir.join(id);
        delete(self.mac, &folder);
        if !is_gone(&folder.join(themes::THEME_FILE)) {
            return Err(GalleryProblem::NotWritten);
        }
        Ok(())
    }

    /// How many theme folders there are. Banana reads only the first [`themes::MAX_THEMES`].
    fn folders(&self) -> usize {
        fs::read_dir(&self.themes_dir).map_or(0, |entries| {
            entries
                .flatten()
                .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
                .count()
        })
    }

    /// What the page shows: the downloaded list, then the themes installed earlier that it does not name, so they can be
    /// removed while there is no connection or after the gallery drops them.
    pub fn list(&self, answered: Option<GalleryAnswer>) -> GalleryList {
        let mut listed: Vec<GalleryTheme> = self
            .entries
            .iter()
            .map(|entry| {
                let (state, theme) = match (self.local(&entry.id), &entry.theme) {
                    (Local::Own, theme) => (GalleryState::Own, theme.as_ref().ok()),
                    (Local::Installed(installed), Ok(theme))
                        if is_update(theme, installed.as_deref()) =>
                    {
                        (GalleryState::Update, Some(theme))
                    }
                    (Local::Installed(_), theme) => (GalleryState::Installed, theme.as_ref().ok()),
                    (Local::Nothing, Ok(theme)) => (GalleryState::Available, Some(theme)),
                    (Local::Nothing, Err((banana_ipc::ThemeProblem::UnknownVariable, _))) => {
                        (GalleryState::Newer, None)
                    }
                    (Local::Nothing, Err(_)) => (GalleryState::Broken, None),
                };
                GalleryTheme {
                    id: entry.id.clone(),
                    name: entry.name.clone(),
                    author: entry.author.clone(),
                    state,
                    preview: theme.and_then(themes::preview),
                }
            })
            .collect();
        let mut others: Vec<String> = fs::read_dir(&self.themes_dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|id| themes::is_id(id) && !self.entries.iter().any(|entry| &entry.id == id))
            .collect();
        others.sort();
        for id in others.into_iter().take(themes::MAX_THEMES) {
            if let Local::Installed(theme) = self.local(&id) {
                let (preview, name, author) = match theme {
                    Some(theme) => (themes::preview(&theme), theme.name, theme.author),
                    None => (None, id.clone(), String::new()),
                };
                listed.push(GalleryTheme {
                    preview,
                    name,
                    author,
                    state: GalleryState::Installed,
                    id,
                });
            }
        }
        GalleryList {
            status: self.status,
            themes: listed,
            answered,
        }
    }
}

/// Whether the gallery's `theme` is newer than the installed one, or can take the place of one that Banana refuses.
fn is_update(theme: &Theme, installed: Option<&Theme>) -> bool {
    installed.is_none_or(|installed| is_later_version(&theme.version, &installed.version))
}

/// Deletes the two files the gallery writes, and the folder when nothing else is in it. On a Mac the Finder's file is nothing.
fn delete(mac: bool, folder: &Path) {
    let theme = folder.join(themes::THEME_FILE);
    let _ = fs::remove_file(&theme);
    // A theme that would not go keeps its mark, or it would pass for one of the listener's own.
    if is_gone(&theme) {
        let _ = fs::remove_file(folder.join(MARK_FILE));
    }
    // The Finder's file goes only when it is the last one: beside a file of the listener's it is theirs too.
    let alone = || {
        fs::read_dir(folder).is_ok_and(|mut inside| {
            inside.all(|entry| entry.is_ok_and(|entry| entry.file_name() == FINDER_FILE))
        })
    };
    if mac && alone() {
        let _ = fs::remove_file(folder.join(FINDER_FILE));
    }
    let _ = fs::remove_dir(folder);
}

/// A stand-in for GitHub on this PC, for test builds: the same paths, over plain HTTP on the loopback address.
#[cfg(feature = "cdp-test")]
#[derive(Debug)]
pub struct StandIn {
    base: String,
    agent: ureq::Agent,
}

#[cfg(feature = "cdp-test")]
impl StandIn {
    /// Only an address on this PC is taken.
    pub fn new(base: &str) -> Option<Self> {
        let port = base.strip_prefix("http://127.0.0.1:")?;
        port.parse::<u16>().ok()?;
        Some(Self {
            base: base.to_owned(),
            agent: banana_api::http_agent(
                ureq::Agent::config_builder()
                    .max_redirects(0)
                    .http_status_as_error(false)
                    .proxy(None)
                    .timeout_global(Some(Duration::from_secs(20)))
                    .build(),
            ),
        })
    }
}

#[cfg(feature = "cdp-test")]
impl Releases for StandIn {
    fn get(&self, url: &str, accept: &str) -> io::Result<crate::addons::install::Reply> {
        let path = url
            .strip_prefix("https://github.com")
            // Where GitHub sends whoever asks for a file of a release.
            .or_else(|| url.strip_prefix("https://release-assets.githubusercontent.com"))
            .ok_or_else(|| io::Error::other("not a GitHub address"))?;
        let response = self
            .agent
            .get(format!("{}{path}", self.base))
            .header("Accept", accept)
            .call()
            .map_err(io::Error::other)?;
        Ok(crate::addons::install::Reply {
            status: response.status().as_u16(),
            location: response
                .headers()
                .get("location")
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned),
            body: Box::new(response.into_body().into_reader()),
        })
    }
}

#[cfg(test)]
#[path = "theme_gallery_tests.rs"]
mod tests;
