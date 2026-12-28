//! Keeps one copy of Banana per data folder on macOS.
//!
//! The Finder and the Dock bring a running app forward instead of opening it twice. A second copy can still start from a
//! terminal or from another place on the disk, and two copies would save over each other's settings and library.

use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io,
    path::Path,
};

/// The file in the data folder that carries the lock. It stays empty and is never deleted: with its name free, a second
/// copy would make a new file and lock that one while the first copy still holds the old one.
const LOCK_FILE: &str = "banana.lock";

/// The hold on a data folder. Keep it until Banana ends: dropping it lets the next copy in. The system also frees the
/// lock when the process ends in any other way, so a crash never keeps Banana from starting again.
#[derive(Debug)]
pub struct SingleCopy {
    file: File,
}

impl Drop for SingleCopy {
    /// Closing the file is not enough. A program that Banana is just starting has a copy of every open file until it runs,
    /// and the lock would last as long as that copy.
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

/// Takes the lock of `data_dir`, and makes the folder if it is missing. `None` means that another copy holds the lock.
/// Every other failure is an error, so a folder Banana cannot write to never passes for a second copy.
pub fn acquire(data_dir: &Path) -> io::Result<Option<SingleCopy>> {
    fs::create_dir_all(data_dir)?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(data_dir.join(LOCK_FILE))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(SingleCopy { file })),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs::Permissions,
        os::unix::fs::{MetadataExt, PermissionsExt},
        path::PathBuf,
        process::Command,
    };

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("banana-lock-{}-{tag}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_second_copy_does_not_get_the_lock() {
        let scratch = Scratch::new("second");
        let first = acquire(&scratch.0).unwrap();
        assert!(first.is_some());
        assert!(acquire(&scratch.0).unwrap().is_none());
        // The copy that was turned away takes nothing from the one that runs.
        assert!(acquire(&scratch.0).unwrap().is_none());
    }

    #[test]
    fn the_next_copy_gets_the_lock_once_the_first_lets_go() {
        let scratch = Scratch::new("next");
        let first = acquire(&scratch.0).unwrap();
        assert!(acquire(&scratch.0).unwrap().is_none());
        drop(first);
        assert!(acquire(&scratch.0).unwrap().is_some());
    }

    /// `try_clone` makes the same kind of copy that a program has while it starts.
    #[test]
    fn letting_go_frees_the_lock_even_while_a_copy_of_its_file_is_open() {
        let scratch = Scratch::new("copied");
        let first = acquire(&scratch.0).unwrap().unwrap();
        let copy = first.file.try_clone().unwrap();
        drop(first);
        assert!(acquire(&scratch.0).unwrap().is_some());
        drop(copy);
    }

    #[test]
    fn two_data_folders_have_a_lock_each() {
        let (one, other) = (Scratch::new("one"), Scratch::new("other"));
        let first = acquire(&one.0).unwrap();
        let second = acquire(&other.0).unwrap();
        assert!(first.is_some() && second.is_some());
    }

    #[test]
    fn a_missing_folder_is_made() {
        let scratch = Scratch::new("missing");
        let data_dir = scratch.0.join("Application Support").join("Banana");
        assert!(acquire(&data_dir).unwrap().is_some());
        assert!(data_dir.join(LOCK_FILE).is_file());
    }

    #[test]
    fn the_lock_file_stays_and_no_other_file_changes() {
        let scratch = Scratch::new("files");
        let lock = scratch.0.join(LOCK_FILE);
        fs::write(scratch.0.join("prefs.json"), "{}").unwrap();
        // Banana writes nothing here. Text that is already in the file shows that it does not empty it either.
        fs::write(&lock, "kept").unwrap();
        let file = fs::metadata(&lock).unwrap().ino();

        for _ in 0..2 {
            drop(acquire(&scratch.0).unwrap().unwrap());
            assert_eq!(fs::metadata(&lock).unwrap().ino(), file);
        }
        assert_eq!(fs::read_to_string(&lock).unwrap(), "kept");
        assert_eq!(
            fs::read_to_string(scratch.0.join("prefs.json")).unwrap(),
            "{}"
        );
        assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 2);
    }

    #[test]
    fn a_folder_banana_may_not_write_to_is_an_error() {
        let scratch = Scratch::new("denied");
        fs::set_permissions(&scratch.0, Permissions::from_mode(0o500)).unwrap();
        let refused = acquire(&scratch.0);
        fs::set_permissions(&scratch.0, Permissions::from_mode(0o700)).unwrap();
        assert_eq!(refused.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    }

    /// The system locks files only, so it refuses a named pipe, and not because somebody else holds it.
    #[test]
    fn a_lock_the_system_cannot_give_is_an_error() {
        let scratch = Scratch::new("pipe");
        let _guard = banana_win32::spawn_guard();
        let made = Command::new("/usr/bin/mkfifo")
            .arg(scratch.0.join(LOCK_FILE))
            .status()
            .unwrap();
        assert!(made.success());
        assert!(acquire(&scratch.0).is_err());
    }
}
