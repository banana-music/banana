//! Opening Banana when the listener logs in to the Mac: one file in `~/Library/LaunchAgents`, as the host's
//! [`StartupRegistration`].
//!
//! macOS reads that folder at every login and opens what the files name. Nothing is saved in preferences, so a file that is
//! gone, or that another tool changed, is not shown as on. What this can't see is Banana switched off in System Settings:
//! macOS keeps that in a place of its own and leaves the file alone.
//!
//! Apple's newer way, `SMAppService`, is tied to the signature. Without a certificate every build has another one, and macOS
//! would take each update for a new app.

use banana_host::StartupRegistration;
use banana_store::{FileBackend, PrefsBackend};
use std::{
    env, fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

/// The job's name in macOS, and the name of the file. It is the identifier of `Banana.app` in `tools/macos/package.sh`.
pub const LABEL: &str = "io.github.banana-music.banana";
/// Where macOS puts an app that it runs from a hidden copy, because the listener opened it where it was downloaded.
pub(crate) const HIDDEN_COPY: &str = "AppTranslocation";

/// The file that opens one `Banana.app` at login.
#[derive(Debug)]
pub struct LoginItem {
    path: PathBuf,
    file: FileBackend,
    contents: String,
}

impl LoginItem {
    /// The file for the running program, in the home folder `home`. `None` when macOS could not open this program at the next
    /// login: it is not in an app, or it is on a disk image or another disk, which may not be there then.
    pub fn for_current_exe(home: Option<PathBuf>) -> Option<Self> {
        let program = env::current_exe().and_then(fs::canonicalize).ok()?;
        can_open_at_login(&program, disk)
            .then(|| Self::new(&home?, &program))
            .flatten()
    }

    /// The file for `program` in the home folder `home`. `None` when either can't be named in it.
    pub fn new(home: &Path, program: &Path) -> Option<Self> {
        let path = home
            .is_absolute()
            .then(|| home.join("Library/LaunchAgents"))?
            .join(format!("{LABEL}.plist"));
        Some(Self {
            file: FileBackend::new(path.clone()),
            path,
            contents: contents(program)?,
        })
    }
}

impl StartupRegistration for LoginItem {
    /// On only when the file is the one that [`set`](StartupRegistration::set) writes: one for a Banana that was elsewhere, or
    /// with a word more, may open something else or nothing. One that can't be read is not known to be it. That is off too,
    /// not unknown: unknown locks the switch, and the page then says to move the app, which would not help.
    fn registered(&self) -> Option<bool> {
        let saved = self.file.read().ok().flatten();
        Some(saved.is_some_and(|saved| saved == self.contents.as_bytes()))
    }

    /// Counts from the next login on.
    fn set(&mut self, on: bool) -> io::Result<()> {
        if on {
            return self.file.write_atomic(self.contents.as_bytes());
        }
        match fs::remove_file(&self.path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

/// Whether macOS will find `program` at the next login: it is in an app on the disk of the Applications folder, and not in
/// the hidden copy that macOS makes of a new download. `disk` tells the disks apart; a disk image is one of its own.
fn can_open_at_login(program: &Path, disk: impl Fn(&Path) -> Option<u64>) -> bool {
    let here = disk(program);
    is_in_an_app(program)
        && here.is_some()
        && here == disk(Path::new("/Applications"))
        && !program.iter().any(|name| name == HIDDEN_COPY)
}

fn disk(path: &Path) -> Option<u64> {
    fs::metadata(path).map(|file| file.dev()).ok()
}

/// Whether `program` is the one of an app, `Banana.app/Contents/MacOS/banana`. A loose one would open without its name and
/// without the folders that the listener allowed.
pub fn is_in_an_app(program: &Path) -> bool {
    let mut folders = program.ancestors().skip(1);
    let named = |folder: Option<&Path>, name: &str| folder.is_some_and(|f| f.ends_with(name));
    named(folders.next(), "MacOS")
        && named(folders.next(), "Contents")
        && folders
            .next()
            .is_some_and(|app| app.extension().is_some_and(|end| end == "app"))
}

/// The file for `program`, or `None` for a path that XML can't hold. Banana opens as from the Finder and is not opened again
/// when it ends. `Interactive`: macOS gives other jobs less of the processor. The last key gives Banana its name in System
/// Settings, once it is signed with a certificate.
fn contents(program: &Path) -> Option<String> {
    let program = program
        .to_str()
        .filter(|path| !path.chars().any(char::is_control))?
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    Some(format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>{LABEL}</string>
	<key>ProgramArguments</key>
	<array>
		<string>{program}</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
	<key>ProcessType</key>
	<string>Interactive</string>
	<key>AssociatedBundleIdentifiers</key>
	<string>{LABEL}</string>
</dict>
</plist>
"#
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        os::unix::fs::PermissionsExt,
        process::Command,
        sync::atomic::{AtomicUsize, Ordering},
    };

    /// A home folder that is not the listener's, so no test can open Banana at their next login.
    struct Home(PathBuf);

    impl Home {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let (process, next) = (std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
            let home = env::temp_dir().join(format!("banana-login-{process}-{next}"));
            let _ = fs::remove_dir_all(&home);
            fs::create_dir_all(&home).unwrap();
            Self(home)
        }

        fn file(&self) -> PathBuf {
            self.0
                .join("Library/LaunchAgents/io.github.banana-music.banana.plist")
        }

        fn item(&self, program: &str) -> LoginItem {
            LoginItem::new(&self.0, Path::new(program)).unwrap()
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const PROGRAM: &str = "/Applications/Banana.app/Contents/MacOS/banana";

    /// What macOS itself says of the file.
    fn plutil(question: &[&str], file: &Path) -> String {
        let answer = {
            let _guard = banana_win32::spawn_guard();
            Command::new("/usr/bin/plutil")
                .args(question)
                .arg(file)
                .output()
        }
        .unwrap();
        assert!(answer.status.success(), "{question:?}: {answer:?}");
        String::from_utf8(answer.stdout).unwrap()
    }

    fn value(file: &Path, key: &str) -> String {
        plutil(&["-extract", key, "raw", "-n"], file)
    }

    #[test]
    fn it_is_off_until_it_is_turned_on_and_off_again_after() {
        let home = Home::new();
        let mut item = home.item(PROGRAM);
        assert_eq!(
            item.registered(),
            Some(false),
            "no folder is off, not unknown"
        );
        assert!(!home.0.join("Library").exists(), "reading writes nothing");
        item.set(false).unwrap();

        let other = home.file().with_file_name("com.example.other.plist");
        item.set(true).unwrap();
        fs::write(&other, "keep").unwrap();
        assert_eq!(item.registered(), Some(true));
        assert_eq!(
            home.item(PROGRAM).registered(),
            Some(true),
            "after a restart"
        );
        item.set(true).unwrap();
        item.set(false).unwrap();
        assert_eq!(item.registered(), Some(false));
        let left = fs::read_dir(other.parent().unwrap()).unwrap();
        let left: Vec<_> = left.map(|file| file.unwrap().path()).collect();
        assert_eq!(
            left,
            [other],
            "only its own file goes, and nothing stays of it"
        );
    }

    #[test]
    fn macos_reads_the_file_and_the_program_in_it_whatever_the_folder_is_called() {
        for program in [
            PROGRAM,
            "/Users/José & Zoë/My <Apps>/Banana \"2\"'s.app/Contents/MacOS/banana",
            "/Users/a/&amp;/バナナ.app/Contents/MacOS/banana",
        ] {
            let home = Home::new();
            home.item(program).set(true).unwrap();
            let file = home.file();
            plutil(&["-lint"], &file);
            assert_eq!(value(&file, "ProgramArguments.0"), program);
            assert_eq!(value(&file, "ProgramArguments"), "1");
            assert_eq!(value(&file, "Label"), LABEL);
            assert_eq!(value(&file, "AssociatedBundleIdentifiers"), LABEL);
            assert_eq!(value(&file, "RunAtLoad"), "true");
            assert_eq!(value(&file, "ProcessType"), "Interactive");
            // Quit means quit, also on a Mac that opened Banana by itself.
            assert!(!fs::read_to_string(&file).unwrap().contains("KeepAlive"));
        }
        for path in [
            "/Applications/a\u{1}.app/Contents/MacOS/banana",
            "/a\n/banana",
        ] {
            assert!(LoginItem::new(Path::new("/nobody"), Path::new(path)).is_none());
        }
        assert!(LoginItem::new(Path::new("relative"), Path::new(PROGRAM)).is_none());
    }

    #[test]
    fn a_file_for_another_place_or_one_that_was_changed_is_not_on_and_turning_on_replaces_it() {
        let home = Home::new();
        let mut item = home.item(PROGRAM);
        home.item("/Users/a/Downloads/Banana.app/Contents/MacOS/banana")
            .set(true)
            .unwrap();
        assert_eq!(item.registered(), Some(false));
        item.set(true).unwrap();
        assert_eq!(item.registered(), Some(true));
        assert_eq!(value(&home.file(), "ProgramArguments.0"), PROGRAM);

        let ours = fs::read_to_string(home.file()).unwrap();
        let disabled = ours.replace("<dict>", "<dict>\n\t<key>Disabled</key>\n\t<true/>");
        for changed in [
            disabled.as_str(),
            "",
            &format!("{ours}{}", " ".repeat(40_000)),
        ] {
            fs::write(home.file(), changed).unwrap();
            assert_eq!(item.registered(), Some(false));
        }
        item.set(false).unwrap();
        assert!(!home.file().exists());
    }

    #[test]
    fn a_file_that_cannot_be_read_is_off_and_what_cannot_be_written_is_an_error() {
        let home = Home::new();
        let mut item = home.item(PROGRAM);
        // A folder in the place of the file.
        fs::create_dir_all(home.file()).unwrap();
        assert_eq!(item.registered(), Some(false));
        assert!(item.set(true).is_err() && item.set(false).is_err());

        // A closed file: turning the switch on puts a good one in its place.
        fs::remove_dir(home.file()).unwrap();
        item.set(true).unwrap();
        fs::set_permissions(home.file(), fs::Permissions::from_mode(0o000)).unwrap();
        assert!(fs::read(home.file()).is_err());
        assert_eq!(item.registered(), Some(false));
        item.set(true).unwrap();
        assert_eq!(item.registered(), Some(true));

        // A file in the place of the folder.
        fs::remove_dir_all(home.0.join("Library")).unwrap();
        fs::write(home.0.join("Library"), "").unwrap();
        assert!(item.set(true).is_err());
        assert_ne!(item.registered(), Some(true));
    }

    #[test]
    fn only_a_program_in_an_app_can_open_at_login() {
        for (program, is) in [
            (PROGRAM, true),
            ("/Users/a/My Apps/Banana 2.app/Contents/MacOS/banana", true),
            ("/Users/a/banana/target/release/banana", false),
            ("/Users/a/Banana/Contents/MacOS/banana", false),
            ("/Users/a/Banana.app/banana", false),
            ("/Users/a/Banana.app/Contents/Resources/banana", false),
            ("/banana", false),
        ] {
            assert_eq!(is_in_an_app(Path::new(program)), is, "{program}");
        }
        // This test is such a loose program.
        let home = Home::new();
        assert!(LoginItem::for_current_exe(Some(home.0.clone())).is_none());
    }

    #[test]
    fn a_disk_image_and_the_hidden_copy_of_a_download_do_not_stay() {
        let home = Home::new();
        let program = |folder: &str| {
            let folder = home.0.join(folder).join("Banana.app/Contents/MacOS");
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("banana"), "").unwrap();
            folder.join("banana")
        };
        let here = program("Applications");
        assert!(can_open_at_login(&here, disk));
        // The disk counts, not the folder: an app that macOS runs right from Downloads is still there at the next login.
        assert!(can_open_at_login(&program("Downloads"), disk));
        assert!(!can_open_at_login(&here.with_file_name("gone"), disk));
        assert!(!can_open_at_login(
            &program("AppTranslocation/6F1D/d"),
            disk
        ));
        assert!(!can_open_at_login(&home.0, disk), "no app");
        // Another disk has another number, which this test stands in for.
        assert_ne!(
            disk(Path::new("/dev/null")),
            disk(Path::new("/Applications"))
        );
        let image = Path::new("/Volumes/Banana/Banana.app/Contents/MacOS/banana");
        let two_disks = |path: &Path| Some(u64::from(path.starts_with("/Volumes/Banana")));
        assert!(can_open_at_login(Path::new(PROGRAM), two_disks));
        assert!(!can_open_at_login(image, two_disks));
    }
}
