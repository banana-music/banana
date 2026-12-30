use crate::catalog::{is_signed_by, list_assets, parse_index};
use crate::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

// The three small files of the real banana-soundcloud v0.1.0 release, byte for byte.
const REAL_INDEX: &[u8] = include_bytes!("fixtures/soundcloud-0.1.0/banana-addon.json");
const REAL_SIGNATURE: &[u8] = include_bytes!("fixtures/soundcloud-0.1.0/banana-addon.json.sig");
const REAL_MANIFEST: &[u8] = include_bytes!("fixtures/soundcloud-0.1.0/addon.json");

const ID: &str = "soundcloud-web";

/// Reads `index` as a list whose signature held.
fn read(index: &Value) -> Option<PackageIndex> {
    parse_index(ID, &serde_json::to_vec(index).unwrap())
}

fn file(path: &str, asset: &str, size: u64) -> Value {
    json!({"asset": asset, "path": path, "size": size, "sha256": "0".repeat(64)})
}

fn index_with(files: Vec<Value>) -> Value {
    json!({"schema": 1, "id": ID, "version": "0.1.0", "files": files})
}

/// A list of `addon.json` and one more file.
fn index_of(path: &str) -> Value {
    index_with(vec![
        file("addon.json", "addon.json", 1),
        file(path, "tool.exe", 1),
    ])
}

#[test]
fn the_embedded_key_is_the_published_one() {
    let hex: String = PUBLIC_KEY
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(
        hex,
        "811d699772086308aebe7b2c09477c929320b061dbf406763cef61f90cc60642"
    );
}

#[test]
fn the_real_soundcloud_release_verifies_and_matches_its_manifest() {
    let index = open_index(is_signed, ID, REAL_INDEX, REAL_SIGNATURE).expect("signed by us");
    assert_eq!(index.version, "0.1.0");
    assert_eq!(
        index
            .files
            .iter()
            .map(|file| (file.asset.as_str(), file.path.clone()))
            .collect::<Vec<_>>(),
        [
            (
                "banana-soundcloud.exe",
                ["bin", "banana-soundcloud.exe"].iter().collect::<PathBuf>()
            ),
            ("addon.json", PathBuf::from("addon.json")),
        ]
    );
    let listed = &index.files[1];
    assert_eq!(listed.size, REAL_MANIFEST.len() as u64);
    let hash: String = Sha256::digest(REAL_MANIFEST)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(listed.sha256, hash);

    // It is a release for Windows. A Mac refuses it for the program's name, the one thing in which a Mac's manifest differs.
    let mac = cfg!(target_os = "macos");
    assert_eq!(parse_manifest(REAL_MANIFEST, ID).is_err(), mac);
    let text = String::from_utf8(REAL_MANIFEST.to_vec()).unwrap();
    let text = if mac {
        text.replace("banana-soundcloud.exe", "banana-soundcloud")
    } else {
        text
    };
    let manifest = parse_manifest(text.as_bytes(), ID).expect("a valid manifest");
    let card = official(ID).unwrap();
    assert_eq!(manifest.version, index.version);
    assert_eq!(manifest.provider.source, card.source);
    assert_eq!(manifest.name.as_str(), card.name);
    // The 0.1.0 release fixture keeps its historical signed disclaimer; the catalog card now carries the shortened copy.
    assert!(!manifest.disclaimer.is_empty());
    assert_eq!(card.disclaimer, "Unofficial. Use at your own risk.");
}

#[test]
fn a_changed_byte_another_key_or_another_add_on_is_refused() {
    let mut changed = REAL_INDEX.to_vec();
    let at = changed.windows(5).position(|w| w == b"0.1.0").unwrap();
    changed[at] = b'9';
    let mut other = PUBLIC_KEY;
    other[0] ^= 1;
    assert!(!is_signed_by(&other, REAL_INDEX, REAL_SIGNATURE));
    for (bytes, signature) in [
        (&changed[..], REAL_SIGNATURE),
        (REAL_INDEX, &REAL_SIGNATURE[..63]),
        (REAL_INDEX, &[0; 64][..]),
    ] {
        assert_eq!(
            open_index(is_signed, ID, bytes, signature),
            Err(IndexError::Signature)
        );
    }
    // Properly signed, but the list of a different add-on.
    assert_eq!(
        open_index(is_signed, "spotify-librespot", REAL_INDEX, REAL_SIGNATURE),
        Err(IndexError::Package)
    );
}

#[test]
fn a_signed_list_still_has_every_field_checked() {
    assert!(read(&index_of("bin/tool.exe")).is_some());
    assert!(read(&index_of("lib/My Tool_2+1/tool-x.dll")).is_some());

    let mut newer = index_of("bin/tool.exe");
    newer["schema"] = json!(2);
    let mut unknown = index_of("bin/tool.exe");
    unknown["url"] = json!("https://example.invalid/");
    let mut version = index_of("bin/tool.exe");
    version["version"] = json!("1 0");
    let mut hash = index_of("bin/tool.exe");
    hash["files"][1]["sha256"] = json!("A".repeat(64));
    let big = MAX_PACKAGE_FILE_BYTES;
    for (what, bad) in [
        ("schema", newer),
        ("unknown field", unknown),
        ("version", version),
        ("uppercase hash", hash),
        ("no files", index_with(Vec::new())),
        (
            "no manifest",
            index_with(vec![file("bin/a.exe", "a.exe", 1)]),
        ),
        (
            "too many files",
            index_with(
                std::iter::once(file("addon.json", "addon.json", 1))
                    .chain(
                        (0..MAX_PACKAGE_FILES).map(|n| file(&format!("f{n}"), &format!("f{n}"), 1)),
                    )
                    .collect(),
            ),
        ),
        (
            "one file too big",
            index_with(vec![
                file("addon.json", "addon.json", 1),
                file("a.exe", "a.exe", big + 1),
            ]),
        ),
        (
            "all files too big",
            index_with(vec![
                file("addon.json", "addon.json", 1),
                file("a.exe", "a.exe", big),
                file("b.dll", "b.dll", big),
            ]),
        ),
        (
            "same asset twice",
            index_with(vec![
                file("addon.json", "addon.json", 1),
                file("a.exe", "addon.json", 1),
            ]),
        ),
        (
            "same path twice, by case",
            index_with(vec![
                file("addon.json", "addon.json", 1),
                file("Addon.JSON", "a.json", 1),
            ]),
        ),
        (
            "a file used as a folder",
            index_with(vec![
                file("addon.json", "addon.json", 1),
                file("bin", "a", 1),
                file("bin/a.exe", "a.exe", 1),
            ]),
        ),
        (
            "asset named like the list",
            index_with(vec![
                file("addon.json", "addon.json", 1),
                file("a.json", INDEX_ASSET, 1),
            ]),
        ),
        (
            "asset with a slash",
            index_with(vec![
                file("addon.json", "addon.json", 1),
                file("a.exe", "../a.exe", 1),
            ]),
        ),
    ] {
        assert_eq!(read(&bad), None, "{what}");
    }
}

/// Each system's names, tested on both.
#[test]
fn each_system_has_a_list_of_its_own_and_no_file_is_called_like_any() {
    let windows = ["banana-addon.json", "banana-addon.json.sig"];
    let mac = ["banana-addon-macos.json", "banana-addon-macos.json.sig"];
    assert_eq!((list_assets(false), list_assets(true)), (windows, mac));
    let own = if cfg!(target_os = "macos") {
        mac
    } else {
        windows
    };
    assert_eq!([INDEX_ASSET, SIGNATURE_ASSET], own);

    let named = |asset| {
        read(&index_with(vec![
            file("addon.json", "addon.json", 1),
            file("a.json", asset, 1),
        ]))
    };
    for asset in windows.into_iter().chain(mac) {
        assert_eq!(named(asset), None, "{asset}");
    }
    // The Mac's manifest and program travel under names of their own.
    for asset in ["addon-macos.json", "banana-soundcloud-macos"] {
        assert!(named(asset).is_some(), "{asset}");
    }
}

#[test]
fn a_path_that_leaves_the_folder_or_means_something_else_to_windows_is_refused() {
    let long = "a/".repeat(100) + "b";
    for bad in [
        "",
        ".",
        "..",
        "../a.exe",
        "bin/../../a.exe",
        "bin//a.exe",
        "/a.exe",
        "a.exe/",
        "bin\\a.exe",
        "C:/a.exe",
        "C:a.exe",
        "a.exe:stream",
        "a.exe.",
        "a.exe ",
        "dir./a.exe",
        "CON",
        "nul.txt",
        "bin/Com1.exe",
        "lpt9",
        "AUX /a.exe",
        "a*b",
        "a?b",
        "a<b",
        "a|b",
        "a\"b",
        "a\u{1}b",
        "caf\u{e9}.exe",
        long.as_str(),
    ] {
        assert_eq!(read(&index_of(bad)), None, "{bad:?}");
    }
    for fine in ["console.exe", "com.exe", "com10.dll", ".config", "a..b"] {
        assert!(read(&index_of(fine)).is_some(), "{fine}");
    }
}

#[test]
fn download_addresses_are_built_from_the_fixed_repository_and_stay_on_github() {
    let repo = official(ID).unwrap().repo;
    assert_eq!(
        latest_release_url(repo),
        "https://github.com/banana-music/banana-soundcloud/releases/latest"
    );
    let releases = format!("https://github.com/{repo}/releases");
    assert_eq!(latest_release_tag(repo, &releases), Some(None));
    assert_eq!(
        latest_release_tag(repo, &format!("{releases}/tag/v0.1.0")),
        Some(Some("v0.1.0"))
    );
    for elsewhere in [
        "https://github.com/someone/else/releases/tag/v1",
        "https://github.com/banana-music/banana-soundcloud-x/releases/tag/v1",
        "https://evil.test/banana-music/banana-soundcloud/releases/tag/v1",
        "/banana-music/banana-soundcloud/releases/tag/v1",
        "https://github.com/login",
    ] {
        assert_eq!(latest_release_tag(repo, elsewhere), None, "{elsewhere}");
    }
    assert_eq!(
        asset_url(repo, "v0.1.0", INDEX_ASSET).unwrap(),
        format!(
            "https://github.com/banana-music/banana-soundcloud/releases/download/v0.1.0/{INDEX_ASSET}"
        )
    );
    for (tag, asset) in [
        ("..", "a"),
        ("v1/../../x", "a"),
        ("v1?x=1", "a"),
        ("v%2e", "a"),
        ("", "a"),
        ("v1", ".."),
        ("v1", "a/b"),
        ("v1", "a#b"),
    ] {
        assert_eq!(asset_url(repo, tag, asset), None, "{tag} {asset}");
    }
    for good in [
        "https://github.com/x",
        "https://objects.githubusercontent.com/a?sig=1&x=%2F",
        "https://release-assets.githubusercontent.com/a",
    ] {
        assert!(is_download_url(good), "{good}");
    }
    for bad in [
        "http://github.com/x",
        "https://github.com.evil.test/x",
        "https://evil.test/github.com",
        "https://github.com@evil.test/x",
        "https://user@github.com/x",
        "https://github.com:8443/x",
        "https://github.com\\@evil.test/x",
        "https://api.github.com/x",
        "https://raw.githubusercontent.com/x",
        "https://github.com/a b",
        "file:///c:/x",
        "//github.com/x",
    ] {
        assert!(!is_download_url(bad), "{bad}");
    }
}

#[test]
fn only_a_dotted_number_version_can_be_later() {
    assert!(is_later_version("0.2.0", "0.1.0"));
    assert!(is_later_version("0.10", "0.9.9"));
    assert!(is_later_version("1.0.1", "1"));
    for (installed, offered) in [
        ("0.1.0", "0.1.0"),
        ("0.1", "0.1.0"),
        ("0.1.0", "0.2.0"),
        ("dev", "0.1.0"),
        ("1.0.0-rc.1", "0.1.0"),
        ("0.2.0", "next"),
    ] {
        assert!(
            !is_later_version(installed, offered),
            "{installed} {offered}"
        );
    }
}

#[test]
fn the_catalog_sets_a_lowest_allowed_version_for_each_add_on() {
    let soundcloud = official("soundcloud-web").unwrap();
    assert_eq!(soundcloud.min_version, "0.2.0");
    for good in ["0.2.0", "0.2.1", "0.10.0", "1.0", "0.2.0-rc.1"] {
        assert!(soundcloud.allows_install(good), "{good}");
    }
    for bad in ["0.1.0", "0.1.1", "0.1.9", "0.0.9", "dev", ""] {
        assert!(!soundcloud.allows_install(bad), "{bad}");
    }
    let spotify = official("spotify-librespot").unwrap();
    assert_eq!(spotify.min_version, "0.1.0");
    for good in ["0.1.0", "0.1.1", "0.2.0", "1.0"] {
        assert!(spotify.allows_install(good), "{good}");
    }
    for bad in ["0.0.0", "0.0.9", "dev", ""] {
        assert!(!spotify.allows_install(bad), "{bad}");
    }
}

#[test]
fn the_catalog_lists_the_official_repositories() {
    assert_eq!(
        CATALOG
            .iter()
            .map(|one| (one.id, one.repo, one.source))
            .collect::<Vec<_>>(),
        [
            (
                "soundcloud-web",
                "banana-music/banana-soundcloud",
                "soundcloud"
            ),
            (
                "spotify-librespot",
                "banana-music/banana-spotify",
                "spotify"
            ),
            ("lastfm", "banana-music/banana-lastfm", "lastfm"),
        ]
    );
    assert!(
        CATALOG
            .iter()
            .all(|one| is_addon_id(one.id) && is_source(one.source))
    );
    assert_eq!(official("other"), None);
}
