use crate::*;
use banana_core::ids::TrackIdentity;
use serde_json::json;
use std::path::{Path, PathBuf};

const MAC: bool = cfg!(target_os = "macos");
/// The program of the tests' add-on, named as this system wants it.
const PROGRAM: &str = if MAC { "addon" } else { "addon.exe" };

fn manifest_json() -> serde_json::Value {
    json!({
        "schema": 1,
        "id": "soundcloud-web",
        "name": "SoundCloud (unofficial)",
        "version": "0.1.0",
        "kind": "provider",
        "description": "Searches SoundCloud without an account.",
        "disclaimer": "Using this code to connect to SoundCloud's API is probably forbidden by them. Use at your own risk.",
        "homepage": "https://github.com/banana-music/banana-soundcloud-addon",
        "provider": {
            "source": "soundcloud",
            "executable": format!("bin/{PROGRAM}"),
            "capabilities": ["search", "resolve", "search"]
        }
    })
}

fn parse(value: &serde_json::Value) -> Result<Manifest, ManifestError> {
    parse_manifest(&serde_json::to_vec(value).unwrap(), "soundcloud-web")
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("banana-addon-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn addon(&self, id: &str, manifest: &serde_json::Value, exe: Option<&[u8]>) -> PathBuf {
        let folder = self.0.join(id);
        std::fs::create_dir_all(folder.join("bin")).unwrap();
        std::fs::write(
            folder.join(MANIFEST_FILE),
            serde_json::to_vec(manifest).unwrap(),
        )
        .unwrap();
        if let Some(exe) = exe {
            std::fs::write(folder.join("bin").join(PROGRAM), exe).unwrap();
        }
        folder
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn catalog_search_needs_search_and_its_answer_holds_a_bounded_number_of_artists_and_collections() {
    let mut rich = manifest_json();
    rich["provider"]["capabilities"] = json!(["search", "catalogSearch"]);
    assert_eq!(
        parse(&rich).unwrap().provider.capabilities,
        [Capability::Search, Capability::CatalogSearch]
    );
    rich["provider"]["capabilities"] = json!(["account", "library"]);
    assert_eq!(
        parse_manifest(&serde_json::to_vec(&rich).unwrap(), "soundcloud-web")
            .unwrap()
            .provider
            .capabilities,
        [Capability::Account, Capability::Library]
    );
    // A library belongs to an account.
    rich["provider"]["capabilities"] = json!(["search", "library"]);
    assert_eq!(
        parse_manifest(&serde_json::to_vec(&rich).unwrap(), "soundcloud-web"),
        Err(ManifestError::Invalid)
    );
    rich["provider"]["capabilities"] = json!(["resolve", "catalogSearch"]);
    assert_eq!(parse(&rich), Err(ManifestError::Invalid));

    let frame = encode_frame(&HostMessage::CatalogSearch {
        id: 8,
        query: "inoqx".into(),
    })
    .unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&frame[4..]).unwrap(),
        json!({"type": "catalogSearch", "id": 8, "query": "inoqx"})
    );

    let decode =
        |value: serde_json::Value| AddonMessage::decode(&serde_json::to_vec(&value).unwrap());
    let artist = |n: usize| {
        json!({"id": format!("soundcloud:users:{n}"), "name": format!("a{n}"),
            "permalink": format!("https://soundcloud.com/a{n}")})
    };
    let set = |n: usize| {
        json!({"id": format!("soundcloud:playlists:{n}"), "title": "t", "kind": "playlist", "artist": "a",
            "permalink": format!("https://soundcloud.com/a/sets/s{n}")})
    };
    let answer = |artists: usize, sets: usize| {
        decode(json!({"type": "catalog", "id": 8,
            "artists": (0..artists).map(artist).collect::<Vec<_>>(),
            "collections": (0..sets).map(set).collect::<Vec<_>>()}))
    };
    assert_eq!(answer(0, 0).unwrap().answers(), Some(8));
    assert!(answer(MAX_SEARCH_ARTISTS, MAX_SEARCH_COLLECTIONS).is_ok());
    let mut odd = artist(1);
    odd["email"] = json!("x@example.com");
    for bad in [
        answer(MAX_SEARCH_ARTISTS + 1, 0),
        answer(0, MAX_SEARCH_COLLECTIONS + 1),
        // Both lists are required, and an unknown field inside an artist is refused.
        decode(json!({"type": "catalog", "id": 8, "artists": []})),
        decode(json!({"type": "catalog", "id": 8, "artists": [odd], "collections": []})),
        // The tracks' answer stays as it was: it carries nothing else.
        decode(json!({"type": "results", "id": 8, "tracks": [], "artists": []})),
    ] {
        assert_eq!(bad.unwrap_err(), FrameError::Malformed);
    }
}

#[test]
fn a_good_manifest_is_read_with_its_text_cleaned_and_capabilities_sorted() {
    let manifest = parse(&manifest_json()).unwrap();
    assert_eq!(manifest.id, "soundcloud-web");
    assert_eq!(manifest.kind, Kind::Provider);
    assert_eq!(manifest.provider.source, "soundcloud");
    assert_eq!(manifest.provider.executable, Path::new("bin").join(PROGRAM));
    assert_eq!(
        manifest.provider.capabilities,
        [Capability::Search, Capability::Resolve]
    );
    let mut noisy = manifest_json();
    noisy["name"] = json!("  Sound\u{0}Cloud  ");
    assert_eq!(parse(&noisy).unwrap().name.as_str(), "SoundCloud");
}

/// A cut disclaimer would hide its end from the user, and most scripts take two or three bytes for a letter.
#[test]
fn a_disclaimer_of_600_characters_is_shown_whole_in_every_script() {
    for letter in ["a", "\u{e9}", "\u{416}", "\u{639}", "\u{905}", "\u{65e5}"] {
        let full = letter.repeat(600);
        let mut value = manifest_json();
        value["disclaimer"] = json!(full);
        assert_eq!(parse(&value).unwrap().disclaimer, full, "{letter}");
    }
    let mut value = manifest_json();
    value["disclaimer"] = json!("  Use at\u{7} your own risk. ");
    assert_eq!(parse(&value).unwrap().disclaimer, "Use at your own risk.");
}

#[test]
fn every_manifest_field_is_checked() {
    let bad: Vec<(&str, serde_json::Value)> = vec![
        ("/id", json!("SoundCloud")),
        ("/id", json!("other-id")),
        ("/name", json!("")),
        ("/name", json!("x".repeat(61))),
        // Only control characters: blank once cleaned.
        ("/name", json!("\u{1}\u{7}\u{1b}")),
        ("/disclaimer", json!("\u{0}\u{85}")),
        ("/description", json!("\u{9f}")),
        ("/version", json!("1 0")),
        ("/kind", json!("theme")),
        ("/kind", json!("plugin")),
        ("/disclaimer", json!("")),
        ("/disclaimer", json!("x".repeat(601))),
        ("/disclaimer", json!("\u{65e5}".repeat(601))),
        // 600 characters, but more bytes than every script in everyday use needs for them.
        ("/disclaimer", json!("\u{1f34c}".repeat(600))),
        ("/description", json!("x".repeat(301))),
        ("/homepage", json!("http://example.test")),
        ("/homepage", json!("https://exa mple.test")),
        ("/provider/source", json!("Sound Cloud")),
        ("/provider/source", json!("s")),
        ("/provider/capabilities", json!([])),
        ("/provider/capabilities", json!(["search", "download"])),
        ("/provider/executable", json!(format!("../{PROGRAM}"))),
        (
            "/provider/executable",
            json!(format!("C:/Windows/{PROGRAM}")),
        ),
        ("/provider/executable", json!(format!("/abs/{PROGRAM}"))),
        (
            "/provider/executable",
            json!(format!("bin/{PROGRAM}:stream")),
        ),
        // Not a program of this system.
        (
            "/provider/executable",
            json!(if MAC {
                "bin/addon.exe"
            } else {
                "bin/addon.dll"
            }),
        ),
        ("/provider/executable", json!("")),
        ("/schema", json!(0)),
    ];
    for (pointer, value) in bad {
        let mut manifest = manifest_json();
        *manifest.pointer_mut(pointer).unwrap() = value.clone();
        assert_eq!(
            parse(&manifest),
            Err(ManifestError::Invalid),
            "{pointer} = {value}"
        );
    }
    for field in ["disclaimer", "provider"] {
        let mut manifest = manifest_json();
        manifest.as_object_mut().unwrap().remove(field);
        assert_eq!(
            parse(&manifest),
            Err(ManifestError::Invalid),
            "without {field}"
        );
    }
    let mut extra = manifest_json();
    extra["script"] = json!("alert(1)");
    assert_eq!(parse(&extra), Err(ManifestError::Invalid));
    let mut newer = manifest_json();
    newer["schema"] = json!(2);
    newer["somethingNew"] = json!(true);
    assert_eq!(parse(&newer), Err(ManifestError::NewerSchema));
    let huge = vec![b' '; MAX_MANIFEST_BYTES + 1];
    assert_eq!(parse_manifest(&huge, "x"), Err(ManifestError::Invalid));
}

/// Each system's rule, tested on both.
#[test]
fn a_program_ends_in_exe_on_windows_and_never_on_a_mac() {
    let long = format!("bin/{}", "a".repeat(200));
    let long_exe = format!("{long}.exe");
    for (value, windows, mac) in [
        ("bin/addon.exe", true, false),
        ("bin/Addon.EXE", true, false),
        ("bin/addon", false, true),
        ("addon-1.2", false, true),
        ("bin/addon.exe/run", false, true),
        // What neither takes.
        ("", false, false),
        (".", false, false),
        ("./addon", false, false),
        ("./addon.exe", false, false),
        ("../addon", false, false),
        ("../addon.exe", false, false),
        ("bin/../../addon", false, false),
        ("/bin/sh", false, false),
        ("/bin/sh.exe", false, false),
        ("bin/addon:stream", false, false),
        ("bin/addon.exe:stream", false, false),
        (&long, false, false),
        (&long_exe, false, false),
    ] {
        let takes = |mac| crate::manifest::executable(mac, value).is_some();
        assert_eq!((takes(false), takes(true)), (windows, mac), "{value}");
    }
}

#[test]
fn discovery_lists_add_on_folders_only_and_checks_the_executable_on_disk() {
    let scratch = Scratch::new("discover");
    scratch.addon("soundcloud-web", &manifest_json(), Some(b"MZ fake"));
    // No executable.
    let mut spotify = manifest_json();
    spotify["id"] = json!("spotify");
    scratch.addon("spotify", &spotify, None);
    // A bad manifest still shows, as invalid.
    scratch.addon("broken", &json!({"schema": 1}), None);
    // Not add-ons: a folder whose name is no id, a folder without a manifest, a loose file.
    scratch.addon("Not An Id", &manifest_json(), None);
    std::fs::create_dir_all(scratch.0.join("empty")).unwrap();
    std::fs::write(scratch.0.join("loose.json"), b"{}").unwrap();

    let found = discover(&scratch.0);
    let ids: Vec<_> = found.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(ids, ["broken", "soundcloud-web", "spotify"]);
    assert_eq!(found[0].manifest, Err(Problem::Manifest));
    assert!(found[1].manifest.is_ok());
    assert_eq!(found[2].manifest, Err(Problem::Executable));
    assert!(discover(&scratch.0.join("missing")).is_empty());
}

#[test]
fn discovery_reads_at_most_sixteen_add_ons() {
    let scratch = Scratch::new("many");
    for n in 0..=MAX_ADDONS {
        let id = format!("addon-{n:02}");
        let mut manifest = manifest_json();
        manifest["id"] = json!(id);
        scratch.addon(&id, &manifest, Some(b"MZ"));
    }
    let found = discover(&scratch.0);
    assert_eq!(found.len(), MAX_ADDONS + 1);
    assert!(found[..MAX_ADDONS].iter().all(|d| d.manifest.is_ok()));
    assert_eq!(found[MAX_ADDONS].manifest, Err(Problem::TooMany));
}

#[test]
fn an_add_on_starts_only_when_turned_on_with_the_executable_it_was_turned_on_with() {
    let scratch = Scratch::new("pin");
    let folder = scratch.addon("soundcloud-web", &manifest_json(), Some(b"MZ version one"));
    let found = discover(&scratch.0).remove(0);
    let mut enabled = Enabled::default();
    assert_eq!(enabled.check(&found), Check::Off);

    let exe = executable_path(&found.folder, found.manifest.as_ref().unwrap()).unwrap();
    let hash = hash_file(&exe).unwrap();
    assert_eq!(hash.len(), 64);
    enabled.turn_on("soundcloud-web", hash);
    assert!(matches!(enabled.check(&found), Check::Ready(path) if path == exe));

    // The saved choice survives a round trip; a damaged file turns everything off.
    let saved = Enabled::parse(&enabled.to_bytes());
    assert_eq!(saved, enabled);
    assert_eq!(Enabled::parse(b"{not json"), Enabled::default());
    assert_eq!(
        Enabled::parse(br#"{"enabled":{"soundcloud-web":"not-a-hash"}}"#),
        Enabled::default()
    );

    // A changed file is not started until it is turned on again.
    std::fs::write(folder.join("bin").join(PROGRAM), b"MZ version two").unwrap();
    assert_eq!(enabled.check(&found), Check::Changed);
    assert!(enabled.turn_off("soundcloud-web"));
    assert_eq!(enabled.check(&found), Check::Off);

    // Uninstalled add-ons drop out of the file, with their sandbox, even when they were turned off first.
    enabled.turn_on("gone", "0".repeat(64));
    enabled.turn_on("off-then-gone", "0".repeat(64));
    assert!(enabled.turn_off("off-then-gone"));
    assert!(
        String::from_utf8(enabled.to_bytes())
            .unwrap()
            .contains("off-then-gone")
    );
    assert_eq!(Enabled::parse(&enabled.to_bytes()), enabled);
    let removed = enabled.remove_deleted(|id| id != "soundcloud-web");
    assert!(removed.changed);
    assert_eq!(removed.sandboxes, ["gone", "off-then-gone"]);
    assert_eq!(enabled.pinned("gone"), None);
    // A sandbox that could not be removed is named again, until it is gone. That alone is nothing to save.
    enabled.sandbox_removed("off-then-gone");
    let again = enabled.remove_deleted(|id| id != "soundcloud-web");
    assert_eq!(again.sandboxes, ["gone"]);
    assert!(!again.changed);
    enabled.sandbox_removed("gone");
    assert_eq!(
        enabled.remove_deleted(|id| id != "soundcloud-web"),
        Removed::default()
    );
    assert_eq!(
        Enabled::parse(br#"{"enabled":{},"sandboxed":["Not An Id"]}"#),
        Enabled::default()
    );
}

/// What an install records for the add-on in `folder`.
fn release_of(folder: &Path) -> Release {
    Release {
        executable: hash_file(&folder.join("bin").join(PROGRAM)).unwrap(),
        package: folder_digest(folder).unwrap(),
    }
}

#[test]
fn only_the_release_record_makes_a_pinned_add_on_verified() {
    const ID: &str = "soundcloud-web";
    let scratch = Scratch::new("verified");
    let folder = scratch.addon(ID, &manifest_json(), Some(b"the program"));
    let release = release_of(&folder);
    let signed = release.executable.clone();
    let mut enabled = Enabled::default();
    // On, but never installed from a release: a hand-copied folder with an official id.
    enabled.turn_on(ID, signed.clone());
    assert!(!enabled.is_verified(ID, &folder));
    // Recorded by an install, and pinned to that same program.
    enabled.mark_verified(ID, release.clone());
    assert!(enabled.is_verified(ID, &folder));
    // The record survives a round trip, and an old file without one reads as nothing verified.
    assert_eq!(Enabled::parse(&enabled.to_bytes()), enabled);
    assert!(Enabled::parse(&enabled.to_bytes()).is_verified(ID, &folder));
    let old = Enabled::parse(format!(r#"{{"enabled":{{"{ID}":"{signed}"}}}}"#).as_bytes());
    assert_eq!(old.pinned(ID), Some(signed.as_str()));
    assert!(!old.is_verified(ID, &folder));
    // Turned on over a different program, or waiting for the user after an update, or off: not verified.
    enabled.turn_on(ID, "b".repeat(64));
    assert!(!enabled.is_verified(ID, &folder));
    enabled.turn_on(ID, signed.clone());
    assert!(enabled.is_verified(ID, &folder));
    assert!(enabled.require_agreement(ID));
    assert!(!enabled.is_verified(ID, &folder));
    enabled.turn_on(ID, signed.clone());
    assert!(enabled.turn_off(ID));
    assert!(!enabled.is_verified(ID, &folder));
    // A record is not a pin: it does not turn anything on.
    assert_eq!(enabled.pinned(ID), None);
    // A damaged record turns everything off, like a damaged pin.
    for bad in [
        format!(r#"{{"enabled":{{}},"verified":{{"{ID}":"{signed}"}}}}"#),
        format!(
            r#"{{"enabled":{{}},"verified":{{"{ID}":{{"executable":"{signed}","package":"no"}}}}}}"#
        ),
        format!(
            r#"{{"enabled":{{}},"verified":{{"Not An Id":{{"executable":"{signed}","package":"{signed}"}}}}}}"#
        ),
    ] {
        assert_eq!(Enabled::parse(bad.as_bytes()), Enabled::default(), "{bad}");
    }
    // Uninstalling forgets it, and a deleted folder's record goes with its pin.
    assert!(enabled.forget_verified(ID));
    assert!(!enabled.forget_verified(ID));
    enabled.mark_verified("gone", release);
    let removed = enabled.remove_deleted(|id| id == "gone");
    assert!(removed.changed);
    assert!(
        !String::from_utf8(enabled.to_bytes())
            .unwrap()
            .contains("verified")
    );
}

#[test]
fn a_deeply_nested_release_the_list_allows_still_has_a_digest() {
    let scratch = Scratch::new("digest-deep");
    let folder = scratch.0.join("soundcloud-web");
    // As many files as a list may name, each in folders of its own: several hundred folders in all.
    let paths: Vec<PathBuf> = (0..MAX_PACKAGE_FILES)
        .map(|number| PathBuf::from(format!("{number}/{}file", "a/".repeat(20))))
        .collect();
    for path in &paths {
        std::fs::create_dir_all(folder.join(path).parent().unwrap()).unwrap();
        std::fs::write(folder.join(path), b"x").unwrap();
    }
    let hash = hash_file(&folder.join(&paths[0])).unwrap();
    assert_eq!(
        folder_digest(&folder),
        package_digest(paths.iter().map(|path| (path.as_path(), hash.as_str())))
    );
}

#[test]
fn a_start_check_answers_like_the_two_checks_it_joins() {
    const ID: &str = "soundcloud-web";
    let scratch = Scratch::new("start-check");
    let folder = scratch.addon(ID, &manifest_json(), Some(b"the program"));
    let exe = folder.join("bin").join(PROGRAM);
    let release = release_of(&folder);
    let found = || discover(&scratch.0).remove(0);
    let mut enabled = Enabled::default();
    // Both separate checks must agree with it in every step.
    let start = |enabled: &Enabled| {
        let (check, verified) = enabled.check_start(&found());
        assert_eq!(check, enabled.check(&found()));
        let ready = matches!(check, Check::Ready(_));
        assert_eq!(verified, ready && enabled.is_verified(ID, &folder));
        (check, verified)
    };
    assert_eq!(start(&enabled), (Check::Off, false));
    // Copied in by hand: it may start, but it is no release.
    enabled.turn_on(ID, release.executable.clone());
    assert!(matches!(start(&enabled), (Check::Ready(_), false)));
    enabled.mark_verified(ID, release.clone());
    assert!(matches!(start(&enabled), (Check::Ready(_), true)));
    // A library planted beside the program: the program is still the pinned one, the folder isn't the release.
    let library = folder.join("bin").join("version.dll");
    std::fs::write(&library, b"planted").unwrap();
    assert!(matches!(start(&enabled), (Check::Ready(_), false)));
    // The same with so many files that the folder can't be a release at all.
    for number in 0..MAX_PACKAGE_FILES {
        std::fs::write(folder.join(format!("extra-{number}")), b"x").unwrap();
    }
    assert!(matches!(start(&enabled), (Check::Ready(_), false)));
    for number in 0..MAX_PACKAGE_FILES {
        std::fs::remove_file(folder.join(format!("extra-{number}"))).unwrap();
    }
    std::fs::remove_file(&library).unwrap();
    assert!(matches!(start(&enabled), (Check::Ready(_), true)));
    // Another program in its place never starts, with or without the record.
    std::fs::write(&exe, b"another program").unwrap();
    assert_eq!(start(&enabled), (Check::Changed, false));
    enabled.forget_verified(ID);
    assert_eq!(start(&enabled), (Check::Changed, false));
    // The user agreed to that program, which the release record doesn't name.
    enabled.turn_on(ID, hash_file(&exe).unwrap());
    enabled.mark_verified(ID, release);
    assert!(matches!(start(&enabled), (Check::Ready(_), false)));
    // After an update it waits for the user.
    assert!(enabled.require_agreement(ID));
    assert_eq!(start(&enabled), (Check::Changed, false));
}

#[test]
fn a_folder_digest_changes_with_any_file_and_matches_the_signed_list() {
    let scratch = Scratch::new("digest");
    let folder = scratch.addon("soundcloud-web", &manifest_json(), Some(b"the program"));
    let digest = folder_digest(&folder).unwrap();
    // The same digest as the list of those files, whatever its order or the case of its paths.
    let exe = hash_file(&folder.join("bin").join(PROGRAM)).unwrap();
    let manifest = hash_file(&folder.join(MANIFEST_FILE)).unwrap();
    let other_case = Path::new("Bin").join(PROGRAM.replace("addon", "Addon"));
    let listed = [
        (other_case.as_path(), exe.as_str()),
        (Path::new(MANIFEST_FILE), manifest.as_str()),
    ];
    assert_eq!(package_digest(listed), Some(digest.clone()));
    assert_ne!(package_digest([listed[0]]), Some(digest.clone()));
    // An empty folder holds no code, so it changes nothing.
    std::fs::create_dir(folder.join("empty")).unwrap();
    assert_eq!(folder_digest(&folder), Some(digest.clone()));
    // A library added beside the program, a changed file and a missing one all change it.
    let library = folder.join("bin").join("version.dll");
    std::fs::write(&library, b"planted").unwrap();
    assert_ne!(folder_digest(&folder), Some(digest.clone()));
    std::fs::remove_file(&library).unwrap();
    assert_eq!(folder_digest(&folder), Some(digest.clone()));
    let mut edited = std::fs::read(folder.join(MANIFEST_FILE)).unwrap();
    edited.push(b' ');
    std::fs::write(folder.join(MANIFEST_FILE), edited).unwrap();
    assert_ne!(folder_digest(&folder), Some(digest.clone()));
    std::fs::remove_file(folder.join(MANIFEST_FILE)).unwrap();
    assert_ne!(folder_digest(&folder), Some(digest));
    // More files than any release has is not a release.
    for number in 0..MAX_PACKAGE_FILES {
        std::fs::write(folder.join(format!("extra-{number}")), b"x").unwrap();
    }
    assert_eq!(folder_digest(&folder), None);
}

/// Each system's rule, tested on both.
#[test]
fn on_a_mac_the_finders_own_file_is_no_part_of_a_folder() {
    let scratch = Scratch::new("digest-finder");
    let folder = scratch.addon("soundcloud-web", &manifest_json(), Some(b"the program"));
    let digest = folder_digest(&folder).unwrap();
    let same =
        |mac| crate::discover::folder_digest_on(mac, &folder).is_some_and(|found| found == digest);
    let finder = [".DS_Store", "bin/.DS_Store"].map(|name| folder.join(name));
    for file in &finder {
        std::fs::write(file, b"Bud1").unwrap();
        assert!(same(true), "{file:?}");
        assert!(!same(false), "{file:?}");
    }
    assert_eq!(folder_digest(&folder).is_some_and(|d| d == digest), MAC);
    // Only that name, and only a plain file.
    for name in [
        ".DS_Store2",
        "bin/DS_Store",
        "bin/.DS_Store.dylib",
        "._.DS_Store",
    ] {
        let other = folder.join(name);
        std::fs::write(&other, b"Bud1").unwrap();
        assert!(!same(true), "{name}");
        std::fs::remove_file(&other).unwrap();
    }
    assert!(same(true));
    let [_, inside] = &finder;
    std::fs::remove_file(inside).unwrap();
    std::fs::create_dir(inside).unwrap();
    std::fs::write(inside.join("planted"), b"x").unwrap();
    assert!(!same(true));
    std::fs::remove_dir_all(inside).unwrap();
    assert!(same(true));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(folder.join("bin").join(PROGRAM), inside).unwrap();
        assert!(!same(true));
    }
}

/// A start reads the files once and leaves the same one out. An add-on whose folder was looked at stays the release.
#[test]
fn on_a_mac_a_start_passes_over_the_finders_own_file_too() {
    const ID: &str = "soundcloud-web";
    let scratch = Scratch::new("start-finder");
    let folder = scratch.addon(ID, &manifest_json(), Some(b"the program"));
    let release = release_of(&folder);
    let mut enabled = Enabled::default();
    enabled.turn_on(ID, release.executable.clone());
    enabled.mark_verified(ID, release);
    let start = || enabled.check_start(&discover(&scratch.0).remove(0));
    assert!(matches!(start(), (Check::Ready(_), true)));
    std::fs::write(folder.join("bin").join(".DS_Store"), b"Bud1").unwrap();
    assert!(matches!(start(), (Check::Ready(_), verified) if verified == MAC));
}

#[test]
fn the_page_view_names_a_problem_by_a_fixed_code_only() {
    let scratch = Scratch::new("view");
    scratch.addon("soundcloud-web", &manifest_json(), Some(b"MZ"));
    scratch.addon("broken", &json!({"schema": 1, "name": "<b>x</b>"}), None);
    let found = discover(&scratch.0);
    let broken = serde_json::to_value(view(&found[0], true, AddonState::Invalid, None)).unwrap();
    // Turned on stays visible when the add-on cannot be read, so it can be switched off.
    assert_eq!(broken["enabled"], true);
    assert_eq!(broken["state"], "invalid");
    assert_eq!(broken["problem"], "manifest");
    assert_eq!(broken["name"], "broken");
    assert_eq!(broken["disclaimer"], serde_json::Value::Null);
    let good = serde_json::to_value(view(&found[1], false, AddonState::On, None)).unwrap();
    assert_eq!(good["enabled"], false);
    assert!(good.get("notice").is_none());
    assert_eq!(good["state"], "on");
    assert_eq!(good["source"], "soundcloud");
    assert_eq!(good["capabilities"], json!(["search", "resolve"]));
    assert_eq!(good["kind"], "provider");
    assert!(good.get("problem").is_none());
    let failed = serde_json::to_value(view(
        &found[1],
        true,
        AddonState::Failed,
        Some("didNotStart"),
    ))
    .unwrap();
    assert_eq!(failed["problem"], "didNotStart");
    let card = catalog_view(
        official("soundcloud-web").unwrap(),
        AddonState::Available,
        None,
    );
    assert!(!card.enabled && card.official);

    // After an update the add-on stays on, and even the same executable waits for the user.
    let mut enabled = Enabled::default();
    assert!(!enabled.require_agreement("soundcloud-web"));
    assert_eq!(enabled.check(&found[1]), Check::Off);
    let exe = executable_path(&found[1].folder, found[1].manifest.as_ref().unwrap()).unwrap();
    enabled.turn_on("soundcloud-web", hash_file(&exe).unwrap());
    assert!(enabled.require_agreement("soundcloud-web"));
    assert_eq!(enabled.check(&found[1]), Check::Changed);
    assert_eq!(Enabled::parse(&enabled.to_bytes()), enabled);
}

#[test]
fn frames_carry_one_known_message_each_within_their_limits() {
    let frame = encode_frame(&HostMessage::Search {
        id: 7,
        query: "daft punk".into(),
    })
    .unwrap();
    assert_eq!(
        u32::from_le_bytes(frame[..4].try_into().unwrap()) as usize,
        frame.len() - 4
    );
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&frame[4..]).unwrap(),
        json!({"type": "search", "id": 7, "query": "daft punk"})
    );
    assert_eq!(
        serde_json::to_value(HostMessage::Hello {
            protocol: PROTOCOL,
            banana: "0.0.0".into(),
            sign_in_window: false,
        })
        .unwrap(),
        json!({"type": "hello", "protocol": 1, "banana": "0.0.0"})
    );
    assert_eq!(
        serde_json::to_value(HostMessage::Shutdown).unwrap(),
        json!({"type": "shutdown"})
    );
    assert_eq!(
        encode_frame(&HostMessage::Search {
            id: 1,
            query: "x".repeat(MAX_TO_ADDON)
        }),
        Err(FrameError::TooLarge)
    );

    let body = |value: serde_json::Value| {
        let bytes = serde_json::to_vec(&value).unwrap();
        let mut frame = (bytes.len() as u32).to_le_bytes().to_vec();
        frame.extend(bytes);
        frame
    };
    let mut stream = body(json!({"type": "hello", "protocol": 1, "capabilities": ["search"]}));
    stream.extend(body(
        json!({"type": "error", "id": 3, "code": "rateLimited", "retryAfterMs": 2000}),
    ));
    let mut reader = FrameReader::new(stream.as_slice());
    let hello = AddonMessage::decode(&reader.next_frame().unwrap().unwrap()).unwrap();
    assert_eq!(
        hello,
        AddonMessage::Hello {
            protocol: 1,
            capabilities: vec![Capability::Search],
            name: None,
            cover_only: false,
            quality: false,
        }
    );
    assert_eq!(hello.answers(), None);
    let error = AddonMessage::decode(&reader.next_frame().unwrap().unwrap()).unwrap();
    assert_eq!(error.answers(), Some(3));
    assert_eq!(reader.next_frame(), Ok(None));

    // A frame cut short, or longer than allowed, breaks the stream.
    let mut cut = body(json!({"type": "error", "id": 1, "code": "failed"}));
    cut.truncate(cut.len() - 2);
    assert_eq!(
        FrameReader::new(cut.as_slice()).next_frame(),
        Err(FrameError::Broken)
    );
    let huge = ((MAX_FROM_ADDON + 1) as u32).to_le_bytes();
    assert_eq!(
        FrameReader::new(&huge[..]).next_frame(),
        Err(FrameError::TooLarge)
    );

    for bad in [
        json!({"type": "playback", "state": "playing"}),
        json!({"type": "error", "id": 1, "code": "failed", "extra": 1}),
        json!({"type": "error", "id": -1, "code": "failed"}),
        json!({"type": "error", "id": 1, "code": "boom"}),
        json!({"type": "hello", "protocol": 1, "capabilities": ["search"], "name": "x".repeat(61)}),
        json!({"type": "results", "id": 1, "tracks": vec![json!({"id": "a", "title": "t", "artist": "a"}); MAX_TRACKS + 1]}),
        json!({"type": "results", "id": 1, "tracks": [{"id": "a", "title": "t", "artist": "a", "html": "<b>"}]}),
        json!("hello"),
    ] {
        let bytes = serde_json::to_vec(&bad).unwrap();
        assert_eq!(
            AddonMessage::decode(&bytes),
            Err(FrameError::Malformed),
            "{bad}"
        );
    }
}

#[test]
fn soundcloud_tracks_keep_their_own_permalink_and_credit_and_others_wait_for_playback() {
    let track = |value: serde_json::Value| serde_json::from_value::<AddonTrack>(value).unwrap();
    let good = track(json!({
        "id": "soundcloud:tracks:123",
        "title": "  Song <b>One</b> ",
        "artist": "Uploader",
        "durationMs": 215000,
        "permalink": "https://soundcloud.com/uploader/song-one"
    }));
    let meta = to_track_meta("soundcloud", &good, false).unwrap();
    assert_eq!(
        meta.identity,
        TrackIdentity::SoundCloud(
            banana_core::soundcloud::Permalink::parse("https://soundcloud.com/uploader/song-one")
                .unwrap()
        )
    );
    assert_eq!(meta.title.as_str(), "Song <b>One</b>");
    assert_eq!(meta.artist.as_str(), "Uploader");
    assert_eq!(meta.duration_ms, Some(215_000));

    let changed = |pointer: &str, value: serde_json::Value| {
        let mut raw = json!({
            "id": "soundcloud:tracks:123",
            "title": "Song",
            "artist": "Uploader",
            "permalink": "https://soundcloud.com/uploader/song-one"
        });
        *raw.pointer_mut(pointer).unwrap() = value;
        track(raw)
    };
    for bad in [
        changed("/artist", json!("   ")),
        changed("/title", json!("")),
        changed("/title", json!("x".repeat(513))),
        changed("/id", json!("has space")),
        changed(
            "/permalink",
            json!("https://soundcloud.com/uploader/sets/mix"),
        ),
        changed("/permalink", json!("https://evil.test/uploader/song")),
        changed("/permalink", serde_json::Value::Null),
    ] {
        assert_eq!(to_track_meta("soundcloud", &bad, false), None, "{bad:?}");
    }
    assert_eq!(
        to_track_meta("soundcloud", &changed("/id", json!("x")), false).map(|m| m.duration_ms),
        Some(None)
    );
    // No identity yet for sources Banana cannot play.
    assert_eq!(to_track_meta("spotify", &good, false), None);
    // With an add-on that plays it, the track keeps its source and id; the add-on's link is not needed.
    let of_spotify = |id: &str| track(json!({"id": id, "title": "Song", "artist": "Band"}));
    let song = of_spotify("spotify:track:2TpxZ7JUBn3uw46aR7qd6V");
    let played = to_track_meta("spotify", &song, true).unwrap();
    assert_eq!(
        serde_json::to_value(&played.identity).unwrap(),
        json!({"addon": {"source": "spotify", "id": "spotify:track:2TpxZ7JUBn3uw46aR7qd6V"}})
    );
    assert_eq!(to_track_meta("spotify", &song, false), None);
    assert_eq!(to_track_meta("local", &good, true), None);
    for bad in [
        "soundcloud:tracks:123",
        "spotify:track:abc",
        "spotify:track:2TpxZ7JUBn3uw46aR7qd6",
        "spotify:track:2TpxZ7JUBn3uw46aR7qd6VV",
        "spotify:track:2TpxZ7JUBn3uw46aR7qd6-",
        "spotify:album:2TpxZ7JUBn3uw46aR7qd6V",
        "2TpxZ7JUBn3uw46aR7qd6V",
    ] {
        assert_eq!(
            to_track_meta("spotify", &of_spotify(bad), true),
            None,
            "{bad}"
        );
    }

    // The album is optional: a blank, control-only or oversized one is left out and the track stays.
    let album = |value: &str| {
        let raw = json!({
            "id": "soundcloud:tracks:123", "title": "Song", "artist": "Uploader", "album": value,
            "permalink": "https://soundcloud.com/uploader/song-one"
        });
        to_track_meta("soundcloud", &track(raw), true)
            .map(|meta| meta.album.map(|a| a.as_str().to_owned()))
    };
    assert_eq!(album("Night Drives"), Some(Some("Night Drives".to_owned())));
    for blank in ["", "   ", "\u{1}\u{2}", &"x".repeat(513)] {
        assert_eq!(album(blank), Some(None), "{blank:?}");
    }
}

#[test]
fn an_account_answer_carries_a_sign_in_link_only_while_one_waits_and_only_https() {
    let decode =
        |value: serde_json::Value| AddonMessage::decode(&serde_json::to_vec(&value).unwrap());
    let account = |extra: serde_json::Value| {
        let mut message = json!({"type": "account", "id": 1, "signedIn": false});
        for (key, value) in extra.as_object().unwrap() {
            message[key] = value.clone();
        }
        message
    };
    assert!(
        decode(account(json!({
            "authUrl": "https://accounts.spotify.com/authorize?client_id=a&scope=x%20y",
            "userCode": "ABCD-1234"
        })))
        .is_ok()
    );
    assert!(decode(account(json!({"authUrl": "https://spotify.com/pair"}))).is_ok());

    let long = format!("https://example.com/{}", "a".repeat(MAX_AUTH_URL_BYTES));
    for bad in [
        json!({"authUrl": "http://spotify.com/pair"}),
        json!({"authUrl": "file:///C:/Windows/System32/calc.exe"}),
        json!({"authUrl": "https://localhost/pair"}),
        json!({"authUrl": "https://spotify.com@evil.example/pair"}),
        json!({"authUrl": "https://spotify.com/pair page"}),
        json!({"authUrl": "https://spotify.com/\"x"}),
        json!({"authUrl": long}),
        json!({"userCode": "ABCD-1234"}),
        json!({"authUrl": "https://spotify.com/pair", "userCode": ""}),
        json!({"authUrl": "https://spotify.com/pair", "userCode": "<b>"}),
        json!({"authUrl": "https://spotify.com/pair", "userCode": "A".repeat(MAX_USER_CODE_CHARS + 1)}),
        json!({"signedIn": true, "authUrl": "https://spotify.com/pair"}),
    ] {
        assert_eq!(
            decode(account(bad.clone())),
            Err(FrameError::Malformed),
            "{bad}"
        );
    }
}

#[test]
fn playback_messages_have_stable_wire_names_and_bounded_times() {
    assert_eq!(
        serde_json::to_value(HostMessage::Play {
            id: 4,
            track: "spotify:track:abc".into(),
            position_ms: 1500
        })
        .unwrap(),
        json!({"type": "play", "id": 4, "track": "spotify:track:abc", "positionMs": 1500})
    );
    assert_eq!(
        serde_json::to_value(HostMessage::Volume { id: 4, percent: 80 }).unwrap(),
        json!({"type": "volume", "id": 4, "percent": 80})
    );
    let decode =
        |value: serde_json::Value| AddonMessage::decode(&serde_json::to_vec(&value).unwrap());
    assert!(
        decode(json!({"type": "playback", "id": 4, "state": "playing", "positionMs": 10, "durationMs": 20}))
            .is_ok()
    );
    // A reason Banana knows, and one from a later add-on that it reads as none.
    assert!(matches!(
        decode(
            json!({"type": "playback", "id": 4, "state": "failed", "positionMs": 0, "reason": "keyRefused"})
        ),
        Ok(AddonMessage::Playback {
            reason: Some(crate::FailReason::KeyRefused),
            ..
        })
    ));
    assert!(matches!(
        decode(
            json!({"type": "playback", "id": 4, "state": "failed", "positionMs": 0, "reason": "later"})
        ),
        Ok(AddonMessage::Playback {
            reason: Some(crate::FailReason::Other),
            ..
        })
    ));
    let day = 24 * 60 * 60 * 1000 + 1;
    for bad in [
        json!({"type": "playback", "id": 4, "state": "buffering", "positionMs": 0}),
        json!({"type": "playback", "id": 4, "state": "playing"}),
        json!({"type": "playback", "id": 4, "state": "playing", "positionMs": day}),
        json!({"type": "playback", "id": 4, "state": "playing", "positionMs": 0, "durationMs": day}),
        json!({"type": "playback", "id": 4, "state": "playing", "positionMs": 0, "extra": 1}),
    ] {
        assert_eq!(decode(bad.clone()), Err(FrameError::Malformed), "{bad}");
    }
}

#[test]
fn browse_messages_validate_and_clean_artist_and_collection_views() {
    assert_eq!(
        serde_json::to_value(HostMessage::Artist {
            id: 7,
            target: "https://soundcloud.com/uploader".into()
        })
        .unwrap(),
        json!({"type": "artist", "id": 7, "ref": "https://soundcloud.com/uploader"})
    );
    assert_eq!(
        serde_json::to_value(HostMessage::Collection {
            id: 8,
            target: "https://soundcloud.com/uploader/sets/ep".into(),
            cover_only: false,
        })
        .unwrap(),
        json!({"type": "collection", "id": 8, "ref": "https://soundcloud.com/uploader/sets/ep"}),
        "as before the field: left out, not false"
    );
    assert_eq!(
        serde_json::to_value(HostMessage::Collection {
            id: 9,
            target: "spotify:playlist:x".into(),
            cover_only: true,
        })
        .unwrap(),
        json!({"type": "collection", "id": 9, "ref": "spotify:playlist:x", "coverOnly": true})
    );

    let artist_msg = AddonMessage::decode(
        &serde_json::to_vec(&json!({
            "type": "artist",
            "id": 7,
            "artist": {
                "id": "soundcloud:users:42",
                "name": "  Uploader ",
                "permalink": "https://www.soundcloud.com/uploader/?si=1",
                "avatarUrl": "https://i1.sndcdn.com/avatars-42.jpg",
                "location": "Warsaw, PL",
                "followersCount": 120
            },
            "tracks": [],
            "collections": [{
                "id": "soundcloud:playlists:9",
                "title": "Night EP",
                "kind": "ep",
                "artist": "Uploader",
                "permalink": "https://m.soundcloud.com/uploader/sets/night-ep/",
                "releaseYear": "2025",
                "trackCount": 4
            }]
        }))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(artist_msg.answers(), Some(7));
    let AddonMessage::Artist {
        artist,
        collections,
        ..
    } = artist_msg
    else {
        panic!("expected artist");
    };
    let view = to_artist_view("soundcloud", &artist).unwrap();
    assert_eq!(view.name.as_str(), "Uploader");
    assert_eq!(view.permalink, "https://soundcloud.com/uploader");
    let view_json = serde_json::to_string(&view).unwrap();
    assert!(
        !view_json.contains("sndcdn.com"),
        "raw remote avatar URL must not reach the page"
    );

    let summary = to_collection_summary_view("soundcloud", &collections[0]).unwrap();
    assert_eq!(summary.kind, CollectionKind::Ep);
    assert_eq!(
        summary.permalink,
        "https://soundcloud.com/uploader/sets/night-ep"
    );
    assert_eq!(summary.release_year.as_deref(), Some("2025"));

    let col_msg = AddonMessage::decode(
        &serde_json::to_vec(&json!({
            "type": "collection",
            "id": 8,
            "collection": {
                "id": "soundcloud:playlists:9",
                "title": "Night EP",
                "kind": "album",
                "artist": "Uploader",
                "artistPermalink": "https://soundcloud.com/uploader/",
                "permalink": "https://soundcloud.com/uploader/sets/night-ep",
                "artworkUrl": "https://i1.sndcdn.com/artworks-9.jpg",
                "releaseYear": "2025"
            },
            "tracks": []
        }))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(col_msg.answers(), Some(8));
    let AddonMessage::Collection { collection, .. } = col_msg else {
        panic!("expected collection");
    };
    let col_view = to_collection_view("soundcloud", &collection).unwrap();
    assert_eq!(
        col_view.artist_permalink.as_deref(),
        Some("https://soundcloud.com/uploader")
    );
    assert!(
        !serde_json::to_string(&col_view)
            .unwrap()
            .contains("sndcdn.com")
    );

    // A page of an artist's tracks: the first request has no cursor, a later one has, and the answer's `next` is bounded.
    assert_eq!(
        serde_json::to_value(HostMessage::ArtistTracks {
            id: 9,
            target: "https://soundcloud.com/uploader".into(),
            cursor: None
        })
        .unwrap(),
        json!({"type": "artistTracks", "id": 9, "ref": "https://soundcloud.com/uploader"})
    );
    assert_eq!(
        serde_json::to_value(HostMessage::ArtistTracks {
            id: 10,
            target: "https://soundcloud.com/uploader".into(),
            cursor: Some("o=1&n=2".into())
        })
        .unwrap(),
        json!({"type": "artistTracks", "id": 10, "ref": "https://soundcloud.com/uploader", "cursor": "o=1&n=2"})
    );
    let page = AddonMessage::decode(
        &serde_json::to_vec(
            &json!({"type": "artistTracks", "id": 9, "tracks": [], "next": "o=1&n=2"}),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(page.answers(), Some(9));
    assert!(matches!(
        page,
        AddonMessage::ArtistTracks { next: Some(ref next), .. } if next == "o=1&n=2"
    ));
    let last = AddonMessage::decode(
        &serde_json::to_vec(&json!({"type": "artistTracks", "id": 10, "tracks": []})).unwrap(),
    )
    .unwrap();
    assert!(matches!(
        last,
        AddonMessage::ArtistTracks {
            next: None,
            incomplete: false,
            ..
        }
    ));
    let cut = AddonMessage::decode(
        &serde_json::to_vec(
            &json!({"type": "artistTracks", "id": 11, "tracks": [], "incomplete": true}),
        )
        .unwrap(),
    )
    .unwrap();
    assert!(matches!(
        cut,
        AddonMessage::ArtistTracks {
            next: None,
            incomplete: true,
            ..
        }
    ));
    for bad in [
        json!({"type": "artistTracks", "id": 9, "tracks": [], "next": ""}),
        json!({"type": "artistTracks", "id": 9, "tracks": [], "next": "has space"}),
        json!({"type": "artistTracks", "id": 9, "tracks": [], "next": "a".repeat(401)}),
        json!({"type": "artistTracks", "id": 9, "tracks": [], "extra": 1}),
        json!({"type": "artistTracks", "tracks": []}),
    ] {
        assert_eq!(
            AddonMessage::decode(&serde_json::to_vec(&bad).unwrap()),
            Err(FrameError::Malformed),
            "{bad}"
        );
    }

    // A page of the signed-in account's library: the same cursor, and only the kind of the list asked for.
    for (list, word) in [
        (LibraryList::Likes, "likes"),
        (LibraryList::Playlists, "playlists"),
        (LibraryList::LikedPlaylists, "likedPlaylists"),
        (LibraryList::Following, "following"),
    ] {
        assert_eq!(
            serde_json::to_value(HostMessage::Library {
                id: 12,
                list,
                cursor: None
            })
            .unwrap(),
            json!({"type": "library", "id": 12, "list": word})
        );
    }
    assert_eq!(
        serde_json::to_value(HostMessage::Library {
            id: 13,
            list: LibraryList::Likes,
            cursor: Some("likes~7~offset=1".into())
        })
        .unwrap(),
        json!({"type": "library", "id": 13, "list": "likes", "cursor": "likes~7~offset=1"})
    );
    let decode =
        |value: serde_json::Value| AddonMessage::decode(&serde_json::to_vec(&value).unwrap());
    let page = decode(json!({"type": "library", "id": 13, "next": "likes~7~offset=2"})).unwrap();
    assert_eq!(page.answers(), Some(13));
    assert!(matches!(
        page,
        AddonMessage::Library {
            next: Some(_),
            incomplete: false,
            ..
        }
    ));
    assert!(matches!(
        decode(json!({"type": "error", "id": 13, "code": "signedOut"})).unwrap(),
        AddonMessage::Error {
            code: ErrorCode::SignedOut,
            ..
        }
    ));
    let artist =
        json!({"id": "soundcloud:users:1", "name": "a", "permalink": "https://soundcloud.com/a"});
    for bad in [
        json!({"type": "library", "id": 13, "next": "has space"}),
        json!({"type": "library", "id": 13, "total": 3}),
        json!({"type": "library", "id": 13, "artists": vec![artist; 51]}),
        json!({"type": "library"}),
    ] {
        assert_eq!(decode(bad), Err(FrameError::Malformed));
    }

    let too_many: Vec<serde_json::Value> = (0..=MAX_TRACKS)
        .map(|n| json!({"id": format!("sc-{n}"), "title": "t", "artist": "a", "permalink": "https://soundcloud.com/a/b"}))
        .collect();
    assert_eq!(
        AddonMessage::decode(
            &serde_json::to_vec(&json!({"type": "artistTracks", "id": 9, "tracks": too_many}))
                .unwrap()
        ),
        Err(FrameError::Malformed)
    );

    assert!(is_browse_ref("https://soundcloud.com/uploader"));
    assert!(!is_browse_ref(""));
    assert!(!is_browse_ref("https://soundcloud.com/<bad>"));
    assert_eq!(
        canonical_soundcloud_user("https://soundcloud.com/discover"),
        None
    );
    assert_eq!(
        canonical_soundcloud_set("https://soundcloud.com/uploader/track"),
        None
    );
}

const ARTIST: &str = "spotify:artist:0OdUWJ0sBjDrqHygGUXeCF";
const ALBUM: &str = "spotify:album:4aawyAB9vmqN3uQ7FjRGTy";

#[test]
fn a_spotify_page_is_asked_for_by_its_own_kind_of_id_only() {
    use BrowseKind::{Artist, Collection};
    assert_eq!(
        browse_ref("spotify", Artist, ARTIST).as_deref(),
        Some(ARTIST)
    );
    assert_eq!(
        browse_ref("spotify", Collection, ALBUM).as_deref(),
        Some(ALBUM)
    );
    assert_eq!(browse_ref("spotify", Artist, ALBUM), None);
    assert_eq!(browse_ref("spotify", Collection, ARTIST), None);
    for bad in [
        "",
        "0OdUWJ0sBjDrqHygGUXeCF",
        "spotify:artist:",
        "spotify:artist:0OdUWJ0sBjDrqHygGUXeC",
        "spotify:artist:0OdUWJ0sBjDrqHygGUXeCFF",
        "spotify:artist:0OdUWJ0sBjDrqHygGUXe/F",
        "spotify:artist:0OdUWJ0sBjDrqHygGUXe\u{e9}",
        "https://open.spotify.com/artist/0OdUWJ0sBjDrqHygGUXeCF",
        "https://soundcloud.com/uploader",
    ] {
        assert_eq!(browse_ref("spotify", Artist, bad), None, "{bad}");
    }
    // SoundCloud keeps the check it had, whatever kind of page is asked for.
    for same in [
        "https://soundcloud.com/uploader",
        "https://soundcloud.com/uploader/sets/night-ep",
        "soundcloud:users:42",
        ARTIST,
    ] {
        for kind in [Artist, Collection] {
            assert_eq!(browse_ref("soundcloud", kind, same).as_deref(), Some(same));
        }
    }
    assert_eq!(browse_ref("soundcloud", Artist, "https://a.test/<b>"), None);
}

#[test]
fn spotify_views_need_an_id_and_the_public_page_of_that_id() {
    let artist = |id: &str, permalink: &str| {
        let raw = json!({"id": id, "name": "Band", "permalink": permalink,
            "avatarUrl": "https://i.scdn.co/image/ab6761610000e5eb0000000000000000000000aa"});
        to_artist_view("spotify", &serde_json::from_value(raw).unwrap())
    };
    let page = "https://open.spotify.com/artist/0OdUWJ0sBjDrqHygGUXeCF";
    let view = artist(ARTIST, page).unwrap();
    assert_eq!((view.id.as_str(), view.permalink.as_str()), (ARTIST, page));
    assert!(!serde_json::to_string(&view).unwrap().contains("scdn.co"));
    for (id, permalink) in [
        (ALBUM, page),
        ("0OdUWJ0sBjDrqHygGUXeCF", page),
        (
            ARTIST,
            "https://open.spotify.com/artist/1vCWHaC5f2uS3yhpwWbIA6",
        ),
        (
            ARTIST,
            "https://open.spotify.com/album/0OdUWJ0sBjDrqHygGUXeCF",
        ),
        (ARTIST, "https://evil.test/artist/0OdUWJ0sBjDrqHygGUXeCF"),
        (
            ARTIST,
            "https://open.spotify.com/artist/0OdUWJ0sBjDrqHygGUXeCF?si=1",
        ),
    ] {
        assert_eq!(artist(id, permalink), None, "{id} {permalink}");
    }

    let album = |changes: serde_json::Value| {
        let mut raw = json!({"id": ALBUM, "title": "First", "kind": "album", "artist": "Band, Guest",
            "permalink": "https://open.spotify.com/album/4aawyAB9vmqN3uQ7FjRGTy",
            "artistPermalink": page, "releaseYear": "2024", "releaseDate": "2024-02-29",
            "artists": [{"id": ARTIST, "name": "Band"}]});
        raw.as_object_mut()
            .unwrap()
            .extend(changes.as_object().unwrap().clone());
        to_collection_view("spotify", &serde_json::from_value(raw).unwrap())
    };
    let view = album(json!({})).unwrap();
    assert_eq!(view.artist_permalink.as_deref(), Some(page));
    assert_eq!(view.release_date.as_deref(), Some("2024-02-29"));
    assert_eq!(view.artists.len(), 1);
    assert_eq!(album(json!({"id": ARTIST})), None);
    assert_eq!(
        album(json!({"permalink": "https://open.spotify.com/album/x"})),
        None
    );
    // The artist's link belongs to the first credited artist, so without a credit there is none.
    assert_eq!(
        album(json!({"artists": []})).unwrap().artist_permalink,
        None
    );
    for (date, kept) in [
        ("2024", true),
        ("2024-12", true),
        ("2023-02-28", true),
        ("2023-02-29", false),
        ("1900-02-29", false),
        ("2024-13-01", false),
        ("2024-04-31", false),
        ("2024-1-1", false),
        ("2024-01-01-01", false),
        ("2024-01-01T00:00", false),
        ("", false),
    ] {
        let view = album(json!({"releaseDate": date})).unwrap();
        assert_eq!(view.release_date.is_some(), kept, "{date}");
        assert_eq!(view.release_year.as_deref(), Some("2024"));
    }
}

const PLAYLIST: &str = "spotify:playlist:MadeUpPlaylist00000001";

#[test]
fn a_spotify_playlist_is_a_collection_with_a_playlist_page() {
    use BrowseKind::{Artist, Collection};
    assert_eq!(
        browse_ref("spotify", Collection, PLAYLIST).as_deref(),
        Some(PLAYLIST)
    );
    assert_eq!(browse_ref("spotify", Artist, PLAYLIST), None);
    assert_eq!(
        browse_ref(
            "spotify",
            Collection,
            "spotify:playlist:37i9dQZF1DXcBWIGoYBM5"
        ),
        None
    );
    let page = "https://open.spotify.com/playlist/MadeUpPlaylist00000001";
    let summary = |changes: serde_json::Value| {
        let mut raw = json!({"id": PLAYLIST, "title": "Late drives", "kind": "playlist", "artist": "Nate",
            "permalink": page, "trackCount": 24});
        raw.as_object_mut()
            .unwrap()
            .extend(changes.as_object().unwrap().clone());
        to_collection_summary_view("spotify", &serde_json::from_value(raw).unwrap())
    };
    let view = summary(json!({})).unwrap();
    assert_eq!(
        (view.id.as_str(), view.permalink.as_str(), view.track_count),
        (PLAYLIST, page, Some(24))
    );
    // The kind has to fit the id, and the page has to be that playlist's.
    assert_eq!(summary(json!({"kind": "album"})), None);
    assert_eq!(
        summary(json!({"permalink": "https://open.spotify.com/album/MadeUpPlaylist00000001"})),
        None
    );
    assert_eq!(
        summary(
            json!({"id": ALBUM, "permalink": "https://open.spotify.com/album/4aawyAB9vmqN3uQ7FjRGTy"})
        ),
        None,
        "an album is never a playlist"
    );
    let full = json!({"id": PLAYLIST, "title": "Late drives", "kind": "playlist", "artist": "Nate", "permalink": page});
    assert!(to_collection_view("spotify", &serde_json::from_value(full).unwrap()).is_some());
    // SoundCloud keeps its own rules.
    let set = json!({"id": "soundcloud:playlists:1", "title": "Set", "kind": "playlist", "artist": "Nate",
        "permalink": "https://soundcloud.com/nate/sets/late"});
    assert!(
        to_collection_summary_view("soundcloud", &serde_json::from_value(set).unwrap()).is_some()
    );
}

#[test]
fn credits_name_artist_pages_of_their_source_and_are_bounded() {
    let credit = |id: &str, name: &str| AddonCredit {
        id: id.into(),
        name: name.into(),
    };
    let listed = [
        credit(ARTIST, " Band "),
        credit(ALBUM, "Not an artist"),
        credit("spotify:artist:1vCWHaC5f2uS3yhpwWbIA6", "  "),
        credit("spotify:artist:1vCWHaC5f2uS3yhpwWbIA6", "Guest"),
    ];
    let names: Vec<_> = to_credits("spotify", &listed)
        .into_iter()
        .map(|credit| credit.name.as_str().to_owned())
        .collect();
    assert_eq!(names, ["Band", "Guest"]);
    assert!(to_credits("soundcloud", &listed).is_empty());

    let results = |count: usize| {
        let artists = vec![json!({"id": ARTIST, "name": "Band"}); count];
        let body = json!({"type": "results", "id": 1, "tracks": [
            {"id": "spotify:track:2TpxZ7JUBn3uw46aR7qd6V", "title": "Song", "artist": "Band", "artists": artists}]});
        AddonMessage::decode(&serde_json::to_vec(&body).unwrap())
    };
    assert!(results(MAX_CREDITS).is_ok());
    assert_eq!(results(MAX_CREDITS + 1), Err(FrameError::Malformed));
}

#[test]
fn a_track_takes_its_release_date_and_only_then_the_day_of_its_upload() {
    let dated = |extra: serde_json::Value| {
        let mut raw = json!({"id": "soundcloud:tracks:1", "title": "Song", "artist": "Uploader",
            "permalink": "https://soundcloud.com/uploader/song"});
        raw.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let track = serde_json::from_value::<AddonTrack>(raw).unwrap();
        assert!(
            to_track_meta("soundcloud", &track, false).is_some(),
            "a day never costs the track"
        );
        to_date(&track).map(|date| (date.day, date.uploaded))
    };
    let day = |day: &str, uploaded| Some((day.to_owned(), uploaded));
    assert_eq!(
        dated(json!({"releaseDate": "2003-06-02", "uploadDate": "2007-09-22"})),
        day("2003-06-02", false)
    );
    assert_eq!(dated(json!({"releaseDate": "2003"})), day("2003", false));
    assert_eq!(
        dated(json!({"uploadDate": "2012-05-23"})),
        day("2012-05-23", true)
    );
    // A day that is not on the calendar is no day, and none is made up in its place.
    assert_eq!(
        dated(json!({"releaseDate": "2023-02-29", "uploadDate": "2024-02-29"})),
        day("2024-02-29", true)
    );
    for bad in ["2024-02-30", "2024-05-01T10:00:00Z", "0000", "soon", ""] {
        assert_eq!(dated(json!({"releaseDate": bad, "uploadDate": bad})), None);
    }
    assert_eq!(dated(json!({})), None);
}

#[test]
fn the_quality_is_one_number_and_an_add_on_says_that_it_reads_it() {
    assert_eq!(
        serde_json::to_value(HostMessage::Quality { kbps: 320 }).unwrap(),
        json!({"type": "quality", "kbps": 320})
    );
    let hello = json!({"type": "hello", "protocol": 1, "capabilities": ["play"], "quality": true});
    assert!(matches!(
        AddonMessage::decode(&serde_json::to_vec(&hello).unwrap()),
        Ok(AddonMessage::Hello { quality: true, .. })
    ));
    assert!(
        crate::protocol::FEATURES
            .split(' ')
            .any(|word| word == "quality")
    );
}
