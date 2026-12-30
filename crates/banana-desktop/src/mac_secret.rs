//! Secrets on a Mac, where Windows has Credential Manager: one file for each in a folder that its user names, and the random
//! bytes that some are made of.
//!
//! Such a file is not encrypted. Only this user of the Mac can open it, but every program that they run can. The Keychain
//! would ask again after each update while Banana's signature is a temporary one, and would not let the new Banana delete
//! the secret. Once Banana is signed with an Apple certificate, only this file has to change for it.

use crate::config;
use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::{self, ErrorKind, Read, Write},
    os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

/// Room for ten keys of 512 bytes and the newlines between them.
const MAX_BYTES: u64 = 10 * 512 + 9;
/// From `fcntl.h`: a link in place of the file is an error, and a pipe there does not hold Banana up.
const NO_LINK: i32 = 0x0100;
const NO_WAIT: i32 = 0x0004;
/// The random source of macOS.
pub const RANDOM: &str = "/dev/urandom";

/// Banana's data folder, for a secret that is read far from where the folder is known. Unit tests have none, so they never
/// reach the listener's own.
pub fn folder() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(config::app_data_directory(
        &config::base_data_directory()?,
        std::env::var_os("BANANA_DATA_DIR").as_deref(),
        cfg!(feature = "cdp-test"),
    ))
}

/// The file that is written before it takes the place of `path`.
fn part(path: &Path) -> PathBuf {
    path.with_added_extension("part")
}

/// Whether nobody but `user` could have put a key in there or can take it out.
pub fn is_private(file: &Metadata, user: u32) -> bool {
    file.is_file() && file.uid() == user && file.mode() & 0o077 == 0 && file.nlink() == 1
}

/// The number of the user Banana runs as. The standard library has no call for it, but a pipe belongs to who made it.
pub fn user() -> io::Result<u32> {
    let (pipe, _) = io::pipe()?;
    Ok(File::from(std::os::fd::OwnedFd::from(pipe))
        .metadata()?
        .uid())
}

pub fn read(path: &Path) -> io::Result<Option<Zeroizing<Vec<u8>>>> {
    // Left by a Banana that ended while it wrote, and it can hold a key.
    let _ = fs::remove_file(part(path));
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(NO_LINK | NO_WAIT)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    // Asked of the open file, so nothing can take its place in between.
    if !is_private(&file.metadata()?, user()?) {
        return Err(ErrorKind::PermissionDenied.into());
    }
    // Room for all of it, so no copy stays behind where the text would have grown.
    let mut bytes = Zeroizing::new(Vec::with_capacity(MAX_BYTES as usize + 1));
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    Ok(Some(bytes))
}

pub fn write(path: &Path, key: &[u8]) -> io::Result<()> {
    let part = part(path);
    remove(&part)?;
    let written = write_new(&part, key).and_then(|()| fs::rename(&part, path));
    if written.is_err() {
        let _ = fs::remove_file(&part);
    }
    written
}

/// Only this user can open it from its first moment on, and a file that is already there is an error.
fn write_new(part: &Path, key: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(part)?;
    file.write_all(key)?;
    file.sync_all()
}

pub fn delete(path: &Path) -> io::Result<()> {
    let kept = remove(path);
    remove(&part(path)).and(kept)
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        // A read-only folder can still let us empty a private file. Check the open file before changing it.
        Err(error) => {
            let file = OpenOptions::new()
                .write(true)
                .custom_flags(NO_LINK | NO_WAIT)
                .open(path)?;
            if !is_private(&file.metadata()?, user()?) {
                return Err(error);
            }
            file.set_len(0)
        }
        Ok(()) => Ok(()),
    }
}

/// `N` bytes from the random source at `path`. On a Mac `/dev/urandom` is the source that every other call reads too, and it
/// never waits. A plain file in its place is refused, since what it holds can be known.
pub fn random_from<const N: usize>(path: &Path) -> Option<Zeroizing<[u8; N]>> {
    let mut source = File::open(path).ok()?;
    if !source.metadata().ok()?.file_type().is_char_device() {
        return None;
    }
    let mut bytes = Zeroizing::new([0; N]);
    source.read_exact(&mut bytes[..]).ok()?;
    Some(bytes)
}
