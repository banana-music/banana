use banana_library::{ScanCache, ScanOptions, ScanOutput, scan_with};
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

fn tones() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/good")
}

#[test]
fn a_scan_lists_songs_whose_chapter_tags_are_nested() {
    let scratch = Scratch::new("nested-chapters");
    for (name, tag) in chapters::nested_tags() {
        chapters::write_songs(&tones(), &scratch.0.join("music"), name, &tag);
    }
    let output = scratch.scan();
    assert_eq!(output.skipped, Default::default());
    assert_eq!(output.library.songs.len(), 6);
}

#[test]
fn a_scan_reads_songs_with_an_ordinary_chapter_tag() {
    let scratch = Scratch::new("one-chapter");
    chapters::write_songs(
        &tones(),
        &scratch.0.join("music"),
        "one",
        &chapters::one_chapter(),
    );
    let output = scratch.scan();
    assert_eq!(output.skipped, Default::default());
    assert_eq!(output.library.songs.len(), 3);
    // The chapter's own name does not replace the song's.
    assert!(
        output
            .library
            .songs
            .iter()
            .all(|song| song.title.as_str() != "Intro")
    );
}
