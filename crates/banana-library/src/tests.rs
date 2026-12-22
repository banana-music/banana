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
fn opus_files_are_playable_except_surround_and_older_caches_are_read_again() {
    let temp = TempDir::new();
    let music = temp.0.join("music");
    fs::create_dir(&music).unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/good");
    fs::copy(fixtures.join("tone.wav"), music.join("tone.wav")).unwrap();
    fs::copy(fixtures.join("tone.opus"), music.join("tone.opus")).unwrap();
    let surround = include_bytes!("../../banana-audio/tests/fixtures/surround.opus");
    fs::write(music.join("surround.opus"), surround).unwrap();
    let roots = [music];
    let art = temp.0.join("art");
    let cancel = AtomicBool::new(false);
    let first = scan(&roots, &ScanCache::default(), &art, &cancel, |_| {});
    assert_eq!(first.skipped.unsupported, 0, "Opus is listed, not skipped");
    assert_eq!(first.library.songs.len(), 3);
    let song = |output: &ScanOutput, name: &str| {
        let (id, path) = output
            .paths
            .0
            .iter()
            .find(|(_, path)| path.ends_with(name))
            .expect("path is indexed");
        let song = output.library.song(id).expect("song is listed").clone();
        (song, path.clone())
    };
    let (opus, opus_path) = song(&first, "tone.opus");
    assert_eq!(opus.title.as_str(), "440 Hz Tone");
    assert_eq!(opus.unplayable, None);
    assert!(
        opus.duration_ms.abs_diff(1000) <= 50,
        "duration {}",
        opus.duration_ms
    );
    assert_eq!(song(&first, "tone.wav").0.unplayable, None);
    let (surround, surround_path) = song(&first, "surround.opus");
    assert_eq!(surround.unplayable.as_deref(), Some("opusSurround"));
    assert_eq!(
        first.cache.snapshot(&roots, &art).unwrap().0,
        first.library,
        "a cache snapshot lists the same songs"
    );

    // A cache from a build that skipped Opus stored it as unsupported; the next scan tries it again.
    let mut old = first.cache.clone();
    old.records.get_mut(&opus_path).unwrap().track = Err(Failure::Unsupported);
    let upgraded = scan(&roots, &old, &art, &cancel, |_| {});
    assert_eq!(upgraded.library, first.library);
    assert_eq!(upgraded.skipped.unsupported, 0);

    // One that listed Opus files did not store their channels. The songs can play at once, and the next scan finds out
    // which of them are surround.
    let mut old = first.cache.clone();
    for path in [&opus_path, &surround_path] {
        let record = old.records.get_mut(path).unwrap();
        record.track.as_mut().unwrap().opus_channels = None;
    }
    let saved = serde_json::to_string(&old).unwrap();
    assert!(
        !saved.contains("opus_channels"),
        "as an older build wrote it"
    );
    let old: ScanCache = serde_json::from_str(&saved).unwrap();
    let (library, ..) = old.snapshot(&roots, &art).unwrap();
    assert!(library.songs.iter().all(|song| song.unplayable.is_none()));
    let upgraded = scan(&roots, &old, &art, &cancel, |_| {});
    assert_eq!(upgraded.library, first.library);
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

fn write_compilation_song(path: &Path, performer: &str) {
    use lofty::{
        config::WriteOptions,
        tag::{Accessor, ItemKey, Tag, TagExt, TagType},
    };
    fs::write(path, wav()).unwrap();
    let mut tag = Tag::new(TagType::Id3v2);
    tag.set_album("Summer Sampler".into());
    tag.set_artist(performer.into());
    assert!(tag.insert_text(ItemKey::AlbumArtist, "Various Artists".into()));
    tag.save_to_path(path, WriteOptions::default()).unwrap();
}

#[test]
fn a_compilation_song_keeps_its_performer_and_an_older_cache_is_read_again() {
    let temp = TempDir::new();
    let music = temp.0.join("music");
    fs::create_dir(&music).unwrap();
    write_compilation_song(&music.join("01.wav"), "Mira Vale");
    write_compilation_song(&music.join("02.wav"), "various artists");
    let roots = [music];
    let art = temp.0.join("art");
    let cancel = AtomicBool::new(false);
    let first = scan(&roots, &ScanCache::default(), &art, &cancel, |_| {});
    let performers = |library: &LocalLibrary| {
        let mut names: Vec<_> = library
            .songs
            .iter()
            .map(|song| song.performer.as_ref().map(|name| name.as_str().to_owned()))
            .collect();
        names.sort();
        names
    };
    assert_eq!(performers(&first.library), [None, Some("Mira Vale".into())]);
    assert_eq!(first.library.artists.len(), 1);
    assert_eq!(first.library.artists[0].name.as_str(), "Various Artists");
    assert_eq!(first.library.albums.len(), 1);

    // The cache as an older Banana wrote it: it still loads with every song, and the next scan adds the performer.
    first.cache.save(&temp.0).unwrap();
    let file = temp.0.join("library-cache.json");
    let mut json: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    for record in json["records"].as_object_mut().unwrap().values_mut() {
        record.as_object_mut().unwrap().remove("tags_read");
        record["track"]["Ok"]
            .as_object_mut()
            .unwrap()
            .remove("performer");
    }
    fs::write(&file, serde_json::to_vec(&json).unwrap()).unwrap();
    let old = ScanCache::load(&temp.0);
    let shown = old.snapshot(&roots, &art).unwrap().0;
    assert_eq!(shown.songs.len(), 2);
    assert_eq!(performers(&shown), [None, None]);

    // A file that cannot be read during that scan stays as it was and is tried again.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(roots[0].join("01.wav"))
            .unwrap();
        let locked = scan(&roots, &old, &art, &cancel, |_| {});
        assert_eq!(locked.library, shown);
        drop(held);
        let released = scan(&roots, &locked.cache, &art, &cancel, |_| {});
        assert_eq!(released.library, first.library);
    }
    assert_eq!(
        scan(&roots, &old, &art, &cancel, |_| {}).library,
        first.library
    );
}

fn write_release_song(path: &Path, album: &str, kind: Option<&str>) {
    use lofty::{
        config::WriteOptions,
        tag::{Accessor, ItemKey, Tag, TagExt, TagType},
    };
    fs::write(path, wav()).unwrap();
    let mut tag = Tag::new(TagType::Id3v2);
    tag.set_album(album.into());
    tag.set_artist("Mira Vale".into());
    if let Some(kind) = kind {
        assert!(tag.insert_text(ItemKey::MusicBrainzReleaseType, kind.into()));
    }
    tag.save_to_path(path, WriteOptions::default()).unwrap();
}

#[test]
fn a_release_type_tag_marks_singles_and_eps_and_nothing_else_does() {
    let temp = TempDir::new();
    let music = temp.0.join("music");
    fs::create_dir(&music).unwrap();
    write_release_song(&music.join("01.wav"), "One Song", Some("single"));
    write_release_song(&music.join("02.wav"), "Four Songs", Some("EP"));
    write_release_song(&music.join("03.wav"), "Long Player", Some("album"));
    write_release_song(&music.join("04.wav"), "No Tag", None);
    write_release_song(&music.join("05.wav"), "Mixed", Some("single"));
    write_release_song(&music.join("06.wav"), "Mixed", None);
    let roots = [music];
    let art = temp.0.join("art");
    let cancel = AtomicBool::new(false);
    let first = scan(&roots, &ScanCache::default(), &art, &cancel, |_| {});
    let singles = |library: &LocalLibrary| {
        let mut names: Vec<_> = library
            .albums
            .iter()
            .filter(|album| album.single)
            .map(|album| album.title.as_str().to_owned())
            .collect();
        names.sort();
        names
    };
    assert_eq!(first.library.albums.len(), 5);
    assert_eq!(singles(&first.library), ["Four Songs", "One Song"]);

    // Songs an older Banana scanned stay in the library and get their type with the next scan.
    let mut old = first.cache.clone();
    for record in old.records.values_mut() {
        record.tags_read = 1;
        record.track.as_mut().unwrap().single = false;
    }
    let shown = old.snapshot(&roots, &art).unwrap().0;
    assert_eq!(shown.albums.len(), 5);
    assert!(singles(&shown).is_empty());
    let again = scan(&roots, &old, &art, &cancel, |_| {});
    assert_eq!(again.library, first.library);
}

// The old record is kept while the file cannot be read, and its cover may be gone from the art folder by then.
#[cfg(windows)]
#[test]
fn a_song_that_cannot_be_read_again_still_gets_the_folder_cover() {
    use lofty::{
        config::WriteOptions,
        picture::{MimeType, Picture, PictureType},
        tag::{Tag, TagExt, TagType},
    };
    use std::os::windows::fs::OpenOptionsExt;
    let jpeg = b"\xff\xd8\xff\xe0\0\x04xx\xff\xc0\0\x0b\x08\0\x02\0\x02\x01\x01\x11\0";
    let temp = TempDir::new();
    let music = temp.0.join("music");
    fs::create_dir(&music).unwrap();
    let file = music.join("01.wav");
    fs::write(&file, wav()).unwrap();
    let mut tag = Tag::new(TagType::Id3v2);
    tag.push_picture(
        Picture::unchecked(jpeg.to_vec())
            .pic_type(PictureType::CoverFront)
            .mime_type(MimeType::Jpeg)
            .build(),
    );
    tag.save_to_path(&file, WriteOptions::default()).unwrap();
    fs::write(music.join("cover.jpg"), jpeg).unwrap();
    let art = temp.0.join("art");
    let cancel = AtomicBool::new(false);
    let mut old = scan(
        std::slice::from_ref(&music),
        &ScanCache::default(),
        &art,
        &cancel,
        |_| {},
    )
    .cache;
    for record in old.records.values_mut() {
        assert!(record.track.as_ref().unwrap().embedded_art.is_some());
        assert_eq!(record.folder_art, None);
        record.tags_read = 0;
    }
    fs::remove_dir_all(&art).unwrap();
    let _held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&file)
        .unwrap();
    let locked = scan(&[music], &old, &art, &cancel, |_| {});
    let record = locked.cache.records.values().next().unwrap();
    assert_eq!(record.tags_read, 0);
    assert!(record.folder_art.is_some());
}

mod reading_lyrics {
    use super::*;
    use banana_core::lyrics::{LyricsSource, LyricsText};
    use lofty::{
        TextEncoding,
        config::WriteOptions,
        id3::v2::{
            BinaryFrame, Frame, FrameId, Id3v2Tag, SyncTextContentType, SynchronizedTextFrame,
            TimestampFormat, UnsynchronizedTextFrame,
        },
        tag::TagExt,
    };
    use std::borrow::Cow;

    /// A tone in a WAV file with the given ID3v2 frames.
    fn song(temp: &TempDir, frames: Vec<Frame<'static>>) -> PathBuf {
        let path = temp.path().join("Paper boats.wav");
        fs::write(&path, wav()).unwrap();
        if !frames.is_empty() {
            let mut tag = Id3v2Tag::new();
            for frame in frames {
                tag.insert(frame);
            }
            tag.save_to_path(&path, WriteOptions::default()).unwrap();
        }
        path
    }

    fn unsynced(text: &'static str) -> Frame<'static> {
        Frame::UnsynchronizedText(UnsynchronizedTextFrame::new(
            TextEncoding::UTF8,
            *b"eng",
            "",
            text,
        ))
    }

    fn sylt(content: &[(u32, &str)]) -> Frame<'static> {
        let text = SynchronizedTextFrame::new(
            TextEncoding::UTF8,
            *b"eng",
            TimestampFormat::MS,
            SyncTextContentType::Lyrics,
            None,
            content
                .iter()
                .map(|(at, t)| (*at, (*t).to_owned()))
                .collect(),
        );
        Frame::Binary(BinaryFrame::new(
            FrameId::Valid(Cow::Borrowed("SYLT")),
            text.as_bytes(WriteOptions::default()).unwrap(),
        ))
    }

    fn found(path: &Path) -> Option<(LyricsSource, Vec<String>, bool)> {
        read_lyrics(path).map(|lyrics| match lyrics.text {
            LyricsText::Synced(lines) => (
                lyrics.source,
                lines.into_iter().map(|line| line.text).collect(),
                true,
            ),
            LyricsText::Plain(lines) => (lyrics.source, lines, false),
        })
    }

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|w| (*w).to_owned()).collect()
    }

    #[test]
    fn a_song_without_lyrics_has_none_and_a_missing_song_has_none() {
        let temp = TempDir::new();
        let path = song(&temp, Vec::new());
        assert_eq!(found(&path), None);
        assert_eq!(found(&temp.path().join("gone.flac")), None);
    }

    #[test]
    fn reads_the_lrc_file_beside_the_song_and_never_changes_it() {
        let temp = TempDir::new();
        let path = song(&temp, Vec::new());
        let beside = temp.path().join("Paper boats.lrc");
        let bytes = b"\xEF\xBB\xBF[00:01.00]down the gutter\r\n[00:03.00]past the door\r\n";
        fs::write(&beside, bytes).unwrap();
        let audio = fs::read(&path).unwrap();
        assert_eq!(
            found(&path),
            Some((
                LyricsSource::File,
                words(&["down the gutter", "past the door"]),
                true
            ))
        );
        assert_eq!(fs::read(&beside).unwrap(), bytes);
        assert_eq!(fs::read(&path).unwrap(), audio);
    }

    #[test]
    fn synced_beats_plain_wherever_each_one_is() {
        let temp = TempDir::new();
        let path = song(&temp, vec![unsynced("[00:01.00]timed in the tag")]);
        let beside = temp.path().join("Paper boats.lrc");
        fs::write(&beside, "plain beside the song").unwrap();
        assert_eq!(
            found(&path),
            Some((LyricsSource::Tags, words(&["timed in the tag"]), true))
        );
        fs::write(&beside, "[00:01.00]timed beside the song").unwrap();
        assert_eq!(
            found(&path),
            Some((LyricsSource::File, words(&["timed beside the song"]), true))
        );
    }

    #[test]
    fn plain_lyrics_prefer_the_file_and_fall_back_to_the_tag() {
        let temp = TempDir::new();
        let path = song(&temp, vec![unsynced("first\nsecond")]);
        assert_eq!(
            found(&path),
            Some((LyricsSource::Tags, words(&["first", "second"]), false))
        );
        fs::write(temp.path().join("Paper boats.lrc"), "beside").unwrap();
        assert_eq!(
            found(&path),
            Some((LyricsSource::File, words(&["beside"]), false))
        );
    }

    #[test]
    fn reads_a_timed_id3_frame_by_line_and_by_word() {
        let temp = TempDir::new();
        let path = song(
            &temp,
            vec![sylt(&[(2_000, "two"), (1_000, "one")]), unsynced("plain")],
        );
        assert_eq!(
            found(&path),
            Some((LyricsSource::Tags, words(&["one", "two"]), true))
        );
        let temp = TempDir::new();
        let path = song(
            &temp,
            vec![sylt(&[
                (1_000, "Paper"),
                (1_400, " boats"),
                (3_000, "\ndrift"),
                (3_500, " away"),
            ])],
        );
        assert_eq!(
            found(&path),
            Some((
                LyricsSource::Tags,
                words(&["Paper boats", "drift away"]),
                true
            ))
        );
    }

    #[test]
    fn an_oversized_lrc_file_is_ignored() {
        let temp = TempDir::new();
        let path = song(&temp, Vec::new());
        let big = "[00:01.00]x\n".repeat(banana_core::lyrics::MAX_LYRICS_BYTES / 10);
        fs::write(temp.path().join("Paper boats.lrc"), big).unwrap();
        assert_eq!(found(&path), None);
    }
}

#[test]
fn a_missing_folder_keeps_its_songs_until_it_returns_or_is_removed() {
    let temp = TempDir::new();
    let (drive, here) = (temp.0.join("drive"), temp.0.join("here"));
    for folder in [&drive, &here] {
        fs::create_dir(folder).unwrap();
        fs::write(folder.join("01.wav"), wav()).unwrap();
    }
    fs::write(here.join("02.wav"), wav()).unwrap();
    let roots = [drive.clone(), here.clone()];
    let art = temp.0.join("art");
    let cancel = AtomicBool::new(false);
    let first = scan(&roots, &ScanCache::default(), &art, &cancel, |_| {});
    assert_eq!(first.library.songs.len(), 3);

    let unplugged = temp.0.join("unplugged");
    fs::rename(&drive, &unplugged).unwrap();
    // A file deleted from a folder that is there still goes.
    fs::remove_file(here.join("02.wav")).unwrap();
    let away = scan(&roots, &first.cache, &art, &cancel, |_| {});
    assert_eq!(away.library.songs.len(), 2);

    // It is still there after a restart, and after another scan.
    away.cache.save(&temp.0).unwrap();
    let loaded = ScanCache::load(&temp.0);
    assert_eq!(loaded.snapshot(&roots, &art).unwrap().0, away.library);
    let again = scan(&roots, &loaded, &art, &cancel, |_| {});
    assert_eq!(again.library, away.library);

    // The artwork cache is cleared before any scan noticed the folder had gone.
    let cleared = scan(&roots, &first.cache.without_art(), &art, &cancel, |_| {});
    assert_eq!(cleared.library.songs.len(), 2);

    // Removed in Settings: its songs go.
    let removed = scan(
        std::slice::from_ref(&here),
        &again.cache,
        &art,
        &cancel,
        |_| {},
    );
    assert_eq!(removed.library.songs.len(), 1);

    fs::rename(&unplugged, &drive).unwrap();
    let back = scan(&roots, &again.cache, &art, &cancel, |_| {});
    let ids = |library: &LocalLibrary| {
        library
            .songs
            .iter()
            .map(|song| song.id.clone())
            .collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(back.library.songs.len(), 2);
    assert!(ids(&back.library).is_subset(&ids(&first.library)));
}
