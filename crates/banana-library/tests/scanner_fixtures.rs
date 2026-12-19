use banana_library::{ScanCache, ScanOptions, scan, scan_with};
use serde::Deserialize;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("banana-fixture-{}-{id}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Deserialize)]
struct Manifest {
    files: Vec<Fixture>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fixture {
    path: PathBuf,
    group: String,
    codec: Option<String>,
    duration_ms: Option<u32>,
    expected_tags: Tags,
    embedded_cover: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Tags {
    title: Option<String>,
    title_prefix: Option<String>,
    title_length: Option<usize>,
    artist: Option<String>,
    album: Option<String>,
    genre: Option<String>,
}

fn fixture_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn assert_cover(cover: &[String]) {
    assert_eq!(cover.len(), 4);
    assert!(matches!(
        cover[0].as_str(),
        "sunset" | "arch" | "bands" | "orb" | "slope"
    ));
    for color in &cover[1..] {
        assert!(
            color.len() == 7
                && color.starts_with('#')
                && color.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
        );
    }
}

#[test]
fn committed_audio_probes_tags_art_and_skip_counts() {
    let root = fixture_root();
    let manifest: Manifest =
        serde_json::from_reader(fs::File::open(root.join("manifest.json")).unwrap()).unwrap();
    let scratch = Scratch::new();
    let media = scratch.0.join("media");
    fs::create_dir(&media).unwrap();
    let art = scratch.0.join("art");
    for fixture in manifest
        .files
        .iter()
        .filter(|fixture| fixture.group != "art")
    {
        let leaf = fixture.path.file_name().unwrap();
        let destination = media.join(leaf);
        fs::copy(root.join(&fixture.path), &destination).unwrap();
        let output = scan(
            std::slice::from_ref(&media),
            &ScanCache::default(),
            &art,
            &AtomicBool::new(false),
            |_| {},
        );
        let is_playable = fixture.group == "good" && fixture.codec.as_deref() != Some("opus")
            || fixture.expected_tags.title_length.is_some()
            || fixture.expected_tags.genre.is_some();
        if is_playable {
            assert_eq!(
                output.library.songs.len(),
                1,
                "{leaf:?}: {:?}",
                output.skipped
            );
            assert_eq!(output.skipped, Default::default(), "{leaf:?}");
            let song = &output.library.songs[0];
            let artist = &output.library.artists[0];
            let album = &output.library.albums[0];
            assert!(
                song.duration_ms.abs_diff(fixture.duration_ms.unwrap()) <= 50,
                "{leaf:?}: {}",
                song.duration_ms
            );
            if let Some(title) = &fixture.expected_tags.title {
                assert_eq!(song.title.as_str(), title, "{leaf:?}");
            }
            if let Some(prefix) = &fixture.expected_tags.title_prefix {
                assert_eq!(song.title.as_str().chars().count(), 256, "{leaf:?}");
                assert!(song.title.as_str().starts_with(prefix), "{leaf:?}");
                assert!(song.title.as_str().chars().all(|ch| !ch.is_control()));
                let encoded = serde_json::to_vec(song).unwrap();
                let decoded: banana_ipc::LibSong = serde_json::from_slice(&encoded).unwrap();
                assert_eq!(decoded.title, song.title);
            }
            if let Some(name) = &fixture.expected_tags.artist {
                let name: String = name.chars().take(256).collect();
                assert_eq!(artist.name.as_str(), name, "{leaf:?}");
            }
            if let Some(title) = &fixture.expected_tags.album {
                assert_eq!(album.title.as_str(), title, "{leaf:?}");
            }
            if let Some(genre) = &fixture.expected_tags.genre {
                assert_eq!(album.genre.as_str(), genre, "{leaf:?}");
            }
            if let Some(embedded) = fixture.embedded_cover {
                assert_eq!(album.art.is_some(), embedded, "{leaf:?}");
                if let Some(route) = &album.art {
                    let asset = output.art.get(route).unwrap();
                    assert_eq!(asset.content_type, "image/png", "{leaf:?}");
                    assert_eq!(artist.art, album.art);
                }
            }
            assert_cover(&album.cover);
        } else {
            assert!(output.library.songs.is_empty(), "{leaf:?}");
            assert_eq!(
                output.skipped.unsupported + output.skipped.unreadable,
                1,
                "{leaf:?}"
            );
            if fixture.codec.as_deref() == Some("opus") {
                assert_eq!(output.skipped.unsupported, 1);
            }
        }
        fs::remove_file(destination).unwrap();
    }
}

#[test]
fn sidecar_uses_magic_bytes_and_ignores_art_above_the_dimension_limit() {
    let root = fixture_root();
    let scratch = Scratch::new();
    let music = scratch.0.join("music");
    let art = scratch.0.join("art");
    fs::create_dir(&music).unwrap();
    fs::copy(root.join("good/tone.wav"), music.join("tone.wav")).unwrap();
    fs::copy(root.join("art/too_wide.png"), music.join("cover.jpg")).unwrap();
    let cancel = AtomicBool::new(false);
    let roots = [music.clone()];
    let first = scan(&roots, &ScanCache::default(), &art, &cancel, |_| {});
    assert!(first.art.is_empty());
    fs::copy(root.join("art/cover64.jpg"), music.join("front.png")).unwrap();
    let second = scan(&roots, &first.cache, &art, &cancel, |_| {});
    let album = &second.library.albums[0];
    let route = album.art.as_deref().unwrap();
    assert!(route.ends_with(".jpg"));
    assert_eq!(second.art.get(route).unwrap().content_type, "image/jpeg");
    assert!(second.art.get(&format!("{route}?x")).is_none());
}

/// One folder holding a file with a PNG cover inside it and a JPEG cover.jpg beside it.
fn both_covers(scratch: &Scratch) -> (PathBuf, PathBuf) {
    let root = fixture_root();
    let music = scratch.0.join("music");
    fs::create_dir(&music).unwrap();
    fs::copy(root.join("good/tone.flac"), music.join("tone.flac")).unwrap();
    fs::copy(root.join("art/cover64.jpg"), music.join("cover.jpg")).unwrap();
    (music, scratch.0.join("art"))
}

fn album_art_type(output: &banana_library::ScanOutput) -> String {
    let route = output.library.albums[0].art.as_deref().expect("album art");
    output.art.get(route).unwrap().content_type.to_owned()
}

#[test]
fn the_cover_inside_the_file_wins_by_default_and_the_folder_picture_is_the_choice_when_it_is_off() {
    let scratch = Scratch::new();
    let (music, art) = both_covers(&scratch);
    let cancel = AtomicBool::new(false);
    let roots = [music];
    // Default: the embedded PNG, as before the choice existed.
    let default = scan(&roots, &ScanCache::default(), &art, &cancel, |_| {});
    assert_eq!(album_art_type(&default), "image/png");
    let on = scan_with(
        &roots,
        &ScanCache::default(),
        &art,
        &cancel,
        ScanOptions {
            prefer_embedded: true,
        },
        |_| {},
    );
    assert_eq!(album_art_type(&on), "image/png");
    // Off: cover.jpg comes first.
    let off = scan_with(
        &roots,
        &ScanCache::default(),
        &art,
        &cancel,
        ScanOptions {
            prefer_embedded: false,
        },
        |_| {},
    );
    assert_eq!(album_art_type(&off), "image/jpeg");
    assert_eq!(off.library.artists[0].art, off.library.albums[0].art);
}

#[test]
fn a_rescan_with_the_other_choice_reuses_the_cached_files_and_changes_only_the_picture() {
    let scratch = Scratch::new();
    let (music, art) = both_covers(&scratch);
    let cancel = AtomicBool::new(false);
    let roots = [music];
    let first = scan(&roots, &ScanCache::default(), &art, &cancel, |_| {});
    assert_eq!(album_art_type(&first), "image/png");
    let flipped = scan_with(
        &roots,
        &first.cache,
        &art,
        &cancel,
        ScanOptions {
            prefer_embedded: false,
        },
        |_| {},
    );
    assert_eq!(album_art_type(&flipped), "image/jpeg");
    assert_eq!(
        flipped.library.songs, first.library.songs,
        "the songs are untouched"
    );
    // The choice is kept in the cache: a library rebuilt from it picks the same picture without a scan.
    let (rebuilt, _paths, rebuilt_art) = flipped
        .cache
        .snapshot(&roots, &art)
        .expect("the roots still match");
    let route = rebuilt.albums[0].art.as_deref().unwrap();
    assert_eq!(rebuilt_art.get(route).unwrap().content_type, "image/jpeg");
    // And back again.
    let back = scan_with(
        &roots,
        &flipped.cache,
        &art,
        &cancel,
        ScanOptions {
            prefer_embedded: true,
        },
        |_| {},
    );
    assert_eq!(album_art_type(&back), "image/png");
}

#[test]
fn with_no_folder_picture_either_choice_uses_the_embedded_cover_and_with_no_cover_at_all_there_is_none()
 {
    let scratch = Scratch::new();
    let root = fixture_root();
    let music = scratch.0.join("music");
    fs::create_dir(&music).unwrap();
    fs::copy(root.join("good/tone.flac"), music.join("tone.flac")).unwrap();
    let art = scratch.0.join("art");
    let cancel = AtomicBool::new(false);
    let roots = [music.clone()];
    for prefer_embedded in [true, false] {
        let out = scan_with(
            &roots,
            &ScanCache::default(),
            &art,
            &cancel,
            ScanOptions { prefer_embedded },
            |_| {},
        );
        assert_eq!(album_art_type(&out), "image/png", "{prefer_embedded}");
    }
    // A file with no cover and a folder picture: the folder picture serves either way.
    fs::remove_file(music.join("tone.flac")).unwrap();
    fs::copy(root.join("good/tone.wav"), music.join("tone.wav")).unwrap();
    fs::copy(root.join("art/cover64.jpg"), music.join("cover.jpg")).unwrap();
    for prefer_embedded in [true, false] {
        let out = scan_with(
            &roots,
            &ScanCache::default(),
            &art,
            &cancel,
            ScanOptions { prefer_embedded },
            |_| {},
        );
        assert_eq!(album_art_type(&out), "image/jpeg", "{prefer_embedded}");
    }
    fs::remove_file(music.join("cover.jpg")).unwrap();
    let bare = scan(&roots, &ScanCache::default(), &art, &cancel, |_| {});
    assert!(bare.library.albums[0].art.is_none());
}
