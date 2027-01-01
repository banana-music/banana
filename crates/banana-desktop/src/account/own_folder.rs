//! The folder on a Mac that holds the files with the keys of a Banana account, and nothing else.
//!
//! The files are not encrypted (`mac_secret.rs` says why), so the folder keeps them from the other users of the Mac and out of
//! the backups of Time Machine. Somebody can change both at any time, so Banana sees to them again when it opens and before
//! it saves anything there. A folder that can't be closed takes no key to sign in with. What a sign-out leaves goes in all
//! the same ([`OwnFolder::for_sign_out`]).

use crate::{
    addons::mac_data::{made, private, real},
    mac_secret::clear_moved,
};
use std::{
    fs,
    io::{self, ErrorKind, Read as _},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// Its name in Banana's data folder. An update that changes it signs everybody out.
const NAME: &str = "account-key";
/// How long the core waits for `chmod`, which takes a few milliseconds.
const CLOSE_LIMIT: Duration = Duration::from_secs(1);
/// How long each question to `tmutil` may take. The longest one takes about a second.
const BACKUP_LIMIT: Duration = Duration::from_secs(5);
/// The line for the log. It is a fixed one, without a path or a name.
const NOT_LEFT_OUT: &str = "account: Time Machine could not be told to leave the key out";

/// The disk and the number of a folder there, which tell it from another one at the same path.
type Identity = (u64, u64);

#[derive(Clone, Debug)]
pub struct OwnFolder {
    data_dir: PathBuf,
    chmod: PathBuf,
    tmutil: PathBuf,
    /// The user's folder for temporary files, as macOS names it.
    temp: PathBuf,
    rename: fn(&Path, &Path) -> io::Result<()>,
    /// `tmutil` is being asked already.
    asking: Arc<AtomicBool>,
    user: fn() -> io::Result<u32>,
    log: fn(&str),
}

impl OwnFolder {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            data_dir: data_dir.to_owned(),
            chmod: "/bin/chmod".into(),
            tmutil: "/usr/bin/tmutil".into(),
            temp: std::env::temp_dir(),
            rename: |from, to| fs::rename(from, to),
            asking: Arc::default(),
            user: super::vault::user,
            log: crate::core_thread::log_line,
        }
    }

    /// With another program in place of `tmutil`.
    #[cfg(test)]
    pub fn with_tmutil(self, tmutil: PathBuf) -> Self {
        Self { tmutil, ..self }
    }

    /// With another program in place of `chmod`.
    #[cfg(test)]
    pub fn with_chmod(self, chmod: PathBuf) -> Self {
        Self { chmod, ..self }
    }

    /// With another folder for temporary files.
    #[cfg(test)]
    pub fn with_temp(self, temp: PathBuf) -> Self {
        Self { temp, ..self }
    }

    /// With `rename` in place of the one that moves a file here from the folder for temporary files.
    #[cfg(test)]
    pub fn with_rename(self, rename: fn(&Path, &Path) -> io::Result<()>) -> Self {
        Self { rename, ..self }
    }

    #[cfg(test)]
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// Where the folder is. It is an error when it is missing, belongs to another user, or is something else, a link above
    /// all: nothing here follows one.
    pub fn path(&self) -> io::Result<PathBuf> {
        self.of_user(real(fs::canonicalize(&self.data_dir)?.join(NAME))?)
    }

    /// Sees to the folder when it is there. Its files have permissions of their own, so a key in there still counts when this
    /// can't close it. What a Banana that ended too soon left in the folder for temporary files goes.
    pub fn check(&self) {
        if let Ok(folder) = self.path() {
            let _ = self.see_to(folder);
        }
        if let Ok(temp) = self.temp() {
            clear_moved(&temp);
        }
    }

    /// The folder, made if it is missing, for a key that goes in next. It is an error when others could open it. Whether Time
    /// Machine leaves it out is not known yet then.
    pub fn ready(&self) -> io::Result<PathBuf> {
        self.ready_for_key().map(|(folder, _)| folder)
    }

    /// The same, with what tells the folder from another one that takes its place after this ([`Self::still`]).
    pub fn ready_for_key(&self) -> io::Result<(PathBuf, Identity)> {
        let (folder, closed) = self.seen_to()?;
        closed.map(|seen| (folder, seen))
    }

    /// An error when `folder` is not the one any more that was `seen` there.
    pub fn still(&self, folder: &Path, seen: Identity) -> io::Result<()> {
        if self.path()? == folder && identity(folder)? == seen {
            Ok(())
        } else {
            Err(another_folder())
        }
    }

    /// The same for the keys that wait to be cancelled and for the note about a sign-out, also when the folder can't be
    /// closed. A waiting key that is lost stays valid on the site, and nothing here knows it any more. Its file has
    /// permissions of its own. They don't help against an access list of the folder that its files inherit, so this file,
    /// like the one of the key that signs in, is made in [`Self::temp`] and moved.
    pub fn for_sign_out(&self) -> io::Result<PathBuf> {
        self.seen_to().map(|(folder, _)| folder)
    }

    /// The user's folder for temporary files. It is an error when it is a link, belongs to another user, or lets others put
    /// something in there.
    pub fn temp(&self) -> io::Result<PathBuf> {
        // macOS names it with a slash at the end, which would lead through a link.
        let named: PathBuf = self.temp.components().collect();
        if named.is_symlink() {
            return Err(ErrorKind::InvalidInput.into());
        }
        let temp = self.of_user(real(fs::canonicalize(named)?)?)?;
        if fs::symlink_metadata(&temp)?.mode() & 0o022 == 0 {
            Ok(temp)
        } else {
            Err(ErrorKind::PermissionDenied.into())
        }
    }

    /// What moves a file from there.
    pub fn rename(&self) -> fn(&Path, &Path) -> io::Result<()> {
        self.rename
    }

    /// The user's own folder, made if it is missing, and whether it is closed now. Time Machine is asked either way.
    fn seen_to(&self) -> io::Result<(PathBuf, io::Result<Identity>)> {
        self.see_to(self.of_user(made(&fs::canonicalize(&self.data_dir)?, NAME)?)?)
    }

    /// Closes `folder` and has Time Machine asked, and says whether it is closed now. `chmod` can take a second, and something
    /// else can take the folder's place in the meantime, so the same path is looked at once more before anything uses it.
    /// Another folder of this user's there can have an access list of its own, so it doesn't count as closed.
    fn see_to(&self, folder: PathBuf) -> io::Result<(PathBuf, io::Result<Identity>)> {
        let before = identity(&folder)?;
        let closed = self.close(&folder);
        let folder = self.of_user(real(folder)?)?;
        let now = identity(&folder)?;
        self.leave_out(folder.clone(), now);
        let closed = if now == before {
            closed.map(|()| now)
        } else {
            Err(another_folder())
        };
        Ok((folder, closed))
    }

    /// Has Time Machine asked and waits for how that ends, so no key is there before. It can take seconds, so this is for the
    /// thread that makes the account's calls and not for the core. A key counts also when Time Machine refuses.
    pub fn ask_time_machine_first(&self) {
        if self.ready().is_err() {
            return;
        }
        // Three questions at most.
        let until = Instant::now() + BACKUP_LIMIT * 3;
        while self.asking.load(Ordering::SeqCst) && Instant::now() < until {
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// Gives the user their own permissions for the folder back, so that a file in there can be deleted.
    pub fn unlock(&self, folder: &Path) {
        let _ = private(folder.to_owned());
    }

    fn of_user(&self, folder: PathBuf) -> io::Result<PathBuf> {
        if fs::symlink_metadata(&folder)?.uid() == (self.user)()? {
            Ok(folder)
        } else {
            Err(ErrorKind::PermissionDenied.into())
        }
    }

    /// Only the user can open `folder` after this. An access list can let others in whatever the permissions say, and Rust has
    /// no call for it.
    fn close(&self, folder: &Path) -> io::Result<()> {
        private(folder.to_owned())?;
        ask(&self.chmod, &["-h", "-N"], folder, CLOSE_LIMIT).map(drop)
    }

    /// Has Time Machine leave `folder` out, on a thread of its own: `tmutil` takes a second for it. The mark is on the folder
    /// itself, so it covers every file that is put in there, and a folder that is made again has none. `seen` is its
    /// [`identity`]. `tmutil` would follow a link, and the first question takes a while, so what is there is looked at again
    /// before anything gets the mark.
    fn leave_out(&self, folder: PathBuf, seen: Identity) {
        if self.asking.swap(true, Ordering::SeqCst) {
            return;
        }
        let this = self.clone();
        let started = thread::Builder::new()
            .name("account-backup".to_owned())
            .spawn(move || {
                let done = this.is_left_out(&folder)
                    || (this.still(&folder, seen).is_ok()
                        && ask(&this.tmutil, &["addexclusion"], &folder, BACKUP_LIMIT).is_ok()
                        && this.is_left_out(&folder));
                this.asking.store(false, Ordering::SeqCst);
                if !done {
                    (this.log)(NOT_LEFT_OUT);
                }
            });
        if started.is_err() {
            self.asking.store(false, Ordering::SeqCst);
            (self.log)(NOT_LEFT_OUT);
        }
    }

    fn is_left_out(&self, folder: &Path) -> bool {
        ask(&self.tmutil, &["isexcluded"], folder, BACKUP_LIMIT)
            .is_ok_and(|answer| answer.starts_with("[Excluded]"))
    }
}

fn identity(folder: &Path) -> io::Result<Identity> {
    fs::symlink_metadata(folder).map(|about| (about.dev(), about.ino()))
}

fn another_folder() -> io::Error {
    io::Error::other("another folder took its place")
}

/// What a program of macOS prints about `folder`. It is an error when it fails or has not ended after `limit`.
fn ask(program: &Path, arguments: &[&str], folder: &Path, limit: Duration) -> io::Result<String> {
    let deadline = Instant::now() + limit;
    let mut asked = {
        let _guard = banana_win32::spawn_guard();
        Command::new(program)
            .args(arguments)
            .arg(folder)
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?
    };
    let ended = loop {
        match asked.try_wait() {
            Ok(Some(ended)) => break ended,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(1)),
            _ => {
                let _ = asked.kill();
                // Even now it may take its time to end, and nobody waits for that but this thread.
                thread::spawn(move || asked.wait());
                return Err(ErrorKind::TimedOut.into());
            }
        }
    };
    if !ended.success() {
        return Err(io::Error::other("a program of macOS failed"));
    }
    // One short line, which fits in the pipe. A program that this one left behind could keep it open, so only what is there
    // counts.
    let mut answer = [0; 64];
    let read = asked
        .stdout
        .take()
        .map_or(Ok(0), |mut printed| printed.read(&mut answer))?;
    Ok(String::from_utf8_lossy(&answer[..read]).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs::Permissions,
        os::unix::fs::{PermissionsExt, symlink},
        sync::atomic::AtomicUsize,
    };

    /// How often the log was told, in all of the tests that use [`count`].
    static TOLD: AtomicUsize = AtomicUsize::new(0);
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn count(line: &str) {
        assert_eq!(line, NOT_LEFT_OUT);
        TOLD.fetch_add(1, Ordering::SeqCst);
    }

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("banana-own-folder-{}-{tag}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.join("Banana")).unwrap();
            Self(fs::canonicalize(dir).unwrap())
        }

        fn place(&self) -> PathBuf {
            self.0.join("Banana").join(NAME)
        }

        /// The folder with a `tmutil` of its own, which keeps a list of what it was told to leave out. The real one leaves out
        /// every temporary folder already.
        fn folder(&self) -> OwnFolder {
            let script = r#"echo "$1" >> "$0.asked"
case "$1" in
addexclusion) echo "$2" >> "$0.list" ;;
isexcluded) if /usr/bin/grep -qxF "$2" "$0.list" 2>/dev/null; then echo "[Excluded]  $2"; else echo "[Included]  $2"; fi ;;
esac"#;
            OwnFolder {
                tmutil: self.program("tmutil", script),
                log: count,
                ..OwnFolder::new(&self.0.join("Banana"))
            }
        }

        fn program(&self, name: &str, script: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
            fs::set_permissions(&path, Permissions::from_mode(0o700)).unwrap();
            path
        }

        fn asked(&self) -> Vec<String> {
            let asked = fs::read_to_string(self.0.join("tmutil.asked")).unwrap_or_default();
            asked.lines().map(str::to_owned).collect()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _guard = banana_win32::spawn_guard();
            let _ = Command::new("/usr/bin/chflags")
                .args(["-R", "nouchg"])
                .arg(&self.0)
                .status();
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn change(program: &str, changes: &[&str], path: &Path) {
        let _guard = banana_win32::spawn_guard();
        let done = Command::new(program).args(changes).arg(path).status();
        assert!(done.unwrap().success(), "{changes:?} {path:?}");
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o7777
    }

    /// Whether `path` has an access list, as `ls` shows it.
    fn has_list(path: &Path) -> bool {
        let _guard = banana_win32::spawn_guard();
        let shown = Command::new("/bin/ls")
            .arg("-lde")
            .arg(path)
            .output()
            .unwrap();
        String::from_utf8_lossy(&shown.stdout).lines().count() > 1
    }

    /// Waits until `tmutil` has been asked all there is.
    fn settle(folder: &OwnFolder) {
        let until = Instant::now() + Duration::from_secs(30);
        while folder.asking.load(Ordering::SeqCst) {
            assert!(Instant::now() < until, "tmutil never ended");
            thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn a_sign_out_closes_a_folder_that_others_could_open() {
        let scratch = Scratch::new("sign-out");
        let folder = scratch.folder();
        fs::create_dir(scratch.place()).unwrap();
        fs::set_permissions(scratch.place(), Permissions::from_mode(0o755)).unwrap();
        change(
            "/bin/chmod",
            &["+a", "everyone allow list"],
            &scratch.place(),
        );
        assert!(has_list(&scratch.place()));
        assert_eq!(folder.for_sign_out().unwrap(), scratch.place());
        assert_eq!(mode(&scratch.place()), 0o700);
        assert!(!has_list(&scratch.place()));
        settle(&folder);
    }

    #[test]
    fn it_is_made_closed_to_others_and_left_out_of_time_machine() {
        let scratch = Scratch::new("made");
        let folder = scratch.folder();
        assert_eq!(folder.path().unwrap_err().kind(), ErrorKind::NotFound);
        folder.check();
        assert!(!scratch.place().exists(), "opening Banana makes none");
        assert_eq!(folder.ready().unwrap(), scratch.place());
        assert_eq!(mode(&scratch.place()), 0o700);
        settle(&folder);
        assert!(folder.is_left_out(&scratch.place()));
        assert!(!folder.is_left_out(&scratch.0), "the folder and no other");
        // A folder that is left out already is only looked at.
        let before = scratch.asked().len();
        folder.check();
        settle(&folder);
        assert_eq!(scratch.asked()[before..], ["isexcluded"]);
    }

    #[test]
    fn what_somebody_changed_is_put_right_when_banana_opens_and_before_a_key_is_saved() {
        let scratch = Scratch::new("changed");
        let folder = scratch.folder();
        let place = folder.ready().unwrap();
        settle(&folder);
        for when in ["opens", "saves"] {
            let see_to = |folder: &OwnFolder| match when {
                "opens" => folder.check(),
                _ => drop(folder.ready().unwrap()),
            };
            for wrong in [0o755, 0o777, 0o710, 0o500] {
                fs::set_permissions(&place, Permissions::from_mode(wrong)).unwrap();
                see_to(&folder);
                assert_eq!(mode(&place), 0o700, "{when} {wrong:o}");
            }
            let rule = ["+a", "everyone allow list,search,file_inherit"];
            change("/bin/chmod", &rule, &place);
            assert!(has_list(&place));
            see_to(&folder);
            assert!(!has_list(&place), "{when}");
            settle(&folder);
            fs::write(scratch.0.join("tmutil.list"), "").unwrap();
            see_to(&folder);
            settle(&folder);
            assert!(folder.is_left_out(&place), "{when}");
        }
    }

    #[test]
    fn a_folder_that_cannot_be_closed_takes_no_key() {
        let scratch = Scratch::new("open");
        let folder = scratch.folder();
        let place = folder.ready().unwrap();
        fs::set_permissions(&place, Permissions::from_mode(0o755)).unwrap();
        change("/usr/bin/chflags", &["uchg"], &place);
        assert!(folder.ready().is_err());
        change("/usr/bin/chflags", &["nouchg"], &place);
        // The permissions are right and the access list stays.
        for (name, script, limit) in [
            ("fails", "exit 1", 10),
            // It ends by itself when nobody ends it.
            ("hangs", "exec /bin/sleep 20", 10),
        ] {
            let chmod = scratch.program(name, script);
            let started = Instant::now();
            let folder = OwnFolder {
                chmod,
                ..folder.clone()
            };
            assert!(folder.ready().is_err(), "{name}");
            // What a sign-out leaves has its place there all the same, and Time Machine is asked for it too.
            settle(&folder);
            fs::write(scratch.0.join("tmutil.list"), "").unwrap();
            assert_eq!(folder.for_sign_out().unwrap(), place, "{name}");
            settle(&folder);
            assert!(folder.is_left_out(&place), "{name}");
            assert!(started.elapsed() < Duration::from_secs(limit), "{name}");
        }
        settle(&folder);
    }

    #[test]
    fn something_else_in_its_place_is_refused_and_what_a_link_leads_to_stays_as_it_is() {
        let scratch = Scratch::new("place");
        let folder = scratch.folder();
        let elsewhere = scratch.0.join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        fs::set_permissions(&elsewhere, Permissions::from_mode(0o755)).unwrap();
        for target in [&elsewhere, Path::new("/nowhere")] {
            symlink(target, scratch.place()).unwrap();
            folder.check();
            assert!(folder.path().is_err() && folder.ready().is_err());
            assert!(folder.for_sign_out().is_err());
            assert!(fs::symlink_metadata(scratch.place()).unwrap().is_symlink());
            fs::remove_file(scratch.place()).unwrap();
        }
        fs::write(scratch.place(), "a file").unwrap();
        folder.check();
        assert!(folder.path().is_err() && folder.ready().is_err());
        assert!(folder.for_sign_out().is_err());
        assert_eq!(fs::read_to_string(scratch.place()).unwrap(), "a file");
        assert_eq!(mode(&elsewhere), 0o755);
        assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
        assert!(scratch.asked().is_empty(), "Time Machine follows a link");
    }

    #[test]
    fn something_that_takes_its_place_while_it_is_closed_is_refused() {
        thread_local! {
            /// How often the user was asked for. Another one is there from the second time on.
            static ASKED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
        }
        let scratch = Scratch::new("swapped");
        let elsewhere = scratch.0.join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        fs::set_permissions(&elsewhere, Permissions::from_mode(0o755)).unwrap();
        let link = format!(r#"/bin/ln -s "{}" "$3""#, elsewhere.display());
        for (name, takes) in [
            ("a link", link.as_str()),
            ("a file", r#"echo "a file" > "$3""#),
            ("nothing", ""),
            ("a folder of another user", r#"/bin/mkdir "$3""#),
        ] {
            for ends in [0, 1] {
                let chmod = format!("/bin/mv \"$3\" \"$3.old\"\n{takes}\nexit {ends}");
                let mut folder = OwnFolder {
                    chmod: scratch.program("chmod", &chmod),
                    ..scratch.folder()
                };
                if name == "a folder of another user" {
                    folder.user = || {
                        let turn = ASKED.get();
                        ASKED.set(turn + 1);
                        super::super::vault::user().map(|me| me + turn.min(1))
                    };
                }
                for when in ["opens", "saves", "signs out"] {
                    fs::create_dir(scratch.place()).unwrap();
                    ASKED.set(0);
                    let refused = match when {
                        "opens" => {
                            folder.check();
                            true
                        }
                        "saves" => folder.ready().is_err(),
                        _ => folder.for_sign_out().is_err(),
                    };
                    let case = format!("{name}, chmod ends with {ends}, Banana {when}");
                    assert!(refused, "{case}");
                    let old = scratch.0.join("Banana/account-key.old");
                    assert!(old.is_dir(), "it was swapped: {case}");
                    settle(&folder);
                    assert!(scratch.asked().is_empty(), "Time Machine: {case}");
                    fs::remove_dir(old).unwrap();
                    let _ = fs::remove_file(scratch.place());
                    let _ = fs::remove_dir(scratch.place());
                }
            }
        }
        assert_eq!(mode(&elsewhere), 0o755);
        assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
    }

    /// It is as good as a folder that can't be closed: it can have an access list that nobody took off.
    #[test]
    fn another_folder_of_the_user_that_takes_its_place_while_it_is_closed_takes_no_key() {
        let scratch = Scratch::new("another");
        let chmod = r#"/bin/mv "$3" "$0.$$" && /bin/mkdir "$3""#;
        let folder = OwnFolder {
            chmod: scratch.program("chmod", chmod),
            ..scratch.folder()
        };
        fs::create_dir(scratch.place()).unwrap();
        assert!(folder.ready().is_err());
        // What a sign-out leaves has its place there all the same, and Time Machine is asked about the folder that is there.
        settle(&folder);
        fs::write(scratch.0.join("tmutil.list"), "").unwrap();
        assert_eq!(folder.for_sign_out().unwrap(), scratch.place());
        settle(&folder);
        assert!(folder.is_left_out(&scratch.place()));
        // Once nothing takes its place any more, it is closed and takes one.
        let folder = scratch.folder();
        assert_eq!(folder.ready().unwrap(), scratch.place());
        settle(&folder);
    }

    #[test]
    fn what_takes_its_place_while_time_machine_answers_is_not_left_out_of_backups() {
        let _one = ONE_AT_A_TIME
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for (name, takes) in [
            ("link", r#"/bin/mv "$2" "$0.old"; /bin/ln -s "$0.old" "$2""#),
            ("folder", r#"/bin/mv "$2" "$0.old"; /bin/mkdir "$2""#),
            // The same folder, and the one above it is a link now.
            (
                "above",
                r#"above=$(/usr/bin/dirname "$2"); /bin/mv "$above" "$0.old"; /bin/ln -s "$0.old" "$above""#,
            ),
            ("nothing", r#"/bin/mv "$2" "$0.old""#),
        ] {
            let scratch = Scratch::new(&format!("answers-{name}"));
            let usual = scratch.folder();
            // It answers only once something else is there.
            let script = [
                r#"echo "$1" >> "$0.asked""#,
                r#"if [ ! -e "$0.old" ]; then"#,
                takes,
                "fi",
                r#"echo "[Included]  $2""#,
            ];
            let folder = OwnFolder {
                tmutil: scratch.program("tmutil", &script.join("\n")),
                ..usual
            };
            let before = TOLD.load(Ordering::SeqCst);
            folder.ready().unwrap();
            settle(&folder);
            assert!(scratch.0.join("tmutil.old").is_dir(), "{name}");
            // No `addexclusion`, and no second question.
            assert_eq!(scratch.asked(), ["isexcluded"], "{name}");
            let until = Instant::now() + Duration::from_secs(30);
            while TOLD.load(Ordering::SeqCst) == before {
                assert!(Instant::now() < until, "nothing in the log: {name}");
                thread::sleep(Duration::from_millis(2));
            }
        }
    }

    #[test]
    fn a_folder_of_another_user_is_refused_and_stays_as_it_is() {
        let scratch = Scratch::new("owner");
        let folder = scratch.folder();
        fs::create_dir(scratch.place()).unwrap();
        fs::set_permissions(scratch.place(), Permissions::from_mode(0o755)).unwrap();
        // Banana runs as somebody else than the one who made it.
        let other = OwnFolder {
            user: || super::super::vault::user().map(|me| me + 1),
            ..folder
        };
        other.check();
        assert!(other.path().is_err() && other.ready().is_err());
        assert!(other.for_sign_out().is_err());
        assert_eq!(mode(&scratch.place()), 0o755);
        assert!(scratch.asked().is_empty());
    }

    #[test]
    fn a_time_machine_that_refuses_goes_to_the_log_and_is_asked_again() {
        let _one = ONE_AT_A_TIME
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let scratch = Scratch::new("refuses");
        // It says yes and does nothing.
        let deaf = scratch.program("deaf", r#"echo "[Included]  $2""#);
        for tmutil in [
            scratch.program("refuses", "exit 1"),
            deaf,
            "/no/tmutil".into(),
        ] {
            let folder = OwnFolder {
                tmutil,
                ..scratch.folder()
            };
            for _ in 0..2 {
                let before = TOLD.load(Ordering::SeqCst);
                folder.ready().unwrap();
                settle(&folder);
                let until = Instant::now() + Duration::from_secs(30);
                while TOLD.load(Ordering::SeqCst) == before {
                    assert!(Instant::now() < until, "nothing in the log");
                    thread::sleep(Duration::from_millis(2));
                }
            }
        }
        // The next time macOS does it.
        let folder = scratch.folder();
        folder.check();
        settle(&folder);
        assert!(folder.is_left_out(&scratch.place()));
    }

    #[test]
    fn nobody_waits_for_time_machine_and_it_is_asked_once_at_a_time() {
        let scratch = Scratch::new("slow");
        // It ends when it is let go, or by itself after some seconds.
        let script = r#"echo x >> "$0.asked"
turn=0
while [ ! -e "$0.go" ] && [ $turn -lt 100 ]; do /bin/sleep 0.05; turn=$((turn + 1)); done"#;
        // The usual program is written first: this one takes its place.
        let usual = scratch.folder();
        let folder = OwnFolder {
            tmutil: scratch.program("tmutil", script),
            log: |_| {},
            ..usual
        };
        let started = Instant::now();
        for _ in 0..5 {
            folder.ready().unwrap();
        }
        assert!(folder.asking.load(Ordering::SeqCst), "it still runs");
        assert!(started.elapsed() < Duration::from_secs(3));
        let until = Instant::now() + Duration::from_secs(30);
        while scratch.asked().is_empty() {
            assert!(Instant::now() < until, "tmutil was never asked");
            thread::sleep(Duration::from_millis(2));
        }
        // Time for the others, if there were any.
        thread::sleep(Duration::from_millis(300));
        assert_eq!(scratch.asked(), ["x"]);
        // The program stays there until macOS and the folder are done with it.
        fs::write(scratch.0.join("tmutil.go"), "").unwrap();
        settle(&folder);
    }

    /// The real one, on a folder that a backup would have. It takes an empty folder on the Mac's own disk, outside the
    /// temporary ones, in `BANANA_TEST_BACKED_UP`.
    #[test]
    #[ignore = "needs a folder that Time Machine backs up"]
    fn the_real_time_machine_leaves_the_folder_out() {
        let base = PathBuf::from(std::env::var_os("BANANA_TEST_BACKED_UP").unwrap());
        let folder = OwnFolder::new(&base);
        let beside = base.join("beside");
        fs::create_dir(&beside).unwrap();
        for _ in 0..2 {
            let place = folder.ready().unwrap();
            settle(&folder);
            assert!(folder.is_left_out(&place));
            assert!(!folder.is_left_out(&beside) && !folder.is_left_out(&base));
            // The one that is made again starts without the mark.
            fs::remove_dir(&place).unwrap();
        }
        fs::remove_dir(&beside).unwrap();
    }
}
