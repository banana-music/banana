use super::*;
use banana_core::ids::TrackIdentity;
use std::{
    io::Write,
    sync::atomic::AtomicU64,
    time::{Duration, Instant},
};

pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("banana-library-{}-{id}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[rustfmt::skip]
#[path = "../tests/support/synth.rs"]
mod synth;

fn wav() -> Vec<u8> {
    synth::tone_wav_bytes(8000, 1.0, 440.0).unwrap()
}

#[test]
fn workspace_keeps_unwinding_enabled() {
    let can_unwind = std::hint::black_box(cfg!(panic = "unwind"));
    assert!(can_unwind);
}

#[test]
fn canonical_roots_collapse_aliases_and_nested_folders() {
    let temp = TempDir::new();
    let music = temp.0.join("music");
    let nested = music.join("nested");
    fs::create_dir_all(&nested).unwrap();
    let song_path = nested.join("01.ogg");
    fs::write(&song_path, wav()).unwrap();
    let roots = [nested.clone(), music.clone(), music.join(".")];
    let art = temp.0.join("art");
    let cancel = AtomicBool::new(false);
    let result = scan(&roots, &ScanCache::default(), &art, &cancel, |_| {});
    assert_eq!(result.library.songs.len(), 1);
    let song = &result.library.songs[0];
    assert_eq!(song.duration_ms, 1000);
    assert_eq!(song.title.as_str(), "01");
    assert_eq!(result.library.artists[0].name.as_str(), "Unknown Artist");
    assert_eq!(result.library.albums[0].title.as_str(), "Unknown Album");
    assert_eq!(result.library.song(&song.id), Some(song));
    assert_eq!(
        result.library.artist_song_order(&song.artist_id),
        result.library.album_song_order(&song.album_id)
    );
    assert_eq!(
        result.library.library_song_order(),
        std::slice::from_ref(&song.id)
    );
    let TrackIdentity::Local(id) = &song.identity else {
        panic!("expected a local identity")
    };
    assert_eq!(
        result.paths.get(id),
        Some(fs::canonicalize(song_path).unwrap().as_path())
    );
    let second = scan(&roots, &result.cache, &art, &cancel, |_| {});
    assert_eq!(second.library, result.library);

    let renamed = temp.0.join("renamed");
    fs::rename(music, &renamed).unwrap();
    let moved = scan(&[renamed], &result.cache, &art, &cancel, |_| {});
    assert_eq!(moved.library.albums[0].id, result.library.albums[0].id);
    assert_eq!(moved.library.artists[0].id, result.library.artists[0].id);
    assert_ne!(
        moved.library.songs[0].id, song.id,
        "track ids are bound to absolute paths"
    );
}

#[test]
fn groups_names_case_insensitively_and_orders_collections_by_file_name() {
    let temp = TempDir::new();
    for (name, title, artist, album) in [
        ("02.wav", "Second", "An Artist", "An Album"),
        ("01.wav", "First", "an artist", "an album"),
    ] {
        synth::write_tagged_tone_wav(
            &temp.path().join(name),
            8000,
            1.0,
            440.0,
            Some(title),
            Some(artist),
            Some(album),
        )
        .unwrap();
    }
    let result = scan(
        std::slice::from_ref(&temp.0),
        &ScanCache::default(),
        &temp.path().join("art"),
        &AtomicBool::new(false),
        |_| {},
    );
    assert_eq!(result.library.artists.len(), 1);
    assert_eq!(result.library.albums.len(), 1);
    let album = &result.library.albums[0];
    let titles: Vec<_> = album
        .song_ids
        .iter()
        .map(|id| result.library.song(id).unwrap().title.as_str())
        .collect();
    assert_eq!(titles, ["First", "Second"]);
    assert_eq!(
        result.library.artist_song_order(&album.artist_id),
        Some(album.song_ids.as_slice())
    );
    assert_eq!(result.library.library_song_order(), album.song_ids);
}

#[test]
fn album_added_is_the_newest_file_date() {
    let temp = TempDir::new();
    let music = temp.0.join("music");
    fs::create_dir(&music).unwrap();
    let old = music.join("01.wav");
    let new = music.join("02.wav");
    for (path, title) in [(&old, "Old"), (&new, "New")] {
        synth::write_tagged_tone_wav(
            path,
            8000,
            1.0,
            440.0,
            Some(title),
            Some("An Artist"),
            Some("An Album"),
        )
        .unwrap();
    }
    let stamp = |path: &Path, secs: u64| {
        fs::OpenOptions::new()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + Duration::from_secs(secs))
            .unwrap();
    };
    stamp(&old, 1_793_664_000); // 2026-11-03 UTC
    stamp(&new, 1_796_860_800); // 2026-12-10 UTC
    let art = temp.0.join("art");
    let cancel = AtomicBool::new(false);
    let result = scan(
        std::slice::from_ref(&music),
        &ScanCache::default(),
        &art,
        &cancel,
        |_| {},
    );
    assert_eq!(result.library.albums.len(), 1);
    let album = &result.library.albums[0];
    assert_eq!(
        album.released, "",
        "the file date must not replace the release tag"
    );
    assert_eq!(
        album.added, "2026-12-10",
        "the album date is its newest file date"
    );
    // A cache built from this scan carries the same date without opening the files again.
    assert_eq!(
        result
            .cache
            .snapshot(std::slice::from_ref(&music), &art)
            .unwrap()
            .0,
        result.library
    );
    // A newer file in the same album moves the date forward on the next scan.
    stamp(&old, 1_797_292_800); // 2026-12-15 UTC
    let updated = scan(
        std::slice::from_ref(&music),
        &result.cache,
        &art,
        &cancel,
        |_| {},
    );
    assert_eq!(updated.library.albums[0].added, "2026-12-15");
}

#[test]
fn file_dates_are_utc_calendar_dates_and_unreadable_ones_are_empty() {
    let at = |secs| Some(std::time::UNIX_EPOCH + Duration::from_secs(secs));
    assert_eq!(crate::snapshot::file_date(None), "");
    assert_eq!(
        crate::snapshot::file_date(Some(std::time::UNIX_EPOCH - Duration::from_secs(1))),
        ""
    );
    assert_eq!(crate::snapshot::file_date(at(0)), "1970-01-01");
    assert_eq!(crate::snapshot::file_date(at(1_796_860_800)), "2026-12-10");
    assert_eq!(crate::snapshot::file_date(at(253_402_300_800)), "");
}

#[test]
fn cache_round_trip_reuses_unchanged_records_and_discards_bad_files() {
    let temp = TempDir::new();
    let music = temp.0.join("music");
    fs::create_dir(&music).unwrap();
    let path = music.join("tone.WAV");
    let media = wav();
    fs::write(&path, &media).unwrap();
    let roots = [music];
    let art = temp.0.join("art");
    let cancel = AtomicBool::new(false);
    let output = scan(&roots, &ScanCache::default(), &art, &cancel, |_| {});
    assert_eq!(output.library.songs.len(), 1);
    output.cache.save(&temp.0).unwrap();
    output.cache.save(&temp.0).unwrap();
    let loaded = ScanCache::load(&temp.0);
    assert_eq!(loaded.snapshot(&roots, &art).unwrap().0, output.library);
    assert!(loaded.snapshot(&[], &art).is_none());

    // Change the payload but keep its fingerprint to prove the warm scan
    // uses cache metadata instead of opening and parsing the track.
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    let mut file = fs::OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(&path)
        .unwrap();
    file.write_all(&vec![0; media.len()]).unwrap();
    file.set_modified(modified).unwrap();
    drop(file);
    assert_eq!(
        scan(&roots, &loaded, &art, &cancel, |_| {}).library,
        output.library
    );
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(modified - Duration::from_secs(2))
        .unwrap();
    let invalidated = scan(&roots, &loaded, &art, &cancel, |_| {});
    assert!(invalidated.library.songs.is_empty());
    assert_eq!(
        invalidated.skipped.unsupported + invalidated.skipped.unreadable,
        1
    );

    let cache_file = temp.0.join("library-cache.json");
    fs::write(&cache_file, b"not JSON").unwrap();
    assert!(ScanCache::load(&temp.0).records.is_empty());
    fs::OpenOptions::new()
        .write(true)
        .open(cache_file)
        .unwrap()
        .set_len(32 * 1024 * 1024 + 1)
        .unwrap();
    assert!(ScanCache::load(&temp.0).records.is_empty());
}

#[cfg(windows)]
#[test]
fn a_file_held_locked_by_another_program_is_busy_not_cached_and_found_once_released() {
    use std::{fs::OpenOptions, os::windows::fs::OpenOptionsExt};
    let temp = TempDir::new();
    let music = temp.path().join("music");
    fs::create_dir(&music).unwrap();
    let song = music.join("01.ogg");
    fs::write(&song, wav()).unwrap();
    fs::write(music.join("02.ogg"), b"not music").unwrap();
    let art = temp.path().join("art");
    let cancel = AtomicBool::new(false);

    // A writer that does not share the file: it counts as unreadable this time, and is not remembered.
    let held = OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(&song)
        .unwrap();
    let locked = scan(
        std::slice::from_ref(&music),
        &ScanCache::default(),
        &art,
        &cancel,
        |_| {},
    );
    assert_eq!(locked.library.songs.len(), 0);
    assert_eq!(locked.busy, 1);
    assert_eq!(
        locked.skipped.unreadable, 2,
        "the locked file and the broken one"
    );
    assert!(
        !locked
            .cache
            .records
            .keys()
            .any(|path| path.ends_with("01.ogg"))
    );

    // Released without any change to its size or time: the next scan with the same cache finds it.
    drop(held);
    let released = scan(
        std::slice::from_ref(&music),
        &locked.cache,
        &art,
        &cancel,
        |_| {},
    );
    assert_eq!(released.library.songs.len(), 1);
    assert_eq!(released.busy, 0);
    // A file that is really broken stays remembered as broken.
    assert_eq!(released.skipped.unreadable, 1);
    assert!(
        released
            .cache
            .records
            .keys()
            .any(|path| path.ends_with("02.ogg"))
    );
}

#[test]
fn progress_can_cancel_between_files() {
    let temp = TempDir::new();
    for name in ["first.wav", "second.wav"] {
        fs::write(temp.0.join(name), wav()).unwrap();
    }
    let cancel = AtomicBool::new(false);
    let result = scan(
        std::slice::from_ref(&temp.0),
        &ScanCache::default(),
        &temp.0.join("art"),
        &cancel,
        |count| {
            assert_eq!(count, 1);
            cancel.store(true, Ordering::Relaxed);
        },
    );
    assert!(result.cancelled);
    assert_eq!(result.library.songs.len(), 1);
}

#[cfg(windows)]
#[test]
fn windows_junction_is_not_followed() {
    use std::process::Command;
    let temp = TempDir::new();
    let target = temp.0.join("elsewhere");
    let music = temp.0.join("music");
    let junction = music.join("linked");
    for folder in [&target, &music] {
        fs::create_dir(folder).unwrap();
        fs::write(folder.join("tone.wav"), wav()).unwrap();
    }
    let result = Command::new("cmd.exe")
        .args(["/C", "mklink", "/J"])
        .arg(&junction)
        .arg(&target)
        .output()
        .unwrap();
    assert!(result.status.success());
    let output = scan(
        &[music],
        &ScanCache::default(),
        &temp.0.join("art"),
        &AtomicBool::new(false),
        |_| {},
    );
    fs::remove_dir(junction).unwrap();
    assert_eq!(output.library.songs.len(), 1);
    assert!(target.join("tone.wav").is_file());
}

#[cfg(windows)]
#[test]
fn windows_id_paths_strip_verbatim_prefix_and_normalize_drive() {
    assert_eq!(
        normalized_path(r"\\?\D:\Music\Track.wav"),
        r"d:\Music\Track.wav"
    );
    assert_eq!(
        normalized_path(r"\\?\UNC\server\music\Track.wav"),
        r"\\server\music\Track.wav"
    );
    assert_eq!(normalized_path("D:/Music/Track.wav"), r"d:\Music\Track.wav");
}

#[test]
#[ignore = "measures local filesystem performance"]
#[allow(clippy::print_stderr)]
fn scan_two_thousand_generated_wavs() {
    let temp = TempDir::new();
    let music = temp.0.join("music");
    fs::create_dir(&music).unwrap();
    let wav = wav();
    for index in 0..2000 {
        fs::write(music.join(format!("{index}.wav")), &wav).unwrap();
    }
    let roots = [music];
    let art = temp.0.join("art");
    let cancel = AtomicBool::new(false);
    let start = Instant::now();
    let cold = scan(&roots, &ScanCache::default(), &art, &cancel, |_| {});
    let cold_time = start.elapsed();
    let start = Instant::now();
    let warm = scan(&roots, &cold.cache, &art, &cancel, |_| {});
    let warm_time = start.elapsed();
    eprintln!("2,000 WAVs: cold {cold_time:.3?}, warm {warm_time:.3?}");
    assert_eq!(cold.library.songs.len(), 2000);
    assert_eq!(cold.library, warm.library);
    assert!(cold_time < Duration::from_secs(10));
    assert!(warm_time < Duration::from_secs(1));
}
