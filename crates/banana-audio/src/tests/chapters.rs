use super::*;

#[path = "../../../banana-library/tests/support/chapters.rs"]
mod tags;

#[test]
fn the_decoder_opens_songs_with_ordinary_and_nested_chapter_tags() {
    let files = Fixtures::new();
    let tones = shared_fixtures().join("good");
    let [chapters, contents] = tags::nested_tags();
    for (name, tag) in [("one", tags::one_chapter()), chapters, contents] {
        for file in tags::write_songs(&tones, &files.0, name, &tag) {
            let opened = decode::Decoder::open(&files.0.join(&file));
            assert!(opened.is_ok(), "{file}: {:?}", opened.err());
        }
    }
}
