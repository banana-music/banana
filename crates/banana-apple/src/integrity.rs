//! Checks the packaged helper's files before Banana starts them.
//!
//! Packaging writes one line per helper file, `<sha256> <path>`, and compiles that list into Banana
//! (`tools/windows/package.ps1`). [`HelperFiles::verify`] then accepts the helper folder only when it holds exactly those files
//! with exactly those bytes. A file that is missing, changed or added stops the start: Electron loads DLLs and scripts from its
//! own folder, so an added file matters as much as a changed one.
//!
//! The bytes are read once. From then on the files stay open, and Windows lets nothing change them, so a restart of the helper
//! only looks for added files.
//!
//! The check finds a damaged install, a half finished update and a swapped helper. It cannot stop a program that already runs as
//! the same Windows user, because such a program can replace Banana itself. That needs a code signature.

use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// The packaged helper's program, which every list must name. `apps/apple-player/scripts/stage.mjs` gives it this name.
pub const PROGRAM: &str = "BananaMusicPlayer.exe";

/// Every file of the packaged helper with its SHA-256, by path relative to the helper folder, `/` separated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HelperFiles(BTreeMap<String, [u8; 32]>);

/// Why the helper folder was refused. The path is relative to the helper folder, so it is safe for the local log.
#[derive(Debug, thiserror::Error)]
pub enum IntegrityError {
    #[error("{0} is missing")]
    Missing(String),
    #[error("{0} is not the file Banana was built with")]
    Changed(String),
    #[error("{0} does not belong there")]
    Unexpected(String),
    #[error("the app folder is outside the checked folder")]
    AppOutside,
    #[error("{0} could not be read: {1:?}")]
    Unreadable(String, io::ErrorKind),
}

/// The checked files, held open. While this lives, Windows lets no program change, replace or delete them, nor rename a folder
/// above them.
#[derive(Debug, Default)]
pub struct HeldFiles {
    /// Where they were checked.
    folder: PathBuf,
    files: Vec<File>,
}

impl HeldFiles {
    /// Whether these are the files in `folder` and were open all the time since their check. The handles stop answering when
    /// their drive goes away, and the drive can come back with other files. Only Windows protects an open file.
    fn still_hold(&self, folder: &Path) -> bool {
        cfg!(windows)
            && !self.files.is_empty()
            && self.folder == folder
            && self.files.iter().all(|file| file.metadata().is_ok())
    }
}

impl HelperFiles {
    /// Reads the list packaging wrote. `None` for an empty or malformed one: a list that cannot be trusted checks nothing.
    pub fn parse(text: &str) -> Option<Self> {
        let mut files = BTreeMap::new();
        for line in text.lines() {
            let (hash, path) = line.split_once(' ')?;
            if !is_plain_relative(path) || files.insert(path.to_owned(), digest(hash)?).is_some() {
                return None;
            }
        }
        files.contains_key(PROGRAM).then_some(Self(files))
    }

    /// Checks `folder` against the list and returns the open files. Every file is opened first, without sharing write or delete
    /// access, so nothing can swap it between the check and the start. A file added after the check is found at the next start.
    ///
    /// `held` is what the check before this one returned. If those files are open still, their bytes are not read again. A
    /// refused folder is let go, so that it can be repaired.
    pub fn verify(&self, folder: &Path, held: HeldFiles) -> Result<HeldFiles, IntegrityError> {
        let held = if held.still_hold(folder) {
            held
        } else {
            HeldFiles {
                folder: folder.to_owned(),
                files: self.open_and_compare(folder)?,
            }
        };
        self.refuse_extras(folder, "")?;
        Ok(held)
    }

    fn open_and_compare(&self, folder: &Path) -> Result<Vec<File>, IntegrityError> {
        let mut files = Vec::with_capacity(self.0.len());
        for path in self.0.keys() {
            let file = open_locked(&folder.join(path)).map_err(|error| match error.kind() {
                io::ErrorKind::NotFound => IntegrityError::Missing(path.clone()),
                kind => IntegrityError::Unreadable(path.clone(), kind),
            })?;
            files.push(file);
        }
        self.compare_all(&files)?;
        Ok(files)
    }

    /// Reads the open files, which are in the order of the list. The program alone is two thirds of all bytes, so the others are
    /// read on a second thread meanwhile.
    fn compare_all(&self, files: &[File]) -> Result<(), IntegrityError> {
        let (program, others): (Vec<_>, Vec<_>) = self
            .0
            .iter()
            .zip(files)
            .partition(|((path, _), _)| *path == PROGRAM);
        std::thread::scope(|scope| {
            let second = std::thread::Builder::new()
                .name("apple-files".into())
                .spawn_scoped(scope, || compare(&others));
            let program = compare(&program);
            let others = match second {
                Ok(thread) => thread
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
                // No second thread to be had: this one reads them all.
                Err(_) => compare(&others),
            };
            program.and(others)
        })
    }

    fn refuse_extras(&self, folder: &Path, prefix: &str) -> Result<(), IntegrityError> {
        let unreadable =
            |error: io::Error| IntegrityError::Unreadable(format!("{prefix}*"), error.kind());
        for entry in fs::read_dir(folder.join(prefix)).map_err(unreadable)? {
            let entry = entry.map_err(unreadable)?;
            let path = format!("{prefix}{}", entry.file_name().to_string_lossy());
            // A link counts as neither a file nor a folder here, so it is refused and never followed.
            let kind = entry.file_type().map_err(unreadable)?;
            if kind.is_dir() {
                self.refuse_extras(folder, &format!("{path}/"))?;
            } else if !kind.is_file() || !self.0.contains_key(&path) {
                return Err(IntegrityError::Unexpected(path));
            }
        }
        Ok(())
    }
}

fn is_plain_relative(path: &str) -> bool {
    !path.contains(['\\', ':'])
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

fn digest(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0; 32];
    for (byte, at) in out.iter_mut().zip((0..64).step_by(2)) {
        *byte = u8::from_str_radix(&hex[at..at + 2], 16).ok()?;
    }
    Some(out)
}

fn open_locked(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        options.share_mode(FILE_SHARE_READ);
    }
    options.open(path)
}

/// A line of the list with its open file.
type Listed<'a> = ((&'a String, &'a [u8; 32]), &'a File);

/// Reads the files and compares them with the list.
fn compare(files: &[Listed<'_>]) -> Result<(), IntegrityError> {
    let mut buffer = vec![0; 1 << 20];
    for ((path, expected), file) in files {
        let actual = hash(file, &mut buffer)
            .map_err(|error| IntegrityError::Unreadable(path.to_string(), error.kind()))?;
        if actual != **expected {
            return Err(IntegrityError::Changed(path.to_string()));
        }
    }
    Ok(())
}

fn hash(mut file: &File, buffer: &mut [u8]) -> io::Result<[u8; 32]> {
    let mut hasher = Sha256::new();
    loop {
        match file.read(buffer) {
            Ok(0) => return Ok(hasher.finalize().into()),
            Ok(read) => hasher.update(&buffer[..read]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    #[cfg(windows)]
    use std::io::Seek;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A throwaway helper folder.
    pub(crate) struct Folder(pub(crate) PathBuf);

    impl Folder {
        pub(crate) fn new(files: &[(&str, &[u8])]) -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let root = std::env::temp_dir().join(format!(
                "banana-helper-files-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&root);
            for (path, bytes) in files {
                let file = root.join(path);
                fs::create_dir_all(file.parent().expect("parent")).expect("folder");
                fs::write(file, bytes).expect("file");
            }
            Self(root)
        }

        /// The list packaging would write for `paths`, from the files as they are now.
        pub(crate) fn list(&self, paths: &[&str]) -> String {
            paths
                .iter()
                .map(|path| {
                    let bytes = fs::read(self.0.join(path)).expect("listed file");
                    let hex: String = Sha256::digest(bytes)
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect();
                    format!("{hex} {path}\n")
                })
                .collect()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const PATHS: [&str; 3] = ["app/lib/a.js", "app/main.js", PROGRAM];

    fn folder() -> (Folder, HelperFiles) {
        let folder = Folder::new(&[
            (PROGRAM, b"exe"),
            ("app/main.js", b"main"),
            ("app/lib/a.js", b"a"),
        ]);
        let files = HelperFiles::parse(&folder.list(&PATHS)).expect("list");
        (folder, files)
    }

    /// The check before the first start.
    fn check(files: &HelperFiles, folder: &Path) -> Result<HeldFiles, IntegrityError> {
        files.verify(folder, HeldFiles::default())
    }

    #[test]
    fn exactly_the_listed_files_pass() {
        let (folder, files) = folder();
        assert!(check(&files, &folder.0).is_ok());
    }

    #[test]
    fn a_changed_missing_or_added_file_is_refused_by_name() {
        let (folder, files) = folder();
        let main = folder.0.join("app/main.js");
        fs::write(&main, b"mail").expect("same length, other bytes");
        assert!(
            matches!(check(&files, &folder.0), Err(IntegrityError::Changed(p)) if p == "app/main.js")
        );
        fs::remove_file(&main).expect("remove");
        assert!(
            matches!(check(&files, &folder.0), Err(IntegrityError::Missing(p)) if p == "app/main.js")
        );
        fs::write(&main, b"main").expect("restore");
        fs::write(folder.0.join(PROGRAM), b"exf").expect("another program");
        assert!(
            matches!(check(&files, &folder.0), Err(IntegrityError::Changed(p)) if p == PROGRAM)
        );
        fs::write(folder.0.join(PROGRAM), b"exe").expect("restore");
        assert!(check(&files, &folder.0).is_ok(), "a repaired folder passes");
        for added in ["version.dll", "app/lib/b.js"] {
            fs::write(folder.0.join(added), b"x").expect("plant");
            assert!(
                matches!(check(&files, &folder.0), Err(IntegrityError::Unexpected(p)) if p == added),
                "{added}"
            );
            fs::remove_file(folder.0.join(added)).expect("clean");
        }
        assert!(matches!(
            check(&files, &folder.0.join("nowhere")),
            Err(IntegrityError::Missing(_))
        ));
    }

    #[cfg(windows)]
    #[test]
    fn checked_files_cannot_be_changed_until_they_are_let_go() {
        let (folder, files) = folder();
        let main = folder.0.join("app/main.js");
        let held = check(&files, &folder.0).expect("verified");
        assert!(fs::write(&main, b"other").is_err());
        assert!(fs::remove_file(&main).is_err());
        assert!(fs::rename(&main, folder.0.join("moved.js")).is_err());
        // Nor can another folder take the place of one above them.
        assert!(fs::rename(folder.0.join("app"), folder.0.join("moved")).is_err());
        assert!(fs::rename(&folder.0, folder.0.with_extension("moved")).is_err());
        assert_eq!(fs::read(&main).expect("still readable"), b"main");
        drop(held);
        assert!(fs::write(&main, b"other").is_ok());
    }

    /// How many bytes were read from the held files since [`rewind`].
    #[cfg(windows)]
    fn bytes_read(held: &HeldFiles) -> u64 {
        let position = |mut file: &File| file.stream_position().expect("position");
        held.files.iter().map(position).sum()
    }

    #[cfg(windows)]
    fn rewind(held: &HeldFiles) {
        for mut file in &held.files {
            file.rewind().expect("rewind");
        }
    }

    #[cfg(windows)]
    #[test]
    fn files_that_stayed_open_are_not_read_again_but_an_added_one_is_found() {
        let (folder, files) = folder();
        let held = check(&files, &folder.0).expect("verified");
        assert_eq!(bytes_read(&held), 8, "all three files");
        rewind(&held);
        let held = files.verify(&folder.0, held).expect("the next start");
        assert_eq!(bytes_read(&held), 0);
        fs::write(folder.0.join("version.dll"), b"x").expect("plant");
        assert!(
            matches!(files.verify(&folder.0, held), Err(IntegrityError::Unexpected(p)) if p == "version.dll")
        );
        assert!(
            fs::write(folder.0.join("app/main.js"), b"main").is_ok(),
            "let go, so that the folder can be repaired"
        );
    }

    #[cfg(windows)]
    #[test]
    fn files_that_were_not_open_all_the_time_are_read_again() {
        let (first, files) = folder();
        let (second, _) = folder();
        let refused =
            |check: Result<HeldFiles, IntegrityError>| check.expect_err("refused").to_string();
        let changed = "app/main.js is not the file Banana was built with";
        let held = check(&files, &first.0).expect("verified");
        fs::write(second.0.join("app/main.js"), b"mail").expect("other bytes");
        assert_eq!(refused(files.verify(&second.0, held)), changed);

        // A handle that no longer answers, as after its drive was pulled out: the null device has no file information.
        let mut held = check(&files, &first.0).expect("verified");
        let main = files.0.keys().position(|path| path == "app/main.js");
        held.files[main.expect("listed")] = File::open("NUL").expect("the null device");
        fs::write(first.0.join("app/main.js"), b"mail").expect("nothing holds it");
        assert_eq!(refused(files.verify(&first.0, held)), changed);
    }

    #[test]
    fn a_list_that_is_empty_malformed_or_leaves_the_folder_is_no_list() {
        let hash = "ab".repeat(32);
        let exe = format!("{hash} {PROGRAM}\n");
        assert!(HelperFiles::parse(&exe).is_some());
        for bad in [
            String::new(),
            "\n".into(),
            format!("{hash} app/main.js\n"),
            format!("{exe}{exe}"),
            format!("{exe}{hash}\n"),
            format!("{exe}{} a.dll\n", "ab".repeat(31)),
            format!("{exe}{} a.dll\n", "zz".repeat(32)),
            format!("{exe}{hash} ../a.dll\n"),
            format!("{exe}{hash} /a.dll\n"),
            format!("{exe}{hash} app//a.js\n"),
            format!("{exe}{hash} app\\a.js\n"),
            format!("{exe}{hash} C:/a.dll\n"),
        ] {
            assert!(HelperFiles::parse(&bad).is_none(), "{bad:?}");
        }
    }
}
