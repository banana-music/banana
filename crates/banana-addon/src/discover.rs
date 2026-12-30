//! Finding add-ons: one folder per add-on under Banana's `addons` folder, each with an `addon.json`.

use crate::catalog::{MAX_PACKAGE_BYTES, MAX_PACKAGE_FILES, MAX_PATH_BYTES};
use crate::manifest::{
    MANIFEST_FILE, MAX_MANIFEST_BYTES, Manifest, ManifestError, is_addon_id, parse_manifest,
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
};

/// The most add-on folders read. Any more are listed as invalid.
pub const MAX_ADDONS: usize = 16;
pub const MAX_EXECUTABLE_BYTES: u64 = 64 * 1024 * 1024;
/// The most files and folders a release can hold: every file a signed list may name, each at the end of the deepest
/// path it may have (one-letter folders), none shared.
const MAX_PACKAGE_ENTRIES: usize = MAX_PACKAGE_FILES * MAX_PATH_BYTES.div_ceil(2);

/// The file the Finder writes into a folder someone opens in it, to remember how the window looked. It is data for the
/// Finder alone: nothing that opens a program looks at it.
const FINDER_FILE: &str = ".DS_Store";

/// Why an add-on cannot be used. Fixed codes; the page turns each into a fixed sentence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The manifest is missing a field, has a bad value or is not valid JSON.
    Manifest,
    /// The manifest is for a newer Banana.
    NewerSchema,
    /// The executable is missing, too big, or not inside the add-on's folder.
    Executable,
    /// More add-ons are installed than Banana reads.
    TooMany,
}

impl Problem {
    pub fn code(self) -> &'static str {
        match self {
            Self::Manifest => "manifest",
            Self::NewerSchema => "newerSchema",
            Self::Executable => "executable",
            Self::TooMany => "tooMany",
        }
    }
}

/// One add-on folder as found on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Discovered {
    /// The folder name, which is a valid add-on id.
    pub id: String,
    pub folder: PathBuf,
    pub manifest: Result<Manifest, Problem>,
}

/// The add-ons in `addons_dir`, sorted by id. A missing folder is no add-ons. Folders whose name is not a valid id, and
/// folders without a manifest, are not add-ons and are left out.
pub fn discover(addons_dir: &Path) -> Vec<Discovered> {
    let Ok(entries) = fs::read_dir(addons_dir) else {
        return Vec::new();
    };
    let mut folders: Vec<(String, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let path = entry.path();
            (is_addon_id(&name) && path.join(MANIFEST_FILE).is_file()).then_some((name, path))
        })
        .collect();
    folders.sort();
    folders
        .into_iter()
        .enumerate()
        .map(|(index, (id, folder))| {
            let manifest = if index >= MAX_ADDONS {
                Err(Problem::TooMany)
            } else {
                read_manifest(&folder, &id)
            };
            Discovered {
                id,
                folder,
                manifest,
            }
        })
        .collect()
}

fn read_manifest(folder: &Path, id: &str) -> Result<Manifest, Problem> {
    let path = folder.join(MANIFEST_FILE);
    let size = fs::metadata(&path).map_err(|_| Problem::Manifest)?.len();
    if size > MAX_MANIFEST_BYTES as u64 {
        return Err(Problem::Manifest);
    }
    let bytes = fs::read(&path).map_err(|_| Problem::Manifest)?;
    let manifest = parse_manifest(&bytes, id).map_err(|error| match error {
        ManifestError::NewerSchema => Problem::NewerSchema,
        ManifestError::Invalid => Problem::Manifest,
    })?;
    executable_path(folder, &manifest)?;
    Ok(manifest)
}

/// The executable's full path, checked: after following links it is still a regular file inside the add-on's folder,
/// and not too big. Called at discovery and again right before every start.
pub fn executable_path(folder: &Path, manifest: &Manifest) -> Result<PathBuf, Problem> {
    let root = fs::canonicalize(folder).map_err(|_| Problem::Executable)?;
    let path = fs::canonicalize(folder.join(&manifest.provider.executable))
        .map_err(|_| Problem::Executable)?;
    let meta = fs::metadata(&path).map_err(|_| Problem::Executable)?;
    if path == root
        || !path.starts_with(&root)
        || !meta.is_file()
        || meta.len() > MAX_EXECUTABLE_BYTES
    {
        return Err(Problem::Executable);
    }
    Ok(path)
}

/// One SHA-256 for a whole add-on package, from each file's path inside the folder and its hash. The signed file list
/// and a folder on disk give the same digest only when they hold the same files with the same content. `None` for a path
/// that is not plain names.
pub fn package_digest<'a>(files: impl IntoIterator<Item = (&'a Path, &'a str)>) -> Option<String> {
    let mut sorted = BTreeMap::new();
    for (path, hash) in files {
        let parts: Option<Vec<&str>> = path
            .components()
            .map(|part| match part {
                Component::Normal(name) => name.to_str(),
                _ => None,
            })
            .collect();
        // Lowercase, since Windows does not tell `A` from `a`.
        if sorted
            .insert(parts?.join("/").to_ascii_lowercase(), hash)
            .is_some()
        {
            return None;
        }
    }
    let mut hasher = Sha256::new();
    for (path, hash) in sorted {
        // A NUL cannot be in a path, so no two lists write the same bytes.
        hasher.update(path.as_bytes());
        hasher.update([0]);
        hasher.update(hash.as_bytes());
        hasher.update([0]);
    }
    Some(hex(&hasher.finalize()))
}

/// [`package_digest`] of everything in `folder`, read now. `None` when it cannot be a release: it holds a link of any
/// kind, or more or bigger files than a release may. On a Mac the Finder's `.DS_Store` is left out, or an add-on would stop
/// being the release once someone looked at its folder.
pub fn folder_digest(folder: &Path) -> Option<String> {
    folder_digest_on(cfg!(target_os = "macos"), folder)
}

pub(crate) fn folder_digest_on(mac: bool, folder: &Path) -> Option<String> {
    digest_of(&folder_files_on(mac, folder)?)
}

/// The [`package_digest`] of `files`, as [`folder_files`] read them.
pub(crate) fn digest_of(files: &[(PathBuf, String)]) -> Option<String> {
    package_digest(
        files
            .iter()
            .map(|(path, hash)| (path.as_path(), hash.as_str())),
    )
}

/// Every file in `folder` with its path inside it and its hash, read now. `None` when it cannot be a release. Leaves out
/// what [`folder_digest`] leaves out.
pub(crate) fn folder_files(folder: &Path) -> Option<Vec<(PathBuf, String)>> {
    folder_files_on(cfg!(target_os = "macos"), folder)
}

fn folder_files_on(mac: bool, folder: &Path) -> Option<Vec<(PathBuf, String)>> {
    if !fs::symlink_metadata(folder).ok()?.is_dir() {
        return None;
    }
    let mut files = Vec::new();
    let mut folders = vec![PathBuf::new()];
    let (mut seen, mut bytes) = (0, 0u64);
    while let Some(under) = folders.pop() {
        for entry in fs::read_dir(folder.join(&under)).ok()? {
            let entry = entry.ok()?;
            let path = under.join(entry.file_name());
            let kind = entry.file_type().ok()?;
            // Only a plain file: the Finder makes no folder or link of that name.
            if mac && kind.is_file() && entry.file_name() == FINDER_FILE {
                continue;
            }
            seen += 1;
            if seen > MAX_PACKAGE_ENTRIES {
                return None;
            }
            if kind.is_dir() {
                folders.push(path);
            } else if kind.is_file() && files.len() < MAX_PACKAGE_FILES {
                bytes = bytes.saturating_add(entry.metadata().ok()?.len());
                if bytes > MAX_PACKAGE_BYTES {
                    return None;
                }
                let hash = hash_file(&folder.join(&path)).ok()?;
                files.push((path, hash));
            } else {
                return None;
            }
        }
    }
    Some(files)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The SHA-256 of a file, as lowercase hex. Reads at most [`MAX_EXECUTABLE_BYTES`].
pub fn hash_file(path: &Path) -> std::io::Result<String> {
    let file = fs::File::open(path)?;
    let mut reader = file.take(MAX_EXECUTABLE_BYTES + 1);
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        total += read as u64;
        hasher.update(&buffer[..read]);
    }
    if total > MAX_EXECUTABLE_BYTES {
        return Err(std::io::Error::other("executable too big"));
    }
    Ok(hex(&hasher.finalize()))
}
