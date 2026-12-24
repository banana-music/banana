//! File-backed persistence: an atomic backend for the preference document and
//! the saved library folders in their own file.
//!
//! Preferences never hold library data, so the folders live in `library.json`.

use crate::prefs::{MAX_PREFS_BYTES, PrefsBackend, PrefsWarning};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// A document stored in one file. Writes go to `<name>.tmp` first, are
/// flushed to disk, then renamed over the real file, so a crash leaves either
/// the old document or the new one.
#[derive(Clone, Debug)]
pub struct FileBackend {
    path: PathBuf,
    max_bytes: usize,
}

impl FileBackend {
    /// A backend for the preference document (`MAX_PREFS_BYTES` on read).
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self::with_max_bytes(path, MAX_PREFS_BYTES)
    }

    pub fn with_max_bytes(path: impl Into<PathBuf>, max_bytes: usize) -> Self {
        Self {
            path: path.into(),
            max_bytes,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn remove(&self) -> io::Result<()> {
        match fs::remove_file(&self.path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }

    /// Copies a file that could not be used to `<name>.damaged`, replacing an older copy, before the defaults are saved
    /// over it. The file itself stays, so the next start still finds it and does not take it for a first start. One
    /// over 16 times the size limit is not copied.
    pub fn keep_damaged_copy(&self) -> io::Result<()> {
        if fs::metadata(&self.path)?.len() > (self.max_bytes as u64).saturating_mul(16) {
            return Err(io::Error::other("too large to keep"));
        }
        let mut name = self.path.file_name().unwrap_or_default().to_owned();
        name.push(".damaged");
        fs::copy(&self.path, self.path.with_file_name(name)).map(|_| ())
    }

    fn temp_path(&self) -> PathBuf {
        let mut name = self.path.file_name().unwrap_or_default().to_owned();
        name.push(".tmp");
        self.path.with_file_name(name)
    }
}

impl PrefsBackend for FileBackend {
    /// `Ok(None)` when the file does not exist. At most `max_bytes + 1` bytes
    /// are read, so an oversize file is reported as oversize without being
    /// loaded whole.
    fn read(&self) -> io::Result<Option<Vec<u8>>> {
        let file = match fs::File::open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let mut bytes = Vec::new();
        file.take(self.max_bytes as u64 + 1)
            .read_to_end(&mut bytes)?;
        Ok(Some(bytes))
    }

    fn write_atomic(&mut self, bytes: &[u8]) -> io::Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let temp = self.temp_path();
        let result = write_then_rename(&temp, &self.path, bytes);
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result
    }
}

fn write_then_rename(temp: &Path, target: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::File::create(temp)?;
    file.write_all(bytes)?;
    file.flush()?;
    file.sync_all()?;
    drop(file);
    fs::rename(temp, target)
}

/// At most this many folders are kept.
pub const MAX_LIBRARY_ROOTS: usize = 16;
/// Longest folder path in bytes.
pub const MAX_ROOT_BYTES: usize = 1024;
/// Hard cap on the stored folders document in bytes.
pub const MAX_ROOTS_FILE_BYTES: usize = 32_768;

/// The folders the listener added. Paths stay on the host: the page only ever
/// sees them as display text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LibraryRoots {
    pub schema: u16,
    pub roots: Vec<String>,
}

impl Default for LibraryRoots {
    fn default() -> Self {
        Self {
            schema: 1,
            roots: Vec::new(),
        }
    }
}

impl LibraryRoots {
    /// True when the list is within the caps.
    pub fn within_caps(&self) -> bool {
        self.roots.len() <= MAX_LIBRARY_ROOTS
            && self
                .roots
                .iter()
                .all(|root| !root.is_empty() && root.len() <= MAX_ROOT_BYTES)
    }
}

/// A backend for `library.json`, with its own size cap.
pub fn roots_backend(path: impl Into<PathBuf>) -> FileBackend {
    FileBackend::with_max_bytes(path, MAX_ROOTS_FILE_BYTES)
}

/// A missing file gives the empty list. An unreadable, oversize, garbled,
/// wrong-schema or over-cap file gives the empty list and a warning.
pub fn load_roots(b: &dyn PrefsBackend) -> (LibraryRoots, Option<PrefsWarning>) {
    let defaults = LibraryRoots::default();
    let reset = |defaults| (defaults, Some(PrefsWarning::ResetToDefaults));
    match b.read() {
        Ok(None) => (defaults, None),
        Ok(Some(bytes)) if bytes.len() > MAX_ROOTS_FILE_BYTES => reset(defaults),
        Ok(Some(bytes)) => match serde_json::from_slice::<LibraryRoots>(&bytes) {
            Ok(roots) if roots.schema == 1 && roots.within_caps() => (roots, None),
            _ => reset(defaults),
        },
        Err(_) => reset(defaults),
    }
}

/// Writes the folders atomically. A list over the caps is refused.
pub fn save_roots(b: &mut dyn PrefsBackend, roots: &LibraryRoots) -> io::Result<()> {
    let normalized = LibraryRoots {
        schema: 1,
        roots: roots.roots.clone(),
    };
    if !normalized.within_caps() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "library folders exceed their limits",
        ));
    }
    let bytes = serde_json::to_vec(&normalized).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "library folders could not be encoded",
        )
    })?;
    if bytes.len() > MAX_ROOTS_FILE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "library folders exceed the size limit",
        ));
    }
    b.write_atomic(&bytes)
}
