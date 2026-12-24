use banana_core::lyrics::LyricsText;
use banana_library::{ScanCache, ScanOptions, ScanOutput, read_lyrics, scan_with};
use flate2::{Compression, write::ZlibEncoder};
use lofty::{
    config::{ParseOptions, ParsingMode},
    file::{AudioFile, TaggedFileExt},
    id3::v2::Frame,
    iff::wav::WavFile,
    mpeg::MpegFile,
    tag::ItemKey,
};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

#[path = "support/chapters.rs"]
mod chapters;

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("banana-{name}-{}", std::process::id()));
        fs::create_dir_all(path.join("music")).unwrap();
        Self(path)
    }

    fn scan(&self) -> ScanOutput {
        scan_with(
            &[self.0.join("music")],
            &ScanCache::default(),
            &self.0.join("art"),
            &AtomicBool::new(false),
            ScanOptions::default(),
            |_| {},
        )
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn titled(output: &ScanOutput, title: &str) -> usize {
    let songs = output.library.songs.iter();
    songs.filter(|song| song.title.as_str() == title).count()
}

fn tones() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/good")
}

#[test]
fn a_scan_lists_songs_whose_chapter_tags_are_nested() {
    let scratch = Scratch::new("nested-chapters");
    let mut files = 0;
    for (name, tag) in chapters::nested_tags() {
        files += chapters::write_songs(&tones(), &scratch.0.join("music"), name, &tag).len();
    }
    let output = scratch.scan();
    assert_eq!(output.skipped, Default::default());
    assert_eq!(output.library.songs.len(), files);
}

#[test]
fn a_scan_reads_songs_with_ordinary_chapter_tags() {
    let scratch = Scratch::new("ordinary-chapters");
    chapters::write_songs(
        &tones(),
        &scratch.0.join("music"),
        "one",
        &chapters::ordinary(),
    );
    let output = scratch.scan();
    assert_eq!(output.skipped, Default::default());
    assert_eq!(output.library.songs.len(), 3);
    // A chapter's own name does not replace the song's. A FLAC file takes its names from its own comments, not from ID3.
    assert_eq!(titled(&output, "Good title"), 2);
    assert_eq!(titled(&output, "Intro"), 0);
}

#[test]
fn the_title_and_artist_after_a_nested_chapter_are_still_found() {
    let scratch = Scratch::new("names-after-chapters");
    let music = scratch.0.join("music");
    let tag = chapters::names_after_a_nested_chapter();
    let [mp3, ..] = chapters::write_songs(&tones(), &music, "one", &tag);
    let output = scratch.scan();
    assert_eq!(output.library.songs.len(), 3);
    assert_eq!(titled(&output, "Good title"), 2);
    assert!(
        output
            .library
            .artists
            .iter()
            .any(|artist| artist.name.as_str() == "Good artist")
    );

    // The outer chapter is read to its end: its name stands after the chapter inside it.
    let options = ParseOptions::new().parsing_mode(ParsingMode::Strict);
    let file = MpegFile::read_from(&mut fs::File::open(music.join(mp3)).unwrap(), options).unwrap();
    let names: Vec<_> = file
        .id3v2()
        .unwrap()
        .into_iter()
        .filter_map(|frame| match frame {
            Frame::Chapter(chapter) => Some(chapter.title().map(str::to_owned)),
            _ => None,
        })
        .collect();
    assert_eq!(names, [Some("Intro".to_owned())]);
}

#[test]
fn lyrics_are_read_from_a_song_whose_chapter_tags_are_nested() {
    let scratch = Scratch::new("lyrics-after-chapters");
    let music = scratch.0.join("music");
    let tag = chapters::nested_with_lyrics();
    let [mp3, ..] = chapters::write_songs(&tones(), &music, "one", &tag);
    let lyrics = read_lyrics(&music.join(mp3)).expect("lyrics");
    assert_eq!(
        lyrics.text,
        LyricsText::Plain(vec!["paper kites over the yard".to_owned()])
    );
}

/// The title and artist the scan lists for the one MP3 that carries `tag`.
fn listed(name: &str, tag: &[u8]) -> (String, String) {
    let scratch = Scratch::new(name);
    let music = scratch.0.join("music");
    let [mp3, wav, flac] = chapters::write_songs(&tones(), &music, "one", tag);
    fs::remove_file(music.join(wav)).unwrap();
    fs::remove_file(music.join(flac)).unwrap();
    let output = scratch.scan();
    assert_eq!(output.skipped, Default::default(), "{name} {mp3}");
    let song = &output.library.songs[0];
    let artist = &output.library.artists[0];
    (
        song.title.as_str().to_owned(),
        artist.name.as_str().to_owned(),
    )
}

#[test]
fn a_compressed_frame_is_read_and_so_are_the_frames_after_it() {
    for version in [3, 4] {
        let (title, artist) = listed(
            &format!("compressed-{version}"),
            &chapters::compressed_title(version),
        );
        assert_eq!(title, "Packed title", "2.{version}");
        assert_eq!(artist, "Good artist", "2.{version}");
    }
}

#[test]
fn a_compressed_frame_that_would_unpack_past_the_limit_is_skipped() {
    // 17 MiB of one letter, a few KiB in the file.
    let mut content = vec![b'a'; 17 * 1024 * 1024];
    content[0] = 0;
    let mut packed = ZlibEncoder::new(Vec::new(), Compression::best());
    packed.write_all(&content).unwrap();
    let tag = chapters::packed_title_from(content.len(), &packed.finish().unwrap());
    let (title, artist) = listed("unpack-limit", &tag);
    assert_eq!(title, "one");
    assert_eq!(artist, "Good artist");
}

#[test]
fn a_field_of_very_many_values_gives_only_the_first_hundred() {
    let scratch = Scratch::new("values");
    let music = scratch.0.join("music");
    let tag = chapters::many_artists(5_000);
    let [mp3, ..] = chapters::write_songs(&tones(), &music, "one", &tag);
    let file = lofty::read_from_path(music.join(mp3)).unwrap();
    let artists = file.tags()[0].get_strings(ItemKey::TrackArtist).count();
    assert_eq!(artists, 100);
}

#[test]
fn a_field_of_very_many_genres_gives_only_the_first_hundred() {
    for (name, genre) in [("numbered", "(1)"), ("separated", "a\0")] {
        let scratch = Scratch::new(&format!("genres-{name}"));
        let music = scratch.0.join("music");
        let tag = chapters::packed_genres(&genre.repeat(5_000));
        let [mp3, ..] = chapters::write_songs(&tones(), &music, "one", &tag);
        let file = lofty::read_from_path(music.join(mp3)).unwrap();
        let genres = file.tags()[0].get_strings(ItemKey::Genre).count();
        assert_eq!(genres, 100, "{name}");
    }
}

#[test]
fn only_the_first_tags_of_one_file_are_read() {
    let scratch = Scratch::new("tags-across");
    let music = scratch.0.join("music");
    let tags = chapters::one_tag_each(6);
    chapters::write_wav(&tones(), &music.join("one.wav"), &tags);
    let mp3 = [tags.concat(), fs::read(tones().join("tone.mp3")).unwrap()].concat();
    fs::write(music.join("one.mp3"), mp3).unwrap();
    let options = || ParseOptions::new().parsing_mode(ParsingMode::BestAttempt);
    let open = |name: &str| fs::File::open(music.join(name)).unwrap();
    let wav = WavFile::read_from(&mut open("one.wav"), options()).unwrap();
    let mp3 = MpegFile::read_from(&mut open("one.mp3"), options()).unwrap();
    for tag in [wav.id3v2().unwrap(), mp3.id3v2().unwrap()] {
        for number in 0..6 {
            let value = tag.get_user_text(&format!("key {number}"));
            assert_eq!(value.is_some(), number < 4, "tag {number}");
        }
    }
}

#[test]
fn ape_items_past_the_limit_are_ignored() {
    let scratch = Scratch::new("ape-items");
    let path = scratch.0.join("music/one.mp3");
    let tone = fs::read(tones().join("tone.mp3")).unwrap();
    fs::write(&path, [tone, chapters::too_many_ape_items()].concat()).unwrap();
    let options = ParseOptions::new().parsing_mode(ParsingMode::Strict);
    let file = MpegFile::read_from(&mut fs::File::open(&path).unwrap(), options).unwrap();
    let ape = file.ape().unwrap();
    assert!(ape.get("Title").is_some());
    assert!(ape.get("Artist").is_none());
    assert_eq!(ape.into_iter().count(), 2_000);
}

#[test]
fn a_wav_info_list_keeps_its_first_2000_items() {
    let scratch = Scratch::new("info-items");
    let path = scratch.0.join("music/one.wav");
    chapters::write_wav_with(&tones(), &path, &chapters::too_many_info_items());
    let options = ParseOptions::new().parsing_mode(ParsingMode::Strict);
    let file = WavFile::read_from(&mut fs::File::open(&path).unwrap(), options).unwrap();
    let info = file.riff_info().unwrap();
    assert_eq!(info.get("ISBJ"), Some("Good subject"));
    assert_eq!(info.get("ISRC"), None);
    assert_eq!(info.into_iter().count(), 2_000);
}

#[test]
fn frames_past_the_limit_are_ignored() {
    let (title, artist) = listed("frames", &chapters::too_many_frames(1)[0]);
    assert_eq!(title, "Good title");
    assert_eq!(artist, "Unknown Artist");
}

#[test]
fn the_limit_holds_across_the_tags_of_one_file() {
    let scratch = Scratch::new("frames-across");
    let tags = chapters::too_many_frames(2);
    chapters::write_wav(&tones(), &scratch.0.join("music/one.wav"), &tags);
    let output = scratch.scan();
    assert_eq!(output.skipped, Default::default());
    assert_eq!(titled(&output, "Good title"), 1);
    let mut artists = output.library.artists.iter();
    assert!(artists.all(|artist| artist.name.as_str() != "Late artist"));
}

#[test]
fn a_chapter_with_too_many_frames_does_not_hide_what_follows_it() {
    let found = listed("crowded", &chapters::crowded_chapter());
    assert_eq!(found, ("Good title".to_owned(), "Good artist".to_owned()));
}
