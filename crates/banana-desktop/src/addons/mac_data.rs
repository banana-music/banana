//! The two folders that an add-on can see on a Mac, both in Banana's data folder: `addons/<id>`, which it came in, and
//! `addon-data/<id>` for its data, the one place its sandbox lets it write to. Banana itself is not in that sandbox, so it
//! follows nothing that an add-on leaves there.

use super::ADDONS_DIR;
use banana_addon::is_addon_id;
use std::{
    fs::{self, Permissions},
    io::{self, ErrorKind, Read as _},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

/// The folder in Banana's data folder that holds one folder for data per add-on.
const DATA_DIR: &str = "addon-data";
/// The folder for temporary files in the add-on's own.
pub const TEMP_DIR: &str = "Temp";
/// The program of macOS that changes permissions and access lists.
const CHMOD: &str = "/bin/chmod";
/// How long `chmod` may take for one folder. It takes a few milliseconds.
const CLOSE_LIMIT: Duration = Duration::from_secs(1);

/// The real path of the folder that add-on `id` came in.
pub fn addon_folder(data_dir: &Path, id: &str) -> io::Result<PathBuf> {
    let addons = fs::canonicalize(data_dir)?.join(ADDONS_DIR);
    real(addons.join(checked(id)?))
}

/// The real path of the folder for the data of add-on `id`, which is made if it is missing. Anything else in its place is an
/// error, a link above all: the sandbox opens the folder that this path names, so a link to the home folder would open that.
/// Only the user can open it and the one that holds them all, also when they were there before. It is an error when they
/// can't be closed to everybody else, because an add-on can keep a sign-in in there.
pub fn open(data_dir: &Path, id: &str) -> io::Result<PathBuf> {
    let all = private(made(&fs::canonicalize(data_dir)?, DATA_DIR)?)?;
    let own = private(made(&all, checked(id)?)?)?;
    // What else the add-on may have put there under this name is its own affair. Nothing here follows it.
    match fs::create_dir(own.join(TEMP_DIR)) {
        Err(error) if error.kind() != ErrorKind::AlreadyExists => Err(error),
        _ => Ok(own),
    }
}

/// Deletes the data of add-on `id` and nothing else: a link is deleted, and what it leads to stays. A file that is locked or
/// in a folder without permissions goes too. After an error the next call goes on where this one stopped.
pub fn remove(data_dir: &Path, id: &str) -> io::Result<()> {
    let id = checked(id)?;
    let all = match real(fs::canonicalize(data_dir)?.join(DATA_DIR)) {
        Ok(all) => all,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let own = all.join(id);
    // No id starts with a dot, so this is never the folder of another add-on.
    let name = format!(".removed-{id}");
    if !is_there(&own)? && !is_there(&all.join(&name))? {
        return Ok(());
    }
    let mut removed = Removed {
        folder: made(&all, &name)?,
        next: 0,
    };
    if is_there(&own)? {
        // A sandbox goes by the path, so from here on no process of the add-on can change anything in there.
        removed.take(&own, &[&own])?;
    }
    removed.empty()?;
    fs::remove_dir(removed.folder)
}

/// An id is one name of letters, digits and hyphens, so it cannot lead out of the folder.
fn checked(id: &str) -> io::Result<&str> {
    if is_addon_id(id) {
        Ok(id)
    } else {
        Err(ErrorKind::InvalidInput.into())
    }
}

/// The folder `name` in `parent`, made if it is missing.
pub(crate) fn made(parent: &Path, name: &str) -> io::Result<PathBuf> {
    let path = parent.join(name);
    match fs::create_dir(&path) {
        Err(error) if error.kind() != ErrorKind::AlreadyExists => Err(error),
        _ => real(path),
    }
}

/// `folder`, closed to everybody but the user. This would follow a link, so it is only for a folder that [`real`] has seen.
pub(crate) fn private(folder: PathBuf) -> io::Result<PathBuf> {
    close_to_others(&folder, CHMOD.as_ref())?;
    Ok(folder)
}

/// Closes Banana's own data folder to everybody but the user. A link in its place is an error, and it and what it leads to
/// stay as they are. A link further up is none: the home folder can be on another disk.
pub fn close_data_folder(data_dir: &Path) -> io::Result<()> {
    // A slash at the end would lead through a link.
    let named: PathBuf = data_dir.components().collect();
    if named.is_symlink() {
        return Err(io::Error::other("a link is in place of the folder"));
    }
    private(real(fs::canonicalize(named)?)?).map(drop)
}

/// Only the user can open `folder` after this. An access list can let others in whatever the permissions say, and Rust has no
/// call for it, so `chmod` takes it off.
pub(crate) fn close_to_others(folder: &Path, chmod: &Path) -> io::Result<()> {
    fs::set_permissions(folder, Permissions::from_mode(0o700))?;
    ask(chmod, &["-h", "-N"], folder, CLOSE_LIMIT).map(drop)
}

/// `path`, when a folder is there and this is its real path, which it is not when it is a link or leads through one.
pub(crate) fn real(path: PathBuf) -> io::Result<PathBuf> {
    if fs::symlink_metadata(&path)?.is_dir() && fs::canonicalize(&path)? == path {
        Ok(path)
    } else {
        Err(io::Error::other("something else is in place of a folder"))
    }
}

/// What a program of macOS prints about `folder`. It is an error when it fails or has not ended after `limit`.
pub(crate) fn ask(
    program: &Path,
    arguments: &[&str],
    folder: &Path,
    limit: Duration,
) -> io::Result<String> {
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

/// Whether anything is at `path`, also a link that leads nowhere.
fn is_there(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        found => found.map(|_| true),
    }
}

/// What is left to delete, out of reach of the add-on. Everything in `folder` has a number for a name.
struct Removed {
    folder: PathBuf,
    next: u64,
}

impl Removed {
    /// Moves what is at `path` into the folder. `locks` are the places where a lock could keep it from moving.
    fn take(&mut self, path: &Path, locks: &[&Path]) -> io::Result<()> {
        let place = loop {
            let place = self.folder.join(self.next.to_string());
            self.next += 1;
            // An earlier try can have left some.
            if !is_there(&place)? {
                break place;
            }
        };
        insist(locks, || fs::rename(path, &place))
    }

    /// Deletes all of it. An add-on can leave folders in folders by the thousand. `remove_dir_all` goes down to the last one
    /// before it deletes the first, so it runs out of open files, or out of stack, which ends Banana. So here a folder in
    /// another one moves up first.
    fn empty(&mut self) -> io::Result<()> {
        loop {
            let top = list(&self.folder)?;
            if top.is_empty() {
                return Ok(());
            }
            for (path, is_folder) in top {
                if !is_folder {
                    insist(&[&path], || fs::remove_file(&path))?;
                    continue;
                }
                for (inner, is_folder) in list(&path)? {
                    let locks: [&Path; 2] = [&inner, &path];
                    if is_folder {
                        self.take(&inner, &locks)?;
                    } else {
                        insist(&locks, || fs::remove_file(&inner))?;
                    }
                }
                insist(&[&path], || fs::remove_dir(&path))?;
            }
        }
    }
}

/// What is in `folder`, and whether it is a folder too. A link is not, whatever it leads to.
fn list(folder: &Path) -> io::Result<Vec<(PathBuf, bool)>> {
    insist(&[folder], || {
        fs::read_dir(folder)?
            .map(|entry| {
                let entry = entry?;
                Ok((entry.path(), entry.file_type()?.is_dir()))
            })
            .collect()
    })
}

/// Does `change`. While that fails, it unlocks one of `locks` after the other and does it again.
fn insist<T>(locks: &[&Path], change: impl Fn() -> io::Result<T>) -> io::Result<T> {
    // Twice, because a folder without permissions can be locked as well, and one turn takes off only one of the two.
    for path in locks.iter().chain(locks) {
        if let Ok(done) = change() {
            return Ok(done);
        }
        unlock(path);
    }
    change()
}

/// Gives a folder its permissions back. When it has them, or cannot get them, this takes off the lock and the access rules.
/// An add-on cannot set those from its sandbox, but the Finder and other programs can. Rust has no call for them.
fn unlock(path: &Path) {
    const ALL: u32 = 0o700;
    let Ok(about) = fs::symlink_metadata(path) else {
        return;
    };
    let give_back =
        || about.is_dir() && fs::set_permissions(path, Permissions::from_mode(ALL)).is_ok();
    if about.permissions().mode() & ALL != ALL && give_back() {
        return;
    }
    for (program, change) in [("/usr/bin/chflags", "nouchg,nouappnd"), (CHMOD, "-N")] {
        let _guard = banana_win32::spawn_guard();
        // `-h` is for a link: it changes the link itself, and not the file it leads to.
        let _ = Command::new(program)
            .args(["-h", change])
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    give_back();
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    const ID: &str = "some-add-on";

    /// A home folder with a file in it, and Banana's data folder with the data of another add-on.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("banana-addon-data-{}-{tag}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            let scratch = Self(fs::canonicalize(dir).unwrap());
            fs::create_dir(scratch.home()).unwrap();
            fs::write(scratch.home().join("song.flac"), "music").unwrap();
            fs::set_permissions(scratch.home(), Permissions::from_mode(0o500)).unwrap();
            fs::create_dir(scratch.banana()).unwrap();
            let other = open(&scratch.banana(), "other").unwrap();
            fs::write(other.join("session.json"), "session").unwrap();
            scratch
        }

        fn home(&self) -> PathBuf {
            self.0.join("home")
        }

        fn banana(&self) -> PathBuf {
            self.0.join("Banana")
        }

        fn data(&self) -> PathBuf {
            self.banana().join(DATA_DIR).join(ID)
        }

        fn open(&self) -> PathBuf {
            let data = open(&self.banana(), ID).unwrap();
            assert_eq!(data, self.data());
            data
        }

        fn remove(&self) {
            remove(&self.banana(), ID).unwrap();
            self.only_the_rest_is_there();
        }

        /// Nothing of the add-on is left, and all the rest is as it was.
        fn only_the_rest_is_there(&self) {
            let names = |folder: &Path| {
                let mut names: Vec<_> = fs::read_dir(folder)
                    .unwrap()
                    .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                    .collect();
                names.sort();
                names
            };
            assert_eq!(names(&self.banana()), [DATA_DIR]);
            assert_eq!(names(&self.banana().join(DATA_DIR)), ["other"]);
            let other = self.banana().join(DATA_DIR).join("other");
            assert_eq!(names(&other), [TEMP_DIR, "session.json"]);
            assert_eq!(names(&self.home()), ["song.flac"]);
            let song = self.home().join("song.flac");
            assert_eq!(fs::read_to_string(song).unwrap(), "music");
            let home = fs::metadata(self.home()).unwrap().permissions().mode();
            assert_eq!(home & 0o777, 0o500);
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::set_permissions(self.home(), Permissions::from_mode(0o700));
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn change(program: &str, changes: &[&str], path: &Path) {
        let _guard = banana_win32::spawn_guard();
        let done = Command::new(program).args(changes).arg(path).status();
        assert!(done.unwrap().success(), "{changes:?} {path:?}");
    }

    pub(crate) fn lock(path: &Path) {
        change("/usr/bin/chflags", &["uchg"], path);
    }

    pub(crate) fn take_lock_off(path: &Path) {
        change("/usr/bin/chflags", &["nouchg"], path);
    }

    /// Lets everybody into `folder` and change what is in it, whatever its permissions say.
    pub(crate) fn add_list(folder: &Path) {
        let rule =
            "everyone allow list,search,add_file,delete_child,file_inherit,directory_inherit";
        change(CHMOD, &["+a", rule], folder);
        assert!(has_list(folder));
    }

    /// Whether `path` has an access list, as `ls` shows it.
    pub(crate) fn has_list(path: &Path) -> bool {
        let _guard = banana_win32::spawn_guard();
        let shown = Command::new("/bin/ls").arg("-lde").arg(path).output();
        let shown = String::from_utf8(shown.unwrap().stdout).unwrap();
        assert!(!shown.is_empty(), "nothing at {path:?}");
        shown.lines().count() > 1
    }

    fn close(path: &Path) {
        fs::set_permissions(path, Permissions::from_mode(0o000)).unwrap();
    }

    fn open_to_all(path: &Path) {
        fs::set_permissions(path, Permissions::from_mode(0o755)).unwrap();
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn only_the_user_can_open_the_folders_also_when_they_were_there_before() {
        let scratch = Scratch::new("private");
        let all = scratch.banana().join(DATA_DIR);
        // Banana makes both.
        fs::remove_dir_all(&all).unwrap();
        let data = scratch.open();
        assert_eq!([&all, &data].map(|folder| mode(folder)), [0o700; 2], "new");
        // An earlier Banana made them, for everybody to look into.
        for folder in [&all, &data] {
            open_to_all(folder);
        }
        scratch.open();
        assert_eq!([&all, &data].map(|folder| mode(folder)), [0o700; 2]);
    }

    #[test]
    fn a_folder_that_cannot_be_closed_to_others_is_an_error() {
        let scratch = Scratch::new("not-private");
        let data = scratch.open();
        open_to_all(&data);
        lock(&data);
        assert!(open(&scratch.banana(), ID).is_err());
        assert_eq!(mode(&data), 0o755);
        scratch.remove();
    }

    #[test]
    fn an_access_list_that_lets_others_into_the_folders_goes() {
        let scratch = Scratch::new("list");
        let data = scratch.open();
        let all = scratch.banana().join(DATA_DIR);
        for folders in [&[&all][..], &[&data], &[&all, &data]] {
            for folder in folders {
                add_list(folder);
                assert_eq!(mode(folder), 0o700, "the permissions say nothing of it");
            }
            scratch.open();
            assert_eq!([&all, &data].map(|folder| has_list(folder)), [false; 2]);
            assert_eq!([&all, &data].map(|folder| mode(folder)), [0o700; 2]);
        }
        scratch.remove();
    }

    #[test]
    fn a_folder_that_keeps_its_access_list_is_an_error() {
        let scratch = Scratch::new("list-stays");
        let data = scratch.open();
        let all = scratch.banana().join(DATA_DIR);
        for folder in [&all, &data] {
            add_list(folder);
            lock(folder);
            assert!(open(&scratch.banana(), ID).is_err(), "{folder:?}");
            assert!(has_list(folder));
            take_lock_off(folder);
            scratch.open();
        }
        // The permissions can be set and the list can't be taken off.
        add_list(&data);
        assert!(close_to_others(&data, Path::new("/usr/bin/false")).is_err());
        assert!(close_to_others(&data, Path::new("/nowhere")).is_err());
        assert!(has_list(&data));
        scratch.remove();
    }

    #[test]
    fn what_a_link_in_place_of_a_folder_leads_to_keeps_its_access_list() {
        let scratch = Scratch::new("list-link");
        let all = scratch.banana().join(DATA_DIR);
        let elsewhere = scratch.0.join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        open_to_all(&elsewhere);
        add_list(&elsewhere);
        let stays = || {
            assert!(open(&scratch.banana(), ID).is_err());
            assert!(has_list(&elsewhere));
            assert_eq!(mode(&elsewhere), 0o755);
            assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
        };
        symlink(&elsewhere, scratch.data()).unwrap();
        stays();
        fs::rename(&all, scratch.0.join("before")).unwrap();
        symlink(&elsewhere, &all).unwrap();
        stays();
    }

    #[test]
    fn bananas_own_folder_is_closed_also_when_a_link_further_up_leads_to_it() {
        let scratch = Scratch::new("own");
        let own = scratch.banana();
        let home = scratch.0.join("link-to-home");
        symlink(own.parent().unwrap(), &home).unwrap();
        for named in [own.clone(), home.join(own.file_name().unwrap())] {
            open_to_all(&own);
            add_list(&own);
            close_data_folder(&named).unwrap();
            assert_eq!(mode(&own), 0o700, "{named:?}");
            assert!(!has_list(&own), "{named:?}");
        }
        add_list(&own);
        lock(&own);
        assert!(close_data_folder(&own).is_err());
        assert!(has_list(&own));
        take_lock_off(&own);
        assert!(close_data_folder(&scratch.0.join("nowhere")).is_err());
    }

    #[test]
    fn a_link_in_place_of_bananas_own_folder_stays_and_so_does_what_it_leads_to() {
        let scratch = Scratch::new("own-link");
        let elsewhere = scratch.0.join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        open_to_all(&elsewhere);
        add_list(&elsewhere);
        let link = scratch.0.join("link");
        symlink(&elsewhere, &link).unwrap();
        // A slash at the end leads through a link.
        for named in [link.clone(), link.join("")] {
            assert!(close_data_folder(&named).is_err(), "{named:?}");
            assert!(link.is_symlink() && has_list(&elsewhere));
            assert_eq!(mode(&elsewhere), 0o755);
        }
    }

    #[test]
    fn an_add_on_keeps_its_folder_and_what_is_in_it() {
        let scratch = Scratch::new("keeps");
        let data = scratch.open();
        assert!(data.join(TEMP_DIR).is_dir());
        fs::write(data.join("note.txt"), "note").unwrap();
        // It may delete the folder for temporary files, or put something else in its place.
        fs::remove_dir(data.join(TEMP_DIR)).unwrap();
        scratch.open();
        assert!(data.join(TEMP_DIR).is_dir());
        fs::remove_dir(data.join(TEMP_DIR)).unwrap();
        symlink(scratch.home(), data.join(TEMP_DIR)).unwrap();
        scratch.open();
        assert_eq!(fs::read_to_string(data.join("note.txt")).unwrap(), "note");
        scratch.remove();
    }

    #[test]
    fn a_link_or_a_file_in_place_of_the_folder_is_an_error_and_uninstall_deletes_only_that() {
        let scratch = Scratch::new("place");
        for target in [&scratch.home(), Path::new("/nowhere"), Path::new("other")] {
            symlink(target, scratch.data()).unwrap();
            assert!(open(&scratch.banana(), ID).is_err(), "{target:?}");
            scratch.remove();
        }
        fs::write(scratch.data(), "a file").unwrap();
        assert!(open(&scratch.banana(), ID).is_err());
        scratch.remove();
    }

    #[test]
    fn a_link_in_place_of_the_folder_of_all_is_followed_by_nothing() {
        let scratch = Scratch::new("all");
        let all = scratch.banana().join(DATA_DIR);
        let elsewhere = scratch.0.join("elsewhere");
        fs::rename(&all, &elsewhere).unwrap();
        fs::create_dir(elsewhere.join(ID)).unwrap();
        open_to_all(&elsewhere);
        symlink(&elsewhere, &all).unwrap();
        assert!(open(&scratch.banana(), ID).is_err());
        assert_eq!(mode(&elsewhere), 0o755);
        assert!(remove(&scratch.banana(), ID).is_err());
        assert!(elsewhere.join(ID).is_dir());
    }

    #[test]
    fn a_name_that_is_no_id_leads_nowhere() {
        let scratch = Scratch::new("names");
        for id in [
            "",
            ".",
            "..",
            "../../home",
            "/tmp",
            "other/Temp",
            ".removed-x",
            "Other",
        ] {
            for refused in [
                open(&scratch.banana(), id).map(drop),
                remove(&scratch.banana(), id),
            ] {
                assert_eq!(refused.unwrap_err().kind(), ErrorKind::InvalidInput, "{id}");
            }
        }
        scratch.only_the_rest_is_there();
    }

    #[test]
    fn uninstall_follows_no_link() {
        let scratch = Scratch::new("links");
        let data = scratch.open();
        fs::create_dir(data.join("folder")).unwrap();
        for folder in [data.clone(), data.join("folder")] {
            for (name, target) in [
                ("home", scratch.home()),
                ("song", scratch.home().join("song.flac")),
                ("nowhere", "/nowhere".into()),
                ("up", "..".into()),
            ] {
                symlink(target, folder.join(name)).unwrap();
            }
        }
        // Locked links have it take off the lock of the link, and nothing of what the link leads to.
        for link in ["home", "song"] {
            change("/usr/bin/chflags", &["-h", "uchg"], &data.join(link));
        }
        scratch.remove();
    }

    #[test]
    fn uninstall_deletes_what_is_hidden_locked_or_closed() {
        let scratch = Scratch::new("locked");
        let data = scratch.open();
        for name in [".dot", "hidden", "locked", "append", "no-delete"] {
            fs::write(data.join(name), "x").unwrap();
        }
        change("/usr/bin/chflags", &["hidden"], &data.join("hidden"));
        change("/usr/bin/chflags", &["uappnd"], &data.join("append"));
        let rule = ["+a", "everyone deny delete"];
        change("/bin/chmod", &rule, &data.join("no-delete"));
        lock(&data.join("locked"));
        // Folders in each other, all of them locked and closed, down to a locked file.
        let folders = ["a", "a/b", "a/b/c"].map(|name| data.join(name));
        fs::create_dir_all(&folders[2]).unwrap();
        fs::write(folders[2].join("file"), "x").unwrap();
        lock(&folders[2].join("file"));
        for folder in folders.iter().rev() {
            close(folder);
            lock(folder);
        }
        let rule = ["+a", "everyone deny delete,delete_child"];
        change("/bin/chmod", &rule, &data);
        lock(&data);
        scratch.remove();
    }

    #[test]
    fn uninstall_deletes_folders_in_folders_by_the_thousand() {
        let scratch = Scratch::new("deep");
        let data = scratch.open();
        // A path cannot be this long, so it grows from the inside: the deepest folder of each part takes in the part before.
        let part = "d/".repeat(250);
        for number in 1..=20 {
            let deepest = data.join(number.to_string()).join(&part);
            fs::create_dir_all(&deepest).unwrap();
            let before = data.join((number - 1).to_string());
            if number > 1 {
                fs::rename(before, deepest.join("e")).unwrap();
            }
        }
        scratch.remove();
    }

    #[test]
    fn uninstall_goes_on_where_an_earlier_one_stopped() {
        let scratch = Scratch::new("again");
        let left = scratch
            .banana()
            .join(DATA_DIR)
            .join(format!(".removed-{ID}"));
        fs::create_dir_all(left.join("0").join("folder")).unwrap();
        fs::write(left.join("2"), "x").unwrap();
        scratch.remove();
        fs::create_dir_all(left.join("0").join("folder")).unwrap();
        fs::write(scratch.open().join("new"), "x").unwrap();
        scratch.remove();
        // Nothing is there any more.
        scratch.remove();
    }
}
