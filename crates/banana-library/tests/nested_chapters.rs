use banana_core::lyrics::LyricsText;
use banana_library::{ScanCache, ScanOptions, ScanOutput, read_lyrics, scan_with};
use lofty::{
    config::{ParseOptions, ParsingMode},
    file::AudioFile,
    id3::v2::Frame,
    mpeg::MpegFile,
};
use std::{
    fs,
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
