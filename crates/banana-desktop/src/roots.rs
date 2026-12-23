//! Checks for a folder the user picked as a music root.
//!
//! The picker returns whatever the user chose. Before it reaches
//! `library.json` the path must be a plain absolute folder that exists, fit the
//! store's caps, and not overlap a root that is already listed. Overlap is
//! rejected in both directions (never merged or rewritten silently), so the user
//! sees why nothing changed and the scanner never walks one file twice.

use banana_store::{MAX_LIBRARY_ROOTS, MAX_ROOT_BYTES};
use std::path::{Component, Path, PathBuf};

pub const MAX_ROOTS: usize = MAX_LIBRARY_ROOTS;

/// Why a picked folder was not added. Display text is the page's to write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootError {
    /// Not an absolute path, or it contains `.` or `..` parts.
    NotAbsolute,
    /// Not valid text, empty, or longer than the store allows.
    BadText,
    /// Missing, or not a folder.
    NotADirectory,
    /// Already listed, or inside a listed root.
    AlreadyCovered,
    /// A listed root is inside this folder.
    CoversExisting,
    /// The list already holds [`MAX_ROOTS`] roots.
    TooMany,
}

impl From<RootError> for banana_ipc::FolderRefusal {
    fn from(error: RootError) -> Self {
        match error {
            RootError::AlreadyCovered => Self::AlreadyListed,
            RootError::CoversExisting => Self::ContainsListed,
            RootError::NotADirectory => Self::NotAFolder,
            RootError::TooMany => Self::ListFull,
            RootError::NotAbsolute | RootError::BadText => Self::BadPath,
        }
    }
}

/// Validates `candidate` against the roots already saved (`existing`, as stored
/// in `library.json`). On success returns the text to append: the same folder
/// without a trailing separator.
pub fn validate_new_root(existing: &[String], candidate: &Path) -> Result<String, RootError> {
    if !candidate.is_absolute()
        || candidate
            .components()
            .any(|part| matches!(part, Component::CurDir | Component::ParentDir))
    {
        return Err(RootError::NotAbsolute);
    }
    // Rebuilding from components drops a trailing separator: `C:\Music\` is `C:\Music`.
    let clean: PathBuf = candidate.components().collect();
    let text = clean.to_str().ok_or(RootError::BadText)?;
    if text.is_empty() || text.len() > MAX_ROOT_BYTES {
        return Err(RootError::BadText);
    }
    // `symlink_metadata` does not follow links: a symlink or a Windows junction
    // is not a folder here, as in the scanner, which refuses link roots.
    if !std::fs::symlink_metadata(&clean)
        .is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink())
    {
        return Err(RootError::NotADirectory);
    }

    let wanted = parts(&clean);
    for root in existing {
        let listed = parts(Path::new(root));
        if starts_with(&wanted, &listed) {
            return Err(RootError::AlreadyCovered);
        }
        if starts_with(&listed, &wanted) {
            return Err(RootError::CoversExisting);
        }
    }
    if existing.len() >= MAX_ROOTS {
        return Err(RootError::TooMany);
    }
    Ok(text.to_owned())
}

/// Path parts compared without case, as Windows file names are.
fn parts(path: &Path) -> Vec<String> {
    path.components()
        .map(|part| part.as_os_str().to_string_lossy().to_lowercase())
        .collect()
}

fn starts_with(path: &[String], prefix: &[String]) -> bool {
    path.len() >= prefix.len() && path[..prefix.len()] == *prefix
}
