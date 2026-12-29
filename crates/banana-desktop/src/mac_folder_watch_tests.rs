use super::*;
use crate::folder_watch::FolderWatch;
use notify::event::{CreateKind, DataChange, EventAttributes, Flag, ModifyKind, RenameMode};
use std::{
    os::unix::fs::{PermissionsExt, symlink},
    process::Command,
    sync::atomic::{AtomicU32, Ordering},
    thread,
    time::Instant,
};

/// Only a Mac that is stuck takes this long. A test ends as soon as the notification is there.
const WAIT: Duration = Duration::from_secs(60);

struct Scratch(PathBuf);

impl Scratch {
    /// A folder of its own, by its real path, as `folder_watch.rs` hands it over.
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("banana-watch-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir.canonicalize().unwrap())
    }

    fn folder(&self, name: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir(&path).unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn text(path: &Path) -> String {
    path.to_str().unwrap().to_owned()
}

/// Everything told up to now. macOS tells changes in their order, so once a last file is told, all before it was.
/// Each call has a last file of its own name, or the one before could be told again.
fn told(watch: &mut DirectoryWatch, root: &Path) -> BTreeMap<PathBuf, bool> {
    static CALL: AtomicU32 = AtomicU32::new(0);
    const LAST: &str = "last file ";
    let last = root.join(format!("{LAST}{}", CALL.fetch_add(1, Ordering::Relaxed)));
    fs::write(&last, b"").unwrap();
    let mut all = BTreeMap::new();
    let end = Instant::now() + WAIT;
    while !all.contains_key(&last) {
        assert!(Instant::now() < end, "macOS told only {all:?}");
        match watch.poll().expect("the folder is still there") {
            Some(Changes::Paths(paths)) => {
                for (path, only_file) in paths {
                    *all.entry(path).or_insert(true) &= only_file;
                }
            }
            Some(Changes::Lost) => panic!("nothing was dropped"),
            None => thread::sleep(Duration::from_millis(10)),
        }
    }
    fs::remove_file(&last).unwrap();
    all.retain(|path, _| {
        !path
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with(LAST)
    });
    all
}

fn wait_ready(watch: &mut FolderWatch, what: &str) {
    let end = Instant::now() + WAIT;
    loop {
        let now = Instant::now();
        watch.poll(now);
        if watch.take_ready(now) {
            return;
        }
        assert!(now < end, "no scan was asked for after: {what}");
        thread::sleep(Duration::from_millis(25));
    }
}

fn stays_quiet(watch: &mut FolderWatch, what: &str) {
    let end = Instant::now() + Duration::from_secs(4);
    while Instant::now() < end {
        let now = Instant::now();
        watch.poll(now);
        assert!(!watch.take_ready(now), "a scan was asked for after: {what}");
        thread::sleep(Duration::from_millis(25));
    }
}

#[test]
fn a_song_that_comes_changes_moves_and_goes_is_told_each_time() {
    let scratch = Scratch::new("song");
    let root = scratch.folder("music");
    let album = root.join("Album");
    let (one, two) = (album.join("one.flac"), album.join("two.flac"));
    let mut watch = DirectoryWatch::open(root.clone()).unwrap();

    fs::create_dir(&album).unwrap();
    fs::write(&one, b"one").unwrap();
    let seen = told(&mut watch, &root);
    assert_eq!(seen.get(&album), Some(&false), "a new folder: {seen:?}");
    assert_eq!(seen.get(&one), Some(&true), "a new song: {seen:?}");

    fs::write(&one, b"changed").unwrap();
    assert!(told(&mut watch, &root).contains_key(&one), "a changed song");
    fs::rename(&one, &two).unwrap();
    let seen = told(&mut watch, &root);
    assert!(
        seen.contains_key(&one) && seen.contains_key(&two),
        "both names of a renamed song: {seen:?}"
    );
    fs::remove_file(&two).unwrap();
    assert!(told(&mut watch, &root).contains_key(&two), "a deleted song");
    let away = scratch.0.join("Album");
    fs::rename(&album, &away).unwrap();
    assert_eq!(
        told(&mut watch, &root).get(&album),
        Some(&false),
        "a folder moved out"
    );
}

#[test]
fn reading_the_songs_tells_nothing() {
    let scratch = Scratch::new("read");
    let root = scratch.folder("music");
    fs::write(root.join("song.flac"), b"song").unwrap();
    let mut watch = DirectoryWatch::open(root.clone()).unwrap();
    told(&mut watch, &root);
    for _ in 0..50 {
        for entry in fs::read_dir(&root).unwrap() {
            fs::read(entry.unwrap().path()).unwrap();
        }
    }
    let seen = told(&mut watch, &root);
    assert!(seen.is_empty(), "a scan would start the next one: {seen:?}");
}

#[test]
fn hundreds_of_songs_at_once_are_one_batch_of_changes() {
    let scratch = Scratch::new("many");
    let root = scratch.folder("music");
    let data = scratch.folder("data");
    let start = Instant::now();
    let mut folders = FolderWatch::new(&[text(&root)], &data, start);
    let mut watch = DirectoryWatch::open(root.clone()).unwrap();
    // The first look at the folder asks for a scan of its own.
    folders.poll(start);
    assert!(folders.take_ready(start + Duration::from_secs(2)));

    // The clock of the watch stands still while the songs come in and are told, however slow this Mac is.
    let now = start + Duration::from_secs(3);
    for number in 0..400 {
        fs::write(root.join(format!("{number}.flac")), b"song").unwrap();
        if number % 40 == 0 {
            folders.poll(now);
            assert!(!folders.take_ready(now), "a scan before the copy is over");
        }
    }
    assert!(told(&mut watch, &root).len() >= 400, "every song is told");
    let end = Instant::now() + WAIT;
    while !folders.take_ready(now + Duration::from_secs(2)) {
        assert!(Instant::now() < end, "the songs start a scan");
        folders.poll(now);
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_flood_of_changes_asks_for_the_whole_folder_and_keeps_no_list() {
    let mut seen = Seen::default();
    for number in 0..=MOST_PATHS {
        seen.note(
            Event::new(EventKind::Create(CreateKind::File))
                .add_path(format!("/music/{number}.flac").into()),
        );
        assert!(seen.paths.len() <= MOST_PATHS);
    }
    assert!(seen.lost && seen.paths.is_empty());
}

#[test]
fn what_macos_tells_becomes_the_changes_of_the_watch() {
    let one = |kind: EventKind, info: Option<&str>| {
        let mut attrs = EventAttributes::new();
        if let Some(info) = info {
            attrs.set_info(info);
        }
        let mut seen = Seen::default();
        seen.note(Event {
            kind,
            paths: vec!["/music/x".into()],
            attrs,
        });
        (seen.paths.into_values().next(), seen.gone)
    };
    let written = EventKind::Modify(ModifyKind::Data(DataChange::Content));
    let renamed = EventKind::Modify(ModifyKind::Name(RenameMode::Any));
    let noted = |kind| EventKind::Modify(ModifyKind::Metadata(kind));
    assert_eq!(one(written, None), (Some(true), false));
    assert_eq!(one(renamed, None), (Some(false), false));
    assert_eq!(
        one(EventKind::Remove(RemoveKind::File), None),
        (Some(true), false)
    );
    assert_eq!(
        one(EventKind::Remove(RemoveKind::Folder), None),
        (Some(false), false)
    );
    // The right to read a folder can change what the library sees. Tags of Finder cannot.
    assert_eq!(one(noted(MetadataKind::Any), None), (Some(false), false));
    assert_eq!(one(noted(MetadataKind::Extended), None), (None, false));
    assert_eq!(one(noted(MetadataKind::Other), None), (None, false));
    assert!(one(EventKind::Remove(RemoveKind::Any), Some("root changed")).1);

    // macOS dropped notifications, as it can after a long sleep: the folder that it names has to be read again.
    let mut seen = Seen::default();
    seen.note(
        Event::new(EventKind::Other)
            .set_flag(Flag::Rescan)
            .add_path("/music".into()),
    );
    assert_eq!(
        seen.paths.into_iter().next(),
        Some(("/music".into(), false))
    );

    // A name that was a folder once in a batch counts as one, whatever came after.
    let mut seen = Seen::default();
    for kind in [EventKind::Remove(RemoveKind::Folder), written] {
        seen.note(Event::new(kind).add_path("/music/x".into()));
    }
    assert_eq!(seen.paths.into_values().next(), Some(false));
}

#[test]
fn a_folder_with_accents_is_watched_however_they_are_written() {
    let scratch = Scratch::new("accents");
    // The same letter as one character, and as a letter and an accent. Both names exist on disks.
    for (name, song) in [
        ("Músicas", "Cancão.flac"),
        ("Mu\u{301}sicas 2", "Canca\u{303}o.flac"),
    ] {
        let root = scratch.folder(name).canonicalize().unwrap();
        let mut watch = DirectoryWatch::open(root.clone()).unwrap();
        fs::write(root.join(song), b"song").unwrap();
        let seen = told(&mut watch, &root);
        assert!(seen.contains_key(&root.join(song)), "{name}: {seen:?}");
    }
}

#[test]
fn a_folder_that_moves_away_ends_the_watch() {
    let scratch = Scratch::new("away");
    let root = scratch.folder("music");
    let mut watch = DirectoryWatch::open(root.clone()).unwrap();
    assert!(watch.is_same_folder_as(&root));
    fs::rename(&root, scratch.0.join("elsewhere")).unwrap();
    assert!(!watch.is_same_folder_as(&root));
    let end = Instant::now() + WAIT;
    while watch.poll().is_ok() {
        assert!(Instant::now() < end, "macOS never said that it moved");
        thread::sleep(Duration::from_millis(10));
    }
    fs::create_dir(&root).unwrap();
    assert!(!watch.is_same_folder_as(&root), "another folder");
}

#[test]
fn a_folder_reached_by_a_link_is_watched_where_it_really_is() {
    let scratch = Scratch::new("link");
    let (real, data) = (scratch.folder("real"), scratch.folder("data"));
    fs::create_dir(real.join("music")).unwrap();
    // Banana takes no link as a music folder, but a link can be on the way to it.
    let link = scratch.0.join("link");
    symlink(&real, &link).unwrap();
    let mut watch = FolderWatch::new(&[text(&link.join("music"))], &data, Instant::now());
    wait_ready(&mut watch, "the first look at the folder");
    fs::write(real.join("music/song.flac"), b"song").unwrap();
    wait_ready(&mut watch, "a song in the folder behind the link");

    // The link leads somewhere else from now on.
    let other = scratch.folder("other");
    fs::create_dir(other.join("music")).unwrap();
    fs::remove_file(&link).unwrap();
    symlink(&other, &link).unwrap();
    wait_ready(&mut watch, "the link leading to another folder");
}

#[test]
fn a_folder_that_may_not_be_read_is_watched_once_it_may() {
    let scratch = Scratch::new("closed");
    let (root, data) = (scratch.folder("music"), scratch.folder("data"));
    let mode = |bits| fs::set_permissions(&root, fs::Permissions::from_mode(bits)).unwrap();
    mode(0o000);
    assert!(DirectoryWatch::open(root.clone()).is_err());
    let mut watch = FolderWatch::new(&[text(&root)], &data, Instant::now());
    stays_quiet(&mut watch, "a folder that may not be read");
    mode(0o755);
    wait_ready(&mut watch, "the folder that may be read now");
    fs::write(root.join("song.flac"), b"song").unwrap();
    wait_ready(&mut watch, "a song in it");
}

#[test]
fn a_dropped_watch_has_let_go_of_everything() {
    let scratch = Scratch::new("drop");
    let root = scratch.folder("music");
    let mut watch = DirectoryWatch::open(root.clone()).unwrap();
    told(&mut watch, &root);
    let seen = Arc::clone(&watch.seen);
    assert_eq!(
        Arc::strong_count(&seen),
        3,
        "the watch, macOS and this test"
    );
    drop(watch);
    assert_eq!(Arc::strong_count(&seen), 1, "macOS cannot call any more");
}

/// Makes a small disk image, so it is not in the usual run:
/// `cargo test -p banana-desktop --lib a_disk_that_is_ejected -- --ignored`
#[test]
#[ignore = "makes and mounts a disk image"]
fn a_disk_that_is_ejected_and_comes_back_is_watched_again() {
    let scratch = Scratch::new("disk");
    let data = scratch.folder("data");
    let image = scratch.0.join("disk.dmg");
    let drive = scratch.folder("drive");
    let hdiutil = |args: &[&str]| {
        let _spawn = banana_win32::spawn_guard();
        let done = Command::new("/usr/bin/hdiutil")
            .args(args)
            .output()
            .unwrap();
        assert!(done.status.success(), "hdiutil {args:?}: {done:?}");
    };
    let (image, mount) = (text(&image), text(&drive));
    let attach = || {
        hdiutil(&[
            "attach",
            &image,
            "-mountpoint",
            &mount,
            "-nobrowse",
            "-noautoopen",
            "-quiet",
        ]);
    };
    hdiutil(&[
        "create",
        "-size",
        "10m",
        "-fs",
        "HFS+",
        "-volname",
        "BananaTest",
        "-quiet",
        &image,
    ]);
    attach();
    let root = drive.join("music");
    fs::create_dir(&root).unwrap();
    // One folder on the disk, and the disk itself.
    let mut watch = FolderWatch::new(&[text(&root), mount.clone()], &data, Instant::now());
    wait_ready(&mut watch, "the first look at the disk");
    fs::write(root.join("song.flac"), b"song").unwrap();
    wait_ready(&mut watch, "a song on the disk");

    // Not forced: the watch must not keep the disk in use.
    hdiutil(&["detach", &mount, "-quiet"]);
    wait_ready(&mut watch, "the disk going away");
    attach();
    wait_ready(&mut watch, "the disk coming back");
    fs::write(root.join("another.flac"), b"song").unwrap();
    wait_ready(&mut watch, "a song on the disk that came back");
    drop(watch);
    hdiutil(&["detach", &mount, "-quiet"]);
}
