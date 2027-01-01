//! Where the device key of a Banana account is kept, and the one that waits to be cancelled on the site. This is the only
//! place that knows: Windows Credential Manager, or on a Mac one file for each in a folder of their own. On a Mac it also
//! keeps, without the key itself, which key was signed out while its file could not be deleted.
//!
//! `own_folder.rs` has the folder. `mac_secret.rs` says who can open such a file, and why it is not in the Keychain.

#[cfg(target_os = "macos")]
use super::own_folder::OwnFolder;
#[cfg(all(test, target_os = "macos"))]
pub(super) use crate::mac_secret::is_private;
#[cfg(target_os = "macos")]
pub(super) use crate::mac_secret::user;
#[cfg(target_os = "macos")]
use crate::mac_secret::{delete, read, write_moved};
#[cfg(target_os = "macos")]
use std::{
    fs::OpenOptions,
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
};
use std::{io, path::Path};
use zeroize::Zeroizing;

/// The keys of one Banana.
#[derive(Clone, Debug)]
pub struct Vault {
    /// The folder of its files. Without one there is nowhere to keep a key, so nobody can sign in.
    #[cfg(target_os = "macos")]
    folder: Option<OwnFolder>,
}

impl Vault {
    #[cfg(all(test, target_os = "macos"))]
    pub(super) fn folder(&self) -> Option<&Path> {
        self.folder.as_ref().map(OwnFolder::data_dir)
    }

    #[cfg(all(test, target_os = "macos"))]
    pub(super) fn with(folder: OwnFolder) -> Self {
        Self {
            folder: Some(folder),
        }
    }

    #[cfg(target_os = "macos")]
    pub fn new(data_dir: Option<&Path>) -> Self {
        Self {
            folder: data_dir.map(OwnFolder::new),
        }
    }

    #[cfg(not(target_os = "macos"))]
    pub fn new(_data_dir: Option<&Path>) -> Self {
        Self {}
    }

    /// Sees to where the keys are kept, when Banana opens. Credential Manager needs nothing.
    pub(super) fn check(&self) {
        #[cfg(target_os = "macos")]
        if let Some(folder) = &self.folder {
            folder.check();
        }
    }

    /// Gets the place for a key ready before there is one. When that fails, [`Self::write`] says so.
    pub(super) fn prepare(&self) {
        #[cfg(target_os = "macos")]
        if let Some(folder) = &self.folder {
            let _ = folder.ready();
        }
    }

    /// The same for a key that is about to come, with the wait for Time Machine. Not for the core.
    pub(super) fn prepare_and_wait(&self) {
        #[cfg(target_os = "macos")]
        if let Some(folder) = &self.folder {
            folder.ask_time_machine_first();
        }
    }

    pub(super) fn read_bytes(&self, target: &str) -> Option<Zeroizing<Vec<u8>>> {
        #[cfg(target_os = "macos")]
        let bytes = read(&self.folder.as_ref()?.path().ok()?.join(target)).ok()??;
        #[cfg(not(target_os = "macos"))]
        let bytes = banana_win32::read_generic_credential(target).ok()??;
        Some(bytes)
    }

    /// What is kept as `target` when [`Self::read_bytes`] refuses it only because others on this Mac can open the file.
    /// Somebody else may have changed it, so a key in there is good for cancelling it on the site and nothing else.
    pub(super) fn read_open(&self, target: &str) -> Option<Zeroizing<Vec<u8>>> {
        #[cfg(target_os = "macos")]
        return open_to_others(&self.folder.as_ref()?.path().ok()?.join(target));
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

    /// Keeps `key`, which signs in, as `target` instead of the one there. `comment` is what Windows shows next to it. On a Mac
    /// it is an error when the folder can't be closed to others. The file does not take over an access list that the folder
    /// gets after that, unless there is no other way to make it. Another folder that takes its place until the file is there
    /// gets no key.
    pub fn write(&self, target: &str, comment: &str, key: &str) -> io::Result<()> {
        #[cfg(target_os = "macos")]
        {
            let _ = comment;
            let folder = self.folder.as_ref().ok_or(io::ErrorKind::NotFound)?;
            let (place, seen) = folder.ready_for_key()?;
            write_to(folder, &place.join(target), key, || {
                folder.still(&place, seen)
            })
        }
        // Unit tests don't reach Credential Manager, so they leave nothing behind.
        #[cfg(not(target_os = "macos"))]
        if cfg!(test) {
            Ok(())
        } else {
            banana_win32::write_generic_credential(target, comment, key.as_bytes())
        }
    }

    /// Keeps what a sign-out leaves: the keys that wait to be cancelled, or the note about one that could not be deleted. On a
    /// Mac also in a folder that can't be closed, so no key is forgotten before the site has cancelled it. The file does not
    /// take over who else that folder's access list lets in, unless there is no other way to keep it.
    pub(super) fn write_for_sign_out(
        &self,
        target: &str,
        comment: &str,
        text: &str,
    ) -> io::Result<()> {
        #[cfg(target_os = "macos")]
        {
            let _ = comment;
            let folder = self.folder.as_ref().ok_or(io::ErrorKind::NotFound)?;
            // No second look: a waiting key that is not kept is lost.
            write_to(
                folder,
                &folder.for_sign_out()?.join(target),
                text,
                || Ok(()),
            )
        }
        #[cfg(not(target_os = "macos"))]
        self.write(target, comment, text)
    }

    /// Deletes the key kept as `target`. After an error it may still be there.
    pub fn delete(&self, target: &str) -> io::Result<()> {
        #[cfg(target_os = "macos")]
        {
            let Some(own) = &self.folder else {
                return Ok(());
            };
            match own.path() {
                Ok(folder) => {
                    own.unlock(&folder);
                    delete(&folder.join(target))
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error),
            }
        }
        #[cfg(not(target_os = "macos"))]
        if cfg!(test) {
            Ok(())
        } else {
            banana_win32::delete_generic_credential(target).map(|_| ())
        }
    }
}

/// Writes `text` to the file at `path` in `own`, made outside that folder when that works. `check` is asked once the file is
/// there, still empty.
#[cfg(target_os = "macos")]
fn write_to(
    own: &OwnFolder,
    path: &Path,
    text: &str,
    check: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let temp = own.temp().ok();
    write_moved(path, text.as_bytes(), temp.as_deref(), own.rename(), check)
}

/// What is in a plain file of this user's, with this one name, that others can open. A link, a file of somebody else or one
/// with a second name is not Banana's to delete, so it is neither read nor touched.
#[cfg(target_os = "macos")]
fn open_to_others(path: &Path) -> Option<Zeroizing<Vec<u8>>> {
    // From `fcntl.h`, as in `mac_secret.rs`: a link in place of the file is an error, and a pipe there does not hold Banana up.
    const NO_LINK: i32 = 0x0100;
    const NO_WAIT: i32 = 0x0004;
    /// Room for ten keys of 512 bytes, one on each line.
    const MOST_BYTES: usize = 10 * 513;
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
