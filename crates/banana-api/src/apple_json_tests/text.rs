use super::*;

#[test]
fn control_characters_are_removed_from_every_text() {
    assert_eq!(
        title_of("Ti\u{0}tle\u{1b}[31m\r\n\t!").as_deref(),
        Some("Title[31m!")
    );
    let mut a = attrs("100", "x");
    a["artistName"] = json!("Ar\u{7}tist\u{85}");
    a["albumName"] = json!("Al\nbum");
    let list = only(vec![song_with("100", a)]);
    let t = &list.songs[0].track;
    assert_eq!(t.artist.as_str(), "Artist");
    assert_eq!(t.album.as_ref().map(|a| a.as_str()), Some("Album"));
}

#[test]
fn bidirectional_and_separator_characters_are_removed() {
    // sanitize keeps these (they are not control characters), so the parser removes them itself.
    let hostile = "fdp.\u{202e}gnp\u{202c} \u{2066}x\u{2069}\u{200e}\u{200f}\u{061c}\u{202a}\u{202b}\u{202d}\u{2028}\u{2029}\u{feff}end";
    assert_eq!(title_of(hostile).as_deref(), Some("fdp.gnp xend"));
    for c in [
        '\u{202e}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}', '\u{200e}', '\u{200f}',
        '\u{061c}', '\u{2028}', '\u{feff}',
    ] {
        assert_eq!(
            clean_text(&format!("a{c}b")).as_str(),
            "ab",
            "U+{:04X}",
            c as u32
        );
    }
    // joiners that real scripts and emoji need stay.
    assert_eq!(
        clean_text("a\u{200d}b\u{200c}c").as_str(),
        "a\u{200d}b\u{200c}c"
    );
}

#[test]
fn markup_and_quotes_are_kept_as_typed() {
    let raw = r#"<script>alert("x")</script> & 'q'"#;
    assert_eq!(title_of(raw).as_deref(), Some(raw));
}

#[test]
fn text_is_trimmed_and_cut_to_the_display_limit() {
    assert_eq!(title_of("  padded \u{a0}").as_deref(), Some("padded"));
    // 600 three-byte characters are 1800 bytes: under the input cap, over the display cap.
    let long: String = "\u{20ac}".repeat(600);
    let out = title_of(&long).expect("accepted");
    assert!(out.len() <= banana_core::track::MAX_TEXT_BYTES);
    assert_eq!(out.len(), 1023, "cut on a character boundary");
    assert!(out.chars().all(|c| c == '\u{20ac}'));
}

#[test]
fn huge_strings_reject_the_item_instead_of_being_trimmed() {
    assert_eq!(
        title_of(&"a".repeat(MAX_TEXT_INPUT_BYTES)).map(|t| t.len()),
        Some(1024)
    );
    assert_eq!(title_of(&"a".repeat(MAX_TEXT_INPUT_BYTES + 1)), None);
    assert_eq!(title_of(&"a".repeat(1_000_000)), None);
    let huge = "b".repeat(MAX_TEXT_INPUT_BYTES + 1);
    for key in ["artistName", "albumName"] {
        assert!(
            only(vec![song_changed(key, Some(json!(huge)))])
                .songs
                .is_empty(),
            "{key}"
        );
    }
    let list = only(vec![
        song_changed("name", Some(json!("a".repeat(5_000_000)))),
        song("2", "Fine"),
    ]);
    assert_eq!(
        (list.songs.len(), list.malformed),
        (1, 1),
        "one hostile item does not cost the others"
    );
}

// ---------- artwork ----------

#[test]
fn artwork_templates_resolve_to_a_concrete_https_url() {
    let list = only(vec![song("1", "A")]);
    let art = list.songs[0].artwork.as_ref().expect("art");
    assert_eq!(art.as_template(), ART);
    assert_eq!(
        art.resolve(300).as_deref(),
        Some("https://is1-ssl.mzstatic.com/image/thumb/Music/test/300x300bb.jpg")
    );
    assert_eq!(art.resolve(0), None);
    assert_eq!(art.resolve(MAX_ARTWORK_EDGE + 1), None);
    assert!(art.resolve(MAX_ARTWORK_EDGE).is_some());
    let all = ArtworkTemplate::parse("https://a1.mzstatic.com/x/{w}x{h}{c}.{f}").expect("valid");
    assert_eq!(
        all.resolve(64).as_deref(),
        Some("https://a1.mzstatic.com/x/64x64bb.jpg")
    );
    assert_eq!(
        all.resolve_editorial(1200, 420, false).as_deref(),
        Some("https://a1.mzstatic.com/x/1200x420bb.jpg")
    );
    assert_eq!(
        all.resolve_editorial(800, 240, true).as_deref(),
        Some("https://a1.mzstatic.com/x/800x240bb.png")
    );
    let png_fixed =
        ArtworkTemplate::parse("https://a1.mzstatic.com/x/{w}x{h}bb.png").expect("valid");
    assert_eq!(
        png_fixed.resolve_editorial(800, 240, true).as_deref(),
        Some("https://a1.mzstatic.com/x/800x240bb.png")
    );
    let jpg_fixed =
        ArtworkTemplate::parse("https://a1.mzstatic.com/x/{w}x{h}bb.jpg").expect("valid");
    assert_eq!(
        jpg_fixed.resolve_editorial(800, 240, true).as_deref(),
        Some("https://a1.mzstatic.com/x/800x240bb.png"),
        "a jpg wordmark template is asked for as the transparent png rendition"
    );
    assert_eq!(
        jpg_fixed.resolve_editorial(1200, 420, false).as_deref(),
        Some("https://a1.mzstatic.com/x/1200x420bb.jpg")
    );
    let square = ArtworkTemplate::parse("https://a1.mzstatic.com/x/300x300bb.jpg").expect("valid");
    assert_eq!(
        square.resolve_editorial(1200, 420, false),
        None,
        "a fixed square is not stretched into a banner"
    );
    assert_eq!(square.resolve_editorial(800, 240, true), None);
    assert_eq!(all.resolve_editorial(0, 420, false), None);
    assert_eq!(
        all.resolve_editorial(MAX_ARTWORK_EDGE + 1, 420, false),
        None
    );
    assert!(
        ArtworkTemplate::parse("https://a1.mzstatic.com/fixed.jpg").is_some(),
        "no placeholder is fine"
    );
}
