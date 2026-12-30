//! Where the device key of a Banana account is kept, and the one that waits to be cancelled on the site. This is the only
//! place that knows: Windows Credential Manager, or on a Mac one file for each in Banana's data folder. On a Mac it also
//! keeps, without the key itself, which key was signed out while its file could not be deleted.
//!
//! `mac_secret.rs` says who can open such a file, and why it is not in the Keychain.

#[cfg(all(test, target_os = "macos"))]
pub(super) use crate::mac_secret::is_private;
#[cfg(target_os = "macos")]
pub(super) use crate::mac_secret::user;
#[cfg(target_os = "macos")]
use crate::mac_secret::{delete, read, write};
#[cfg(target_os = "macos")]
use std::{
    fs::OpenOptions,
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::PathBuf,
};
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

    /// What is kept as `target` when [`Self::read_bytes`] refuses it only because others on this Mac can open the file.
    /// Somebody else may have changed it, so a key in there is good for cancelling it on the site and nothing else.
    pub(super) fn read_open(&self, target: &str) -> Option<Zeroizing<Vec<u8>>> {
        #[cfg(target_os = "macos")]
        return open_to_others(&self.folder.as_ref()?.join(target));
        // Credential Manager has no such state.
        #[cfg(not(target_os = "macos"))]
        {
            let _ = target;
            None
        }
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

/// What is in a plain file of this user's, with this one name, that others can open. A link, a file of somebody else or one
/// with a second name is not Banana's to delete, so it is neither read nor touched.
#[cfg(target_os = "macos")]
fn open_to_others(path: &Path) -> Option<Zeroizing<Vec<u8>>> {
    // From `fcntl.h`, as in `mac_secret.rs`: a link in place of the file is an error, and a pipe there does not hold Banana up.
    const NO_LINK: i32 = 0x0100;
    const NO_WAIT: i32 = 0x0004;
    /// Room for nine keys of 512 bytes, one on each line.
    const MOST_BYTES: usize = 9 * 513;
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(NO_LINK | NO_WAIT)
        .open(path)
        .ok()?;
    let seen = file.metadata().ok()?;
    if !(seen.is_file()
        && seen.uid() == user().ok()?
        && seen.nlink() == 1
        && seen.mode() & 0o077 != 0)
    {
        return None;
    }
    let mut bytes = Zeroizing::new(Vec::with_capacity(MOST_BYTES));
    file.take(MOST_BYTES as u64).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}
