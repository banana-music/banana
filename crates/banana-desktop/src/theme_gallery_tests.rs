use super::*;
use crate::addons::install::Reply;
use std::{
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicU32, Ordering},
    },
};

/// A folder of its own for one test, gone again when the test ends.
struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "banana-gallery-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn theme(&self, id: &str) -> PathBuf {
        self.0.join("themes").join(id).join("theme.json")
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Status, location and body.
type Answer = (u16, Option<String>, Vec<u8>);

#[derive(Default)]
struct FakeGitHub {
    answers: Mutex<HashMap<String, Answer>>,
    asked: Mutex<Vec<String>>,
}

impl Releases for FakeGitHub {
    fn get(&self, url: &str, _accept: &str) -> io::Result<Reply> {
        self.asked.lock().unwrap().push(url.to_owned());
        let (status, location, body) = self
            .answers
            .lock()
            .unwrap()
            .get(url)
            .cloned()
            .ok_or_else(|| io::Error::other("offline"))?;
        Ok(Reply {
            status,
            location,
            body: Box::new(io::Cursor::new(body)),
        })
    }
}

const LATEST: &str = "https://github.com/banana-music/banana-themes/releases/latest";
const FILE: &str = "https://github.com/banana-music/banana-themes/releases/download/v1/themes.json";

fn github(index: &[u8]) -> FakeGitHub {
    let github = FakeGitHub::default();
    let to = "https://github.com/banana-music/banana-themes/releases/tag/v1".to_owned();
    let mut answers = github.answers.lock().unwrap();
    answers.insert(LATEST.to_owned(), (302, Some(to), Vec::new()));
    answers.insert(FILE.to_owned(), (200, None, index.to_vec()));
    drop(answers);
    github
}

fn theme(id: &str, version: &str) -> Value {
    json!({"id": id, "name": "Sea", "author": "Someone", "version": version, "base": "dark",
           "colors": {"--accent": "#5FD3C4", "--on-accent": "#06201C"}})
}

fn index(themes: &[Value]) -> Vec<u8> {
    json!({"schema": 1, "themes": themes})
        .to_string()
        .into_bytes()
}

fn gallery_with(temp: &Temp, themes: &[Value]) -> Gallery {
    gallery_on(cfg!(target_os = "macos"), temp, themes)
}

fn gallery_on(mac: bool, temp: &Temp, themes: &[Value]) -> Gallery {
    let mut gallery = Gallery::new_on(mac, &temp.0);
    assert!(gallery.open());
    gallery.fetched(fetch(&github(&index(themes))));
    gallery
}

fn states(gallery: &Gallery) -> Vec<(String, GalleryState)> {
    gallery
        .list(None)
        .themes
        .into_iter()
        .map(|theme| (theme.id, theme.state))
        .collect()
}

fn one(state: GalleryState) -> Vec<(String, GalleryState)> {
    vec![("sea".to_owned(), state)]
}

#[test]
fn a_theme_is_installed_updated_and_removed() {
    let temp = Temp::new();
    let mut gallery = gallery_with(&temp, &[theme("sea", "1.0.0")]);
    assert_eq!(states(&gallery), one(GalleryState::Available));
    assert!(!temp.theme("sea").exists(), "nothing is written by looking");

    gallery.install("sea").unwrap();
    assert_eq!(states(&gallery), one(GalleryState::Installed));
    // The app reads it like any other theme.
    assert_eq!(crate::themes::read(&temp.0).themes[0].version, "1.0.0");

    gallery.fetched(fetch(&github(&index(&[theme("sea", "1.1.0")]))));
    assert_eq!(states(&gallery), one(GalleryState::Update));
    assert_eq!(
        crate::themes::read(&temp.0).themes[0].version,
        "1.0.0",
        "an update waits to be asked for"
    );
    gallery.install("sea").unwrap();
    assert_eq!(crate::themes::read(&temp.0).themes[0].version, "1.1.0");

    // An older list takes nothing back.
    gallery.fetched(fetch(&github(&index(&[theme("sea", "1.0.0")]))));
    gallery.install("sea").unwrap();
    assert_eq!(crate::themes::read(&temp.0).themes[0].version, "1.1.0");

    gallery.remove("sea").unwrap();
    assert!(!temp.0.join("themes").join("sea").exists());
    assert_eq!(states(&gallery), one(GalleryState::Available));
}

#[test]
fn a_theme_of_the_listeners_own_is_never_touched() {
    let temp = Temp::new();
    let mine = temp.theme("sea");
    fs::create_dir_all(mine.parent().unwrap()).unwrap();
    fs::write(&mine, b"mine").unwrap();
    let mut gallery = gallery_with(&temp, &[theme("sea", "9.0.0")]);
    assert_eq!(states(&gallery), one(GalleryState::Own));
    gallery.install("sea").unwrap();
    gallery.remove("sea").unwrap();
    assert_eq!(fs::read(&mine).unwrap(), b"mine");

    // The same goes for an installed theme the listener changed afterwards.
    fs::remove_file(&mine).unwrap();
    gallery.install("sea").unwrap();
    let mut changed = fs::read(&mine).unwrap();
    changed.push(b' ');
    fs::write(&mine, &changed).unwrap();
    assert_eq!(states(&gallery), one(GalleryState::Own));
    gallery.remove("sea").unwrap();
    assert_eq!(fs::read(&mine).unwrap(), changed);
}

#[test]
fn an_update_that_stopped_halfway_can_be_done_again() {
    let temp = Temp::new();
    let mut gallery = gallery_with(&temp, &[theme("sea", "1.0.0")]);
    gallery.install("sea").unwrap();
    gallery.fetched(fetch(&github(&index(&[theme("sea", "1.1.0")]))));
    // A folder where the new file is written first stops the update after its mark.
    let in_the_way = temp.0.join("themes").join("sea").join(".theme.json.part");
    fs::create_dir(&in_the_way).unwrap();
    for _ in 0..2 {
        assert_eq!(gallery.install("sea"), Err(GalleryProblem::NotWritten));
        assert_eq!(states(&gallery), one(GalleryState::Update));
        assert_eq!(crate::themes::read(&temp.0).themes[0].version, "1.0.0");
    }
    fs::remove_dir(&in_the_way).unwrap();
    gallery.install("sea").unwrap();
    assert_eq!(states(&gallery), one(GalleryState::Installed));
    assert_eq!(crate::themes::read(&temp.0).themes[0].version, "1.1.0");
}

#[cfg(windows)]
#[test]
fn a_theme_that_would_not_go_can_be_removed_later() {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ: u32 = 1;
    let temp = Temp::new();
    let mut gallery = gallery_with(&temp, &[theme("sea", "1.0.0")]);
    gallery.install("sea").unwrap();
    let held = fs::File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(temp.theme("sea"))
        .unwrap();
    assert_eq!(gallery.remove("sea"), Err(GalleryProblem::NotWritten));
    assert_eq!(states(&gallery), one(GalleryState::Installed));
    drop(held);
    gallery.remove("sea").unwrap();
    assert_eq!(states(&gallery), one(GalleryState::Available));
}

#[test]
fn what_a_stopped_removal_left_is_not_a_theme_of_the_listeners() {
    let temp = Temp::new();
    let mut gallery = gallery_with(&temp, &[theme("sea", "1.0.0")]);
    gallery.install("sea").unwrap();
    let folder = temp.0.join("themes").join("sea");
    fs::remove_file(temp.theme("sea")).unwrap();
    fs::write(folder.join(".theme.json.part"), b"{").unwrap();
    assert_eq!(states(&gallery), one(GalleryState::Available));
    gallery.install("sea").unwrap();
    assert_eq!(states(&gallery), one(GalleryState::Installed));

    // With a file of the listener's in it, the folder is theirs.
    fs::remove_file(temp.theme("sea")).unwrap();
    fs::write(folder.join("notes.txt"), b"mine").unwrap();
    assert_eq!(states(&gallery), one(GalleryState::Own));
    gallery.install("sea").unwrap();
    assert!(!temp.theme("sea").exists());
}

#[test]
fn on_a_mac_the_file_the_finder_leaves_does_not_hold_the_folder_of_a_removed_theme() {
    let temp = Temp::new();
    let folder = temp.0.join("themes").join("sea");
    let mut gallery = gallery_on(true, &temp, &[theme("sea", "1.0.0")]);
    gallery.install("sea").unwrap();
    fs::write(folder.join(".DS_Store"), b"finder").unwrap();
    assert_eq!(states(&gallery), one(GalleryState::Installed));
    gallery.remove("sea").unwrap();
    assert!(!folder.exists());

    // A folder with nothing else, left by an earlier Banana or opened again in the Finder, does not stop an install.
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join(".DS_Store"), b"finder").unwrap();
    assert_eq!(states(&gallery), one(GalleryState::Available));
    gallery.install("sea").unwrap();
    assert_eq!(states(&gallery), one(GalleryState::Installed));
}

/// Such a file gets to a PC with a folder copied from a Mac. There nothing makes it again by itself, so it stays.
#[test]
fn off_a_mac_a_file_of_that_name_is_the_listeners() {
    let temp = Temp::new();
    let folder = temp.0.join("themes").join("sea");
    let file = folder.join(".DS_Store");
    let mut gallery = gallery_on(false, &temp, &[theme("sea", "1.0.0")]);
    gallery.install("sea").unwrap();
    fs::write(&file, b"finder").unwrap();
    assert_eq!(states(&gallery), one(GalleryState::Installed));
    gallery.remove("sea").unwrap();
    assert!(!temp.theme("sea").exists() && !folder.join("gallery.json").exists());
    assert_eq!(fs::read(&file).unwrap(), b"finder");

    // The folder that is left is theirs, and the gallery puts nothing in it.
    assert_eq!(states(&gallery), one(GalleryState::Own));
    gallery.install("sea").unwrap();
    let left: Vec<_> = fs::read_dir(&folder).unwrap().flatten().collect();
    assert_eq!(left.len(), 1);
    assert_eq!(fs::read(&file).unwrap(), b"finder");

    // The app asks about the system it is built for.
    assert_eq!(Gallery::new(&temp.0).mac, cfg!(target_os = "macos"));
}

#[test]
fn removing_a_theme_leaves_the_listeners_files_in_its_folder() {
    for mac in [true, false] {
        let temp = Temp::new();
        let folder = temp.0.join("themes").join("sea");
        let mut gallery = gallery_on(mac, &temp, &[theme("sea", "1.0.0")]);
        gallery.install("sea").unwrap();
        fs::write(folder.join("notes.txt"), b"mine").unwrap();
        fs::write(folder.join(".DS_Store"), b"finder").unwrap();
        gallery.remove("sea").unwrap();
        assert!(!temp.theme("sea").exists() && !folder.join("gallery.json").exists());
        assert_eq!(fs::read(folder.join("notes.txt")).unwrap(), b"mine");
        assert_eq!(fs::read(folder.join(".DS_Store")).unwrap(), b"finder");
    }
}

#[cfg(unix)]
#[test]
fn a_link_in_place_of_a_theme_folder_is_left_alone() {
    let temp = Temp::new();
    let target = temp.0.join("personal");
    fs::create_dir(&target).unwrap();
    fs::write(target.join("notes.txt"), b"mine").unwrap();
    let folder = temp.0.join("themes").join("sea");
    fs::create_dir_all(folder.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&target, &folder).unwrap();

    let mut gallery = gallery_on(true, &temp, &[theme("sea", "1.0.0")]);
    assert_eq!(states(&gallery), one(GalleryState::Own));
    gallery.install("sea").unwrap();
    gallery.remove("sea").unwrap();
    assert_eq!(fs::read_link(&folder).unwrap(), target);
    assert_eq!(fs::read(target.join("notes.txt")).unwrap(), b"mine");
    assert_eq!(fs::read_dir(target).unwrap().count(), 1);
}

#[test]
fn an_installed_theme_that_banana_refuses_can_be_updated_and_removed() {
    let temp = Temp::new();
    let mut refused = theme("sea", "1.0.0");
    refused["colors"] = json!({"--not-yet": "#000000"});
    let refused = refused.to_string();
    let folder = temp.0.join("themes").join("sea");
    let write = || {
        fs::create_dir_all(&folder).unwrap();
        fs::write(temp.theme("sea"), &refused).unwrap();
        let mark = json!({ "sha256": sha(refused.as_bytes()) }).to_string();
        fs::write(folder.join(MARK_FILE), mark).unwrap();
    };
    write();
    // The gallery has the same version, in a form that this Banana takes.
    let mut gallery = gallery_with(&temp, &[theme("sea", "1.0.0")]);
    assert_eq!(states(&gallery), one(GalleryState::Update));
    gallery.install("sea").unwrap();
    assert_eq!(states(&gallery), one(GalleryState::Installed));
    assert_eq!(crate::themes::read(&temp.0).themes.len(), 1);

    write();
    let mut offline = Gallery::new(&temp.0);
    assert_eq!(states(&offline), one(GalleryState::Installed));
    offline.remove("sea").unwrap();
    assert!(!folder.exists());
}

#[test]
fn bad_entries_are_shown_but_not_installed_and_bad_ids_are_not_shown() {
    let temp = Temp::new();
    let mut unreadable = theme("dim", "1.0.0");
    unreadable["colors"] = json!({"--text": "#0E0D0B"});
    let mut newer = theme("new", "1.0.0");
    newer["colors"] = json!({"--not-yet": "#000000"});
    let mut gallery = gallery_with(
        &temp,
        &[
            unreadable,
            newer,
            theme("../up", "1.0.0"),
            theme("Caps", "1.0.0"),
            json!({"name": "no id"}),
            theme("sea", "1.0.0"),
            theme("sea", "2.0.0"),
        ],
    );
    assert_eq!(
        states(&gallery),
        vec![
            ("dim".to_owned(), GalleryState::Broken),
            ("new".to_owned(), GalleryState::Newer),
            ("sea".to_owned(), GalleryState::Available),
        ]
    );
    for id in ["dim", "new", "../up", "Caps"] {
        gallery.install(id).unwrap();
        gallery.remove(id).unwrap();
    }
    assert!(!temp.0.join("themes").exists());
    assert!(!temp.0.join("up").exists());
}

#[test]
fn a_gallery_theme_cannot_take_the_name_of_a_built_in_one() {
    let temp = Temp::new();
    for name in ["Banana", "BLACKOUT", "Christmas"] {
        let mut copy = theme("sea", "1.0.0");
        copy["name"] = json!(name);
        let mut gallery = gallery_with(&temp, &[copy]);
        assert_eq!(states(&gallery), one(GalleryState::Broken));
        gallery.install("sea").unwrap();
        assert!(!temp.theme("sea").exists());
    }
}

#[test]
fn installed_themes_can_be_removed_without_a_connection() {
    let temp = Temp::new();
    gallery_with(&temp, &[theme("sea", "1.0.0")])
        .install("sea")
        .unwrap();
    let mut gallery = Gallery::new(&temp.0);
    gallery.open();
    gallery.fetched(fetch(&FakeGitHub::default()));
    assert_eq!(gallery.list(None).status, GalleryStatus::Unreachable);
    assert_eq!(states(&gallery), one(GalleryState::Installed));
    gallery.remove("sea").unwrap();
    assert_eq!(states(&gallery), Vec::new());
}

#[test]
fn a_full_themes_folder_takes_no_more() {
    let temp = Temp::new();
    for n in 0..themes::MAX_THEMES {
        fs::create_dir_all(temp.0.join("themes").join(format!("t{n}"))).unwrap();
    }
    let mut gallery = gallery_with(&temp, &[theme("sea", "1.0.0")]);
    assert_eq!(gallery.install("sea"), Err(GalleryProblem::Full));
    assert!(!temp.theme("sea").exists());
}

#[test]
fn what_the_server_says_is_checked() {
    let failed = |github: &FakeGitHub| fetch(github).unwrap_err();
    assert_eq!(failed(&FakeGitHub::default()), GalleryStatus::Unreachable);
    assert_eq!(failed(&github(b"<html>")), GalleryStatus::Failed);
    assert_eq!(failed(&github(br#"{"themes":[]}"#)), GalleryStatus::Failed);
    assert_eq!(
        failed(&github(br#"{"schema":2,"themes":[]}"#)),
        GalleryStatus::Newer
    );
    let mut huge = index(&[]);
    huge.resize(MAX_INDEX_BYTES + 1, b' ');
    assert_eq!(failed(&github(&huge)), GalleryStatus::Failed);

    // A redirect away from GitHub is not followed.
    let away = github(&index(&[]));
    away.answers.lock().unwrap().insert(
        FILE.to_owned(),
        (
            302,
            Some("https://example.com/themes.json".to_owned()),
            Vec::new(),
        ),
    );
    assert_eq!(failed(&away), GalleryStatus::Failed);
    assert_eq!(*away.asked.lock().unwrap(), [LATEST, FILE]);

    // No release yet is an empty gallery.
    let none = FakeGitHub::default();
    none.answers
        .lock()
        .unwrap()
        .insert(LATEST.to_owned(), (404, None, Vec::new()));
    assert!(fetch(&none).unwrap().is_empty());
}

#[cfg(unix)]
#[test]
fn a_link_to_a_folder_with_only_the_finder_file_is_not_written_through() {
    let temp = Temp::new();
    let target = temp.0.join("personal");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join(".DS_Store"), b"finder").unwrap();
    fs::create_dir_all(temp.0.join("themes")).unwrap();
    std::os::unix::fs::symlink(&target, temp.0.join("themes").join("sea")).unwrap();
    let mut gallery = gallery_on(true, &temp, &[theme("sea", "1.0.0")]);
    gallery.install("sea").unwrap();
    assert_eq!(fs::read_dir(&target).unwrap().count(), 1);
}
