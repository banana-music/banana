use crate::roots::*;
use std::{
    fs,
    path::{Path, PathBuf},
};

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("banana-roots-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn dir(&self, name: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir_all(&path).unwrap();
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

#[test]
fn an_existing_absolute_folder_is_accepted_without_a_trailing_separator() {
    let scratch = Scratch::new("ok");
    let music = scratch.dir("Music");
    assert_eq!(validate_new_root(&[], &music), Ok(text(&music)));

    let with_slash = PathBuf::from(format!("{}{}", text(&music), std::path::MAIN_SEPARATOR));
    assert_eq!(validate_new_root(&[], &with_slash), Ok(text(&music)));

    // A trailing `.` is dropped by path parsing, so it names the same folder.
    assert_eq!(validate_new_root(&[], &music.join(".")), Ok(text(&music)));

    // A neighbour with a shared name prefix is not nested.
    let existing = [text(&music)];
    let musical = scratch.dir("Music2");
    assert_eq!(validate_new_root(&existing, &musical), Ok(text(&musical)));
}

#[test]
fn relative_and_dotted_paths_are_rejected() {
    let scratch = Scratch::new("rel");
    let music = scratch.dir("Music");
    for bad in [
        PathBuf::from("Music"),
        PathBuf::from("."),
        PathBuf::from(""),
        PathBuf::from("..").join("Music"),
        music.join("..").join("Music"),
    ] {
        assert_eq!(
            validate_new_root(&[], &bad),
            Err(RootError::NotAbsolute),
            "{bad:?}"
        );
    }
}

#[test]
fn a_missing_path_or_a_file_is_rejected() {
    let scratch = Scratch::new("kind");
    let file = scratch.0.join("song.mp3");
    fs::write(&file, b"x").unwrap();
    assert_eq!(
        validate_new_root(&[], &scratch.0.join("missing")),
        Err(RootError::NotADirectory)
    );
    assert_eq!(validate_new_root(&[], &file), Err(RootError::NotADirectory));
}

#[cfg(windows)]
#[test]
fn a_junction_root_is_rejected_like_the_scanner_refuses_it() {
    use std::process::Command;
    let scratch = Scratch::new("junction");
    let target = scratch.dir("elsewhere");
    let junction = scratch.0.join("linked");
    // The spawn rule (main.rs) covers tests: this process can start the Apple helper.
    let spawn_guard = banana_win32::spawn_guard();
    let made = Command::new("cmd.exe")
        .args(["/C", "mklink", "/J"])
        .arg(&junction)
        .arg(&target)
        .output()
        .unwrap();
    drop(spawn_guard);
    assert!(made.status.success(), "mklink /J works without elevation");
    // The target is a normal folder; the junction that points at it is not.
    assert_eq!(validate_new_root(&[], &target), Ok(text(&target)));
    assert_eq!(
        validate_new_root(&[], &junction),
        Err(RootError::NotADirectory)
    );
    fs::remove_dir(&junction).unwrap();
}

#[cfg(unix)]
#[test]
fn a_symlink_root_is_rejected_like_the_scanner_refuses_it() {
    let scratch = Scratch::new("symlink");
    let target = scratch.dir("elsewhere");
    let link = scratch.0.join("linked");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    assert_eq!(validate_new_root(&[], &link), Err(RootError::NotADirectory));
}

#[test]
fn a_path_over_the_store_byte_cap_is_rejected() {
    let scratch = Scratch::new("long");
    let long = scratch.0.join("x".repeat(banana_store::MAX_ROOT_BYTES));
    assert_eq!(validate_new_root(&[], &long), Err(RootError::BadText));
}

#[test]
fn duplicates_and_nested_folders_are_rejected_in_both_directions() {
    let scratch = Scratch::new("nest");
    let music = scratch.dir("Music");
    let rock = scratch.dir("Music/Rock");
    let existing = [text(&music)];

    assert_eq!(
        validate_new_root(&existing, &music),
        Err(RootError::AlreadyCovered)
    );
    // Case differences name the same Windows folder.
    let shouting = PathBuf::from(text(&music).to_uppercase());
    assert_eq!(
        validate_new_root(&existing, &shouting),
        Err(RootError::AlreadyCovered)
    );
    assert_eq!(
        validate_new_root(&existing, &rock),
        Err(RootError::AlreadyCovered)
    );
    // The reverse: a parent of a listed root.
    let listed_child = [text(&rock)];
    assert_eq!(
        validate_new_root(&listed_child, &music),
        Err(RootError::CoversExisting)
    );
    assert_eq!(
        validate_new_root(&listed_child, &scratch.0),
        Err(RootError::CoversExisting)
    );
}

#[test]
fn at_most_sixteen_roots() {
    assert_eq!(MAX_ROOTS, 16);
    let scratch = Scratch::new("many");
    let mut roots = Vec::new();
    for n in 0..MAX_ROOTS {
        let dir = scratch.dir(&format!("r{n:02}"));
        let added = validate_new_root(&roots, &dir).unwrap();
        roots.push(added);
    }
    assert_eq!(roots.len(), 16);
    let one_more = scratch.dir("r16");
    assert_eq!(
        validate_new_root(&roots, &one_more),
        Err(RootError::TooMany)
    );
    // A duplicate still says why, even when the list is full.
    assert_eq!(
        validate_new_root(&roots, Path::new(&roots[3])),
        Err(RootError::AlreadyCovered)
    );
}
