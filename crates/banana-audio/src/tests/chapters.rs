use super::*;

#[path = "../../../banana-library/tests/support/chapters.rs"]
mod tags;

#[test]
fn the_decoder_opens_songs_with_ordinary_and_nested_chapter_tags() {
    let files = Fixtures::new();
    let tones = shared_fixtures().join("good");
    let mut all = tags::nested_tags();
    all.push(("one", tags::ordinary()));
    // Longer than the scan test can afford: Lofty takes long over this many frames, and only the decoder skips it.
    all.push(("chained-long", tags::chained_contents(100_000)));
    for (name, tag) in all {
        for file in tags::write_songs(&tones, &files.0, name, &tag) {
            let opened = decode::Decoder::open(&files.0.join(&file));
            assert!(opened.is_ok(), "{file}: {:?}", opened.err());
        }
    }
}
