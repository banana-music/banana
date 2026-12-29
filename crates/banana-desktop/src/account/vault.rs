//! Where the device key of a Banana account is kept, and the one that waits to be cancelled on the site. This is the only
//! place that knows: Windows Credential Manager, or on a Mac one file for each in Banana's data folder. On a Mac it also
//! keeps, without the key itself, which key was signed out while its file could not be deleted.
//!
//! `mac_secret.rs` says who can open such a file, and why it is not in the Keychain.

#[cfg(target_os = "macos")]
use crate::mac_secret::{delete, read, write};
#[cfg(all(test, target_os = "macos"))]
pub(super) use crate::mac_secret::{is_private, user};
#[cfg(target_os = "macos")]
use std::path::PathBuf;
use std::{io, path::Path};
use zeroize::Zeroizing;

/// The keys of one Banana.
#[derive(Clone, Debug)]
pub struct Vault {
    /// Banana's data folder. Without one there is nowhere to keep a key, so nobody can sign in.
    #[cfg(target_os = "macos")]
    folder: Option<PathBuf>,
}

impl Vault {
    #[cfg(all(test, target_os = "macos"))]
    pub(super) fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    #[cfg(target_os = "macos")]
    pub fn new(data_dir: Option<&Path>) -> Self {
        Self {
            folder: data_dir.map(Path::to_owned),
        }
    }

    #[cfg(not(target_os = "macos"))]
    pub fn new(_data_dir: Option<&Path>) -> Self {
        Self {}
    }

    pub(super) fn read_bytes(&self, target: &str) -> Option<Zeroizing<Vec<u8>>> {
        #[cfg(target_os = "macos")]
        let bytes = read(&self.folder.as_ref()?.join(target)).ok()??;
        #[cfg(not(target_os = "macos"))]
        let bytes = banana_win32::read_generic_credential(target).ok()??;
        Some(bytes)
    }

    /// The key kept as `target`, or `None` when there is none that can be trusted.
    pub fn read(&self, target: &str) -> Option<Zeroizing<String>> {
        let bytes = self.read_bytes(target)?;
        let text = std::str::from_utf8(&bytes).ok()?;
        (!text.is_empty() && text.len() <= 512 && text.bytes().all(|b| b.is_ascii_graphic()))
            .then(|| Zeroizing::new(text.to_owned()))
    }

    /// Keeps `key` as `target` instead of the one there. `comment` is what Windows shows next to it.
    pub fn write(&self, target: &str, comment: &str, key: &str) -> io::Result<()> {
        #[cfg(target_os = "macos")]
        {
            let _ = comment;
            let folder = self.folder.as_ref().ok_or(io::ErrorKind::NotFound)?;
            write(&folder.join(target), key.as_bytes())
        }
        // Unit tests don't reach Credential Manager, so they leave nothing behind.
        #[cfg(not(target_os = "macos"))]
        if cfg!(test) {
            Ok(())
        } else {
            banana_win32::write_generic_credential(target, comment, key.as_bytes())
        }
    }

    /// Deletes the key kept as `target`. After an error it may still be there.
    pub fn delete(&self, target: &str) -> io::Result<()> {
        #[cfg(target_os = "macos")]
        return self
            .folder
            .as_ref()
            .map_or(Ok(()), |folder| delete(&folder.join(target)));
        #[cfg(not(target_os = "macos"))]
        if cfg!(test) {
            Ok(())
        } else {
            banana_win32::delete_generic_credential(target).map(|_| ())
        }
    }
}
