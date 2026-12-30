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
//! On a Mac the list also has a line `link <path><tab><target>` for each symbolic link, because the frameworks in the helper need
//! some. A link has to be there with exactly that target, and any other link is refused. The Finder's `.DS_Store` files don't
//! count there, or a look into the app with the Finder would stop the helper for good.
//!
//! macOS has nothing like the lock of Windows: an open file can still be changed. So every start reads all bytes again, and two
//! gaps stay open. Between the check and the start, a file can change unseen. And what Electron only reads later, such as the page
//! of the sign-in window or the program of a new renderer, can change while the helper runs, until the next start finds it.
//!
//! The check finds a damaged install, a half finished update and a swapped helper. It cannot stop a program that already runs as
//! the same user, because such a program can replace Banana itself. That needs a code signature. The two gaps on a Mac are open
//! only to such a program too.

use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// The packaged helper's program, which every list must name. `apps/apple-player/scripts/stage.mjs` gives it this name.
#[cfg(not(target_os = "macos"))]
pub const PROGRAM: &str = "BananaMusicPlayer.exe";
/// The same on a Mac, where the whole helper is one app.
#[cfg(target_os = "macos")]
pub const PROGRAM: &str = "BananaMusicPlayer.app/Contents/MacOS/BananaMusicPlayer";

/// The file with most of the bytes: Electron itself, which is the program on Windows and a library beside it on a Mac.
#[cfg(not(target_os = "macos"))]
const LARGEST: &str = PROGRAM;
#[cfg(target_os = "macos")]
const LARGEST: &str = "BananaMusicPlayer.app/Contents/Frameworks/Electron Framework.framework/Versions/A/Electron Framework";

/// How many files are open at once. On Windows it is all of them, because an open file is a locked one. Elsewhere it is few: macOS
/// lets a program it opens have only 256 open files at first, and the helper has more.
const OPEN_AT_ONCE: usize = if cfg!(windows) { usize::MAX } else { 16 };

/// The Finder writes this file into folders that somebody opens with it. Nothing in the helper reads it.
const FINDER_FILE: &str = ".DS_Store";

/// Every file of the packaged helper with its SHA-256, and every link with its target, by path relative to the helper folder, `/`
/// separated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HelperFiles {
    files: BTreeMap<String, [u8; 32]>,
    links: BTreeMap<String, String>,
}

/// The folder that the list is about, by the path of the program in it.
pub(crate) fn folder_of(program: &Path) -> Option<&Path> {
    program
        .ancestors()
        .nth(Path::new(PROGRAM).components().count())
}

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
/// above them. Elsewhere it holds none.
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
        let mut links = BTreeMap::new();
        for line in text.lines() {
            let (hash, path) = line.split_once(' ')?;
            if cfg!(target_os = "macos") && hash == "link" {
                let (path, target) = path.split_once('\t')?;
                // A target without `..` stays inside the folder: the check refuses every folder on the way that is a link.
                if !is_plain_relative(path)
                    || !is_plain_relative(target)
                    || links.insert(path.to_owned(), target.to_owned()).is_some()
                {
                    return None;
                }
                continue;
            }
            if !is_plain_relative(path) || files.insert(path.to_owned(), digest(hash)?).is_some() {
                return None;
            }
        }
        files.contains_key(PROGRAM).then_some(Self { files, links })
    }

    /// Checks `folder` against the list and returns the open files. On Windows every file is opened first, without sharing write or
    /// delete access, so nothing can swap it between the check and the start. A file added after the check is found at the next
    /// start.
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
        self.compare_links(folder)?;
        self.refuse_extras(folder, "")?;
        Ok(held)
    }

    fn open_and_compare(&self, folder: &Path) -> Result<Vec<File>, IntegrityError> {
        let listed: Vec<_> = self.files.iter().collect();
        let mut held = Vec::new();
        for some in listed.chunks(OPEN_AT_ONCE) {
            let mut files = Vec::with_capacity(some.len());
            for (path, _) in some {
                let file = open_locked(&folder.join(path)).map_err(|error| match error.kind() {
                    io::ErrorKind::NotFound => IntegrityError::Missing(path.to_string()),
                    kind => IntegrityError::Unreadable(path.to_string(), kind),
                })?;
                files.push(file);
            }
            Self::compare_all(some, &files)?;
            if cfg!(windows) {
                held = files;
            }
        }
        Ok(held)
    }

    /// Reads the open files of `listed`, which are in the same order. One of them alone is most of the bytes, so the others are
    /// read on a second thread meanwhile.
    fn compare_all(listed: &[(&String, &[u8; 32])], files: &[File]) -> Result<(), IntegrityError> {
        let (largest, others): (Vec<_>, Vec<_>) = listed
            .iter()
            .copied()
            .zip(files)
            .partition(|((path, _), _)| *path == LARGEST);
        std::thread::scope(|scope| {
            let second = std::thread::Builder::new()
                .name("apple-files".into())
                .spawn_scoped(scope, || compare(&others));
            let largest = compare(&largest);
            let others = match second {
                Ok(thread) => thread
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
                // No second thread to be had: this one reads them all.
                Err(_) => compare(&others),
            };
            largest.and(others)
        })
    }

    fn compare_links(&self, folder: &Path) -> Result<(), IntegrityError> {
        for (path, target) in &self.links {
            match fs::read_link(folder.join(path)) {
                Ok(found) if found == Path::new(target) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    return Err(IntegrityError::Missing(path.clone()));
                }
                // A file or a folder in the place of a link gives `InvalidInput`.
                Err(error) if error.kind() != io::ErrorKind::InvalidInput => {
                    return Err(IntegrityError::Unreadable(path.clone(), error.kind()));
                }
                _ => return Err(IntegrityError::Changed(path.clone())),
            }
        }
        Ok(())
    }

    fn refuse_extras(&self, folder: &Path, prefix: &str) -> Result<(), IntegrityError> {
        let unreadable =
            |error: io::Error| IntegrityError::Unreadable(format!("{prefix}*"), error.kind());
        for entry in fs::read_dir(folder.join(prefix)).map_err(unreadable)? {
            let entry = entry.map_err(unreadable)?;
            let path = format!("{prefix}{}", entry.file_name().to_string_lossy());
            // A link counts as neither a file nor a folder here, so it is never followed, and refused unless it is on the list.
            let kind = entry.file_type().map_err(unreadable)?;
            if kind.is_dir() {
                self.refuse_extras(folder, &format!("{path}/"))?;
                continue;
            }
            if cfg!(target_os = "macos") && kind.is_file() && entry.file_name() == FINDER_FILE {
                continue;
            }
            let listed = if kind.is_symlink() {
                self.links.contains_key(&path)
            } else {
                kind.is_file() && self.files.contains_key(&path)
            };
            if !listed {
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
        let main = files.files.keys().position(|path| path == "app/main.js");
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

    #[cfg(not(windows))]
    #[test]
    fn without_a_lock_every_start_reads_all_files_again_and_holds_none() {
        let names: Vec<String> = (0..=OPEN_AT_ONCE).map(|n| format!("app/{n:02}")).collect();
        let mut wanted: Vec<(&str, &[u8])> = vec![(PROGRAM, b"exe")];
        wanted.extend(names.iter().map(|name| (name.as_str(), &b"a"[..])));
        let paths: Vec<&str> = wanted.iter().map(|(path, _)| *path).collect();
        let folder = Folder::new(&wanted);
        let files = HelperFiles::parse(&folder.list(&paths)).expect("list");
        let mut held = check(&files, &folder.0).expect("verified");
        assert!(held.files.is_empty());
        // The first and the last, which are not open at the same time.
        for name in [&names[0], &names[OPEN_AT_ONCE]] {
            fs::write(folder.0.join(name), b"b").expect("nothing locks it");
            assert!(
                matches!(files.verify(&folder.0, held), Err(IntegrityError::Changed(p)) if p == *name)
            );
            fs::write(folder.0.join(name), b"a").expect("repair");
            held = files
                .verify(&folder.0, HeldFiles::default())
                .expect("repaired");
        }
    }

    #[test]
    fn the_folder_of_the_list_is_found_from_the_program() {
        let folder = Path::new("Banana").join("apple-player");
        assert_eq!(folder_of(&folder.join(PROGRAM)), Some(folder.as_path()));
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn only_a_list_for_a_mac_names_links() {
        let list = format!("{} {PROGRAM}\n", "ab".repeat(32));
        assert!(HelperFiles::parse(&format!("{list}link a\tb\n")).is_none());
    }

    #[test]
    fn only_on_a_mac_the_finders_file_is_not_an_added_one() {
        let (folder, files) = folder();
        for path in [".DS_Store", "app/.DS_Store"] {
            fs::write(folder.0.join(path), b"Bud1").expect("plant");
            let found = check(&files, &folder.0)
                .map(|_| ())
                .map_err(|error| error.to_string());
            let expected = if cfg!(target_os = "macos") {
                Ok(())
            } else {
                Err(format!("{path} does not belong there"))
            };
            assert_eq!(found, expected);
            fs::remove_file(folder.0.join(path)).expect("clean");
        }
        for path in [".ds_store", ".DS_Store2", "._.DS_Store", "app/DS_Store"] {
            fs::write(folder.0.join(path), b"Bud1").expect("plant");
            let error = check(&files, &folder.0).expect_err("another name");
            assert_eq!(error.to_string(), format!("{path} does not belong there"));
            fs::remove_file(folder.0.join(path)).expect("clean");
        }
        // A folder with that name hides nothing either.
        fs::create_dir(folder.0.join(".DS_Store")).expect("folder");
        fs::write(folder.0.join(".DS_Store/a.js"), b"x").expect("plant");
        let error = check(&files, &folder.0).expect_err("a file in it");
        assert_eq!(error.to_string(), ".DS_Store/a.js does not belong there");
    }

    #[cfg(target_os = "macos")]
    mod links {
        use super::*;
        use std::os::unix::fs::symlink;

        const CODE: &str = "F.framework/Versions/A/F";
        const CURRENT: &str = "F.framework/Versions/Current";
        const SHORT: &str = "F.framework/F";

        /// A helper with a framework laid out as Apple's tools do it.
        fn framework() -> (Folder, HelperFiles) {
            let folder = Folder::new(&[(PROGRAM, b"exe"), (CODE, b"code"), ("app/main.js", b"a")]);
            symlink("A", folder.0.join(CURRENT)).expect("link");
            symlink("Versions/Current/F", folder.0.join(SHORT)).expect("link");
            let list = folder.list(&[CODE, PROGRAM, "app/main.js"])
                + &format!("link {SHORT}\tVersions/Current/F\nlink {CURRENT}\tA\n");
            let files = HelperFiles::parse(&list).expect("list");
            (folder, files)
        }

        fn refused(files: &HelperFiles, folder: &Folder) -> String {
            check(files, &folder.0).expect_err("refused").to_string()
        }

        #[test]
        fn the_listed_links_pass_and_no_other() {
            let (folder, files) = framework();
            assert!(check(&files, &folder.0).is_ok());
            for target in ["A", "Versions", "/tmp", "nowhere"] {
                symlink(target, folder.0.join("F.framework/G")).expect("plant");
                assert_eq!(
                    refused(&files, &folder),
                    "F.framework/G does not belong there",
                    "{target}"
                );
                fs::remove_file(folder.0.join("F.framework/G")).expect("clean");
            }
        }

        #[test]
        fn a_link_with_the_name_of_the_finders_file_is_refused() {
            let (folder, files) = framework();
            for target in ["app/main.js", "app", "/tmp", "nowhere"] {
                symlink(target, folder.0.join(".DS_Store")).expect("plant");
                assert_eq!(
                    refused(&files, &folder),
                    ".DS_Store does not belong there",
                    "{target}"
                );
                fs::remove_file(folder.0.join(".DS_Store")).expect("clean");
            }
        }

        #[test]
        fn a_link_that_is_gone_or_leads_elsewhere_is_refused() {
            let (folder, files) = framework();
            let short = folder.0.join(SHORT);
            let outside = Folder::new(&[("F", b"code")]);
            let changed = format!("{SHORT} is not the file Banana was built with");
            // The same bytes at the end of the link don't help: inside, outside, or with a longer way to the same file.
            for target in [
                Path::new("Versions/A/F"),
                Path::new("../F.framework/Versions/Current/F"),
                &outside.0.join("F"),
            ] {
                fs::remove_file(&short).expect("the old link");
                symlink(target, &short).expect("another target");
                assert_eq!(refused(&files, &folder), changed, "{}", target.display());
            }
            fs::remove_file(&short).expect("the link");
            assert_eq!(refused(&files, &folder), format!("{SHORT} is missing"));
            fs::write(&short, b"code").expect("a file in its place");
            assert_eq!(refused(&files, &folder), changed);
            fs::remove_file(&short).expect("the file");
            symlink("Versions/Current/F", &short).expect("repair");
            assert!(check(&files, &folder.0).is_ok(), "a repaired folder passes");
        }

        #[test]
        fn a_file_or_folder_replaced_by_a_link_to_the_same_bytes_is_refused() {
            for (moved, name) in [("app/main.js", "main.js"), ("app", "app"), (CODE, "F")] {
                let (folder, files) = framework();
                let outside = Folder::new(&[("keep", b"")]);
                fs::rename(folder.0.join(moved), outside.0.join(name)).expect("move out");
                symlink(outside.0.join(name), folder.0.join(moved)).expect("link back");
                assert_eq!(
                    refused(&files, &folder),
                    format!("{moved} does not belong there")
                );
            }
        }

        #[test]
        fn a_list_whose_links_are_malformed_or_leave_the_folder_is_no_list() {
            let list = format!("{} {PROGRAM}\n", "ab".repeat(32));
            assert!(HelperFiles::parse(&format!("{list}link a\tb/c\n")).is_some());
            for bad in [
                "link a",
                "link a b",
                "link \tb",
                "link a\t",
                "link a\t/b",
                "link a\t../b",
                "link a\tb/../../c",
                "link ../a\tb",
                "link /a\tb",
                "link a\tb\nlink a\tc",
            ] {
                assert!(
                    HelperFiles::parse(&format!("{list}{bad}\n")).is_none(),
                    "{bad:?}"
                );
            }
        }
    }
}
