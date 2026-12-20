//! Tests for the Apple Music JSON parser. Every fixture is synthetic: invented ids, names and URLs, no recorded response.

use crate::ApiError;
use crate::apple_json::*;
use banana_core::ids::{CatalogId, TrackIdentity};
use serde_json::{Value, json};

const ART: &str = "https://is1-ssl.mzstatic.com/image/thumb/Music/test/{w}x{h}bb.jpg";

fn song_with(id: &str, attrs: Value) -> Value {
    json!({
        "id": id,
        "type": "songs",
        "href": format!("/v1/catalog/us/songs/{id}"),
        "attributes": attrs,
    })
}

fn attrs(id: &str, name: &str) -> Value {
    json!({
        "name": name,
        "artistName": "Test Artist",
        "albumName": "Test Album",
        "durationInMillis": 215_000,
        "genreNames": ["Pop"],
        "releaseDate": "2020-01-01",
        "artwork": {"width": 3000, "height": 3000, "url": ART, "bgColor": "ffffff"},
        "playParams": {"id": id, "kind": "song"},
        "url": "https://music.apple.com/us/song/test/1"
    })
}

fn song(id: &str, name: &str) -> Value {
    song_with(id, attrs(id, name))
}

/// A song whose attribute `key` is replaced by `value` (or removed when `value` is `None`).
fn song_changed(key: &str, value: Option<Value>) -> Value {
    let mut a = attrs("100", "Name");
    match value {
        Some(v) => a[key] = v,
        None => {
            a.as_object_mut().expect("object").remove(key);
        }
    }
    song_with("100", a)
}

fn search(items: Vec<Value>) -> Value {
    json!({
        "results": {"songs": {
            "href": "/v1/catalog/us/search?types=songs&term=test",
            "next": "/v1/catalog/us/search?offset=25&term=test&types=songs",
            "data": items
        }},
        "meta": {"results": {"order": ["songs"], "rawOrder": ["songs"]}}
    })
}

fn data(items: Vec<Value>) -> Value {
    json!({"data": items})
}

fn only(items: Vec<Value>) -> SongList {
    parse_songs(&data(items)).expect("parses")
}

// ---------- good shapes ----------

#[test]
fn search_response_becomes_catalog_tracks() {
    let list = parse_search_songs(&search(vec![song("1001", "First"), song("1002", "Second")]))
        .expect("parses");
    assert_eq!(list.songs.len(), 2);
    assert_eq!((list.unplayable, list.malformed), (0, 0));
    let first = &list.songs[0].track;
    assert_eq!(
        first.identity,
        TrackIdentity::Catalog(CatalogId::new("1001").expect("id"))
    );
    assert_eq!(first.library_id, None);
    assert_eq!(first.title.as_str(), "First");
    assert_eq!(first.artist.as_str(), "Test Artist");
    assert_eq!(first.album.as_ref().map(|a| a.as_str()), Some("Test Album"));
    assert_eq!(first.duration_ms, Some(215_000));
    assert_eq!(list.songs[1].track.title.as_str(), "Second");
    assert_eq!(list.next_offset, Some(25));
}

#[test]
fn songs_by_id_response_parses_one_and_many() {
    assert_eq!(only(vec![song("77", "Solo")]).songs.len(), 1);
    assert_eq!(
        only(vec![song("1", "A"), song("2", "B"), song("3", "C")])
            .songs
            .len(),
        3
    );
    assert!(
        only(vec![]).songs.is_empty(),
        "a song missing from the storefront is an empty list"
    );
}

#[test]
fn a_search_without_songs_is_an_empty_list() {
    let list = parse_search_songs(&json!({"results": {}})).expect("parses");
    assert!(list.songs.is_empty() && list.next_offset.is_none());
}

#[test]
fn storefront_response_yields_the_two_letter_code() {
    let ok = json!({"data": [{"id": "gb", "type": "storefronts", "href": "/v1/storefronts/gb",
        "attributes": {"defaultLanguageTag": "en-GB", "name": "United Kingdom", "supportedLanguageTags": ["en-GB"]}}]});
    assert_eq!(parse_storefront(&ok).expect("parses").as_str(), "gb");
}

#[test]
fn optional_attributes_may_be_absent_or_null() {
    let no_album = only(vec![song_changed("albumName", None)]);
    assert_eq!(no_album.songs[0].track.album, None);
    let null_duration = only(vec![song_changed("durationInMillis", Some(Value::Null))]);
    assert_eq!(null_duration.songs[0].track.duration_ms, None);
    let no_art = only(vec![song_changed("artwork", None)]);
    assert_eq!(no_art.songs.len(), 1);
    assert_eq!(no_art.songs[0].artwork, None);
    let blank_album = only(vec![song_changed("albumName", Some(json!("   ")))]);
    assert_eq!(
        blank_album.songs[0].track.album, None,
        "an album that sanitises to nothing is no album"
    );
}

#[test]
fn unknown_fields_are_ignored() {
    let mut item = song("5", "Plain");
    item["extra"] = json!({"anything": [1, 2, 3]});
    item["attributes"]["somethingNew"] = json!(true);
    assert_eq!(only(vec![item]).songs.len(), 1);
}

#[test]
fn the_identity_is_always_the_catalog_id_that_plays() {
    let list = only(vec![song("12345", "X")]);
    match &list.songs[0].track.identity {
        TrackIdentity::Catalog(id) => assert_eq!(id.as_str(), "12345"),
        other => panic!("not a catalog identity: {other:?}"),
    }
}

// ---------- playParams ----------

#[test]
fn an_item_without_play_params_is_unplayable_and_never_a_track() {
    for missing in [None, Some(Value::Null)] {
        let list = only(vec![
            song_changed("playParams", missing),
            song("2", "Playable"),
        ]);
        assert_eq!(list.songs.len(), 1);
        assert_eq!(list.songs[0].track.title.as_str(), "Playable");
        assert_eq!((list.unplayable, list.malformed), (1, 0));
    }
}

#[test]
fn bad_play_params_make_the_item_malformed() {
    let bad = [
        json!("100"),
        json!(["100"]),
        json!(7),
        json!({}),
        json!({"kind": "song"}),
        json!({"id": 100, "kind": "song"}),
        json!({"id": "999", "kind": "song"}),
        json!({"id": "100", "kind": "musicVideo"}),
        json!({"id": "100", "kind": 3}),
        json!({"id": "100", "kind": "song", "isLibrary": true}),
        json!({"id": "100", "kind": "song", "isLibrary": "no"}),
    ];
    for params in bad {
        let list = only(vec![song_changed("playParams", Some(params.clone()))]);
        assert!(list.songs.is_empty(), "accepted {params}");
        assert_eq!((list.unplayable, list.malformed), (0, 1), "{params}");
    }
}

#[test]
fn play_params_with_extra_apple_fields_are_fine() {
    let params = json!({"id": "100", "kind": "song", "isLibrary": false, "reporting": true, "catalogId": "100"});
    assert_eq!(
        only(vec![song_changed("playParams", Some(params))])
            .songs
            .len(),
        1
    );
}

// ---------- bad shapes ----------

#[test]
fn a_response_that_is_not_an_object_is_refused() {
    for root in [json!([]), json!("x"), json!(null), json!(3), json!(true)] {
        assert_eq!(
            parse_search_songs(&root),
            Err(AppleJsonError::NotAnObject),
            "{root}"
        );
        assert_eq!(
            parse_songs(&root),
            Err(AppleJsonError::NotAnObject),
            "{root}"
        );
        assert_eq!(
            parse_storefront(&root),
            Err(AppleJsonError::NotAnObject),
            "{root}"
        );
    }
}

#[test]
fn a_response_with_the_wrong_structure_is_refused() {
    for root in [
        json!({}),
        json!({"results": []}),
        json!({"results": "songs"}),
        json!({"results": {"songs": []}}),
        json!({"results": {"songs": {"data": "x"}}}),
        json!({"results": {"songs": {"data": {"0": {}}}}}),
        json!({"results": {"songs": {}}}),
        json!({"errors": [{"status": "401"}]}),
    ] {
        assert_eq!(
            parse_search_songs(&root),
            Err(AppleJsonError::WrongShape),
            "{root}"
        );
    }
    for root in [
        json!({}),
        json!({"data": {}}),
        json!({"data": "x"}),
        json!({"data": null}),
        json!({"results": {}}),
    ] {
        assert_eq!(
            parse_songs(&root),
            Err(AppleJsonError::WrongShape),
            "{root}"
        );
    }
}

#[test]
fn items_with_the_wrong_shape_are_rejected_one_by_one() {
    let mut no_id = song("1", "A");
    no_id.as_object_mut().expect("object").remove("id");
    let mut no_attrs = song("1", "A");
    no_attrs
        .as_object_mut()
        .expect("object")
        .remove("attributes");
    let mut no_type = song("1", "A");
    no_type.as_object_mut().expect("object").remove("type");
    let mut wrong_type = song("1", "A");
    wrong_type["type"] = json!("music-videos");
    let mut library_type = song("1", "A");
    library_type["type"] = json!("library-songs");
    let mut numeric_id = song("1", "A");
    numeric_id["id"] = json!(1);
    let mut attrs_array = song("1", "A");
    attrs_array["attributes"] = json!([]);
    let items = vec![
        json!("string"),
        json!(5),
        json!(null),
        json!([]),
        json!({}),
        no_id,
        no_attrs,
        no_type,
        wrong_type,
        library_type,
        numeric_id,
        attrs_array,
        song("9", "Good"),
    ];
    let list = only(items);
    assert_eq!(list.songs.len(), 1, "only the good item survives");
    assert_eq!(list.songs[0].track.title.as_str(), "Good");
    assert_eq!((list.unplayable, list.malformed), (0, 12));
}

#[test]
fn required_attributes_with_the_wrong_type_reject_the_item() {
    for (key, value) in [
        ("name", json!(5)),
        ("name", json!(null)),
        ("name", json!(["x"])),
        ("name", json!("")),
        ("name", json!(" \u{7} ")),
        ("artistName", json!({"a": 1})),
        ("artistName", json!(true)),
        ("artistName", json!("")),
        ("albumName", json!(12)),
        ("albumName", json!(["x"])),
        ("durationInMillis", json!("215000")),
        ("durationInMillis", json!(-1)),
        ("durationInMillis", json!(215000.5)),
        ("durationInMillis", json!(1.0e3)),
        ("durationInMillis", json!(MAX_DURATION_MS + 1)),
        ("durationInMillis", json!(u64::MAX)),
        ("durationInMillis", json!([1])),
    ] {
        let list = only(vec![song_changed(key, Some(value.clone()))]);
        assert!(list.songs.is_empty(), "accepted {key} = {value}");
        assert_eq!(list.malformed, 1, "{key} = {value}");
    }
    let mut missing_name = attrs("100", "x");
    missing_name.as_object_mut().expect("object").remove("name");
    assert!(only(vec![song_with("100", missing_name)]).songs.is_empty());
    let boundary = only(vec![song_changed(
        "durationInMillis",
        Some(json!(MAX_DURATION_MS)),
    )]);
    assert_eq!(boundary.songs[0].track.duration_ms, Some(86_400_000));
    let zero = only(vec![song_changed("durationInMillis", Some(json!(0)))]);
    assert_eq!(zero.songs[0].track.duration_ms, Some(0));
}

#[test]
fn ids_that_could_escape_a_path_or_a_command_are_rejected() {
    for id in [
        "",
        " ",
        "a b",
        "..",
        "a..b",
        "../x",
        "a/b",
        "a?b",
        "a#b",
        "a\\b",
        "a\u{0}b",
        "caf\u{e9}",
        "\u{202e}1",
        "$1",
        "1,2",
        // No letter or digit: a `.` segment folds the request path into its parent.
        ".",
        "...",
        "-",
        "_",
        "-.-",
        "._.",
    ] {
        let list = only(vec![song_with(id, attrs(id, "x"))]);
        assert!(list.songs.is_empty(), "accepted id {id:?}");
        assert_eq!(list.malformed, 1, "{id:?}");
        assert!(!is_catalog_song_id(id), "{id:?}");
    }
    let long = "9".repeat(MAX_CATALOG_ID_BYTES + 1);
    assert!(
        only(vec![song_with(&long, attrs(&long, "x"))])
            .songs
            .is_empty()
    );
    let exact = "9".repeat(MAX_CATALOG_ID_BYTES);
    assert_eq!(
        only(vec![song_with(&exact, attrs(&exact, "x"))])
            .songs
            .len(),
        1
    );
    for ok in ["1", "a.b", "a_b", "A-b", "i.AbC123", "a.", "-a", "_1"] {
        assert!(is_catalog_song_id(ok), "{ok}");
    }
}

#[test]
fn the_storefront_must_be_a_two_letter_lowercase_code() {
    let wrap = |id: Value, ty: &str| json!({"data": [{"id": id, "type": ty}]});
    for bad in [
        wrap(json!("US"), "storefronts"),
        wrap(json!("usa"), "storefronts"),
        wrap(json!("u"), "storefronts"),
        wrap(json!(""), "storefronts"),
        wrap(json!(5), "storefronts"),
        wrap(json!("u1"), "storefronts"),
        wrap(json!("us"), "songs"),
        wrap(json!("\u{202e}u"), "storefronts"),
        json!({"data": []}),
        json!({"data": [null]}),
        json!({"data": ["us"]}),
        json!({"data": [{"type": "storefronts"}]}),
    ] {
        assert_eq!(
            parse_storefront(&bad),
            Err(AppleJsonError::BadStorefront),
            "{bad}"
        );
    }
    for bad in [
        json!({}),
        json!({"data": "us"}),
        json!({"data": {"id": "us"}}),
    ] {
        assert_eq!(
            parse_storefront(&bad),
            Err(AppleJsonError::WrongShape),
            "{bad}"
        );
    }
    assert!(is_storefront_code("us") && !is_storefront_code("US") && !is_storefront_code("usa"));
}

// ---------- size limits ----------

#[test]
fn the_item_count_is_capped() {
    let items = |n: usize| {
        (0..n)
            .map(|i| song(&format!("{}", 1000 + i), "S"))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        parse_songs(&data(items(MAX_ITEMS)))
            .expect("at the cap")
            .songs
            .len(),
        MAX_ITEMS
    );
    assert_eq!(
        parse_songs(&data(items(MAX_ITEMS + 1))),
        Err(AppleJsonError::TooManyItems)
    );
    assert_eq!(
        parse_search_songs(&search(items(MAX_ITEMS + 1))),
        Err(AppleJsonError::TooManyItems)
    );
}

#[test]
fn raw_text_over_the_size_limit_is_refused_before_parsing() {
    let pad = "x".repeat(MAX_RESPONSE_BYTES);
    let text = format!(r#"{{"data":[],"pad":"{pad}"}}"#);
    assert!(text.len() > MAX_RESPONSE_BYTES);
    assert_eq!(parse_songs_str(&text), Err(AppleJsonError::TooLarge));
    assert_eq!(parse_search_songs_str(&text), Err(AppleJsonError::TooLarge));
    assert_eq!(parse_storefront_str(&text), Err(AppleJsonError::TooLarge));
    let exact = format!(
        r#"{{"data":[],"pad":"{}"}}"#,
        "x".repeat(MAX_RESPONSE_BYTES - 20)
    );
    assert_eq!(
        exact.len(),
        MAX_RESPONSE_BYTES,
        "the fixture is exactly at the limit"
    );
    assert!(parse_songs_str(&exact).is_ok());
}

#[test]
fn raw_text_that_is_not_json_or_is_nested_too_deep_is_refused() {
    for text in ["", "not json", "{", r#"{"data":[}"#, "\u{0}", "[]x"] {
        assert!(parse_songs_str(text).is_err(), "{text:?}");
    }
    assert_eq!(parse_songs_str("{"), Err(AppleJsonError::Json));
    let deep = format!("{}{}", "[".repeat(5000), "]".repeat(5000));
    assert_eq!(
        parse_songs_str(&deep),
        Err(AppleJsonError::Json),
        "nesting beyond the reader's limit"
    );
    let nested_ok = json!({"data": [], "meta": {"a": {"b": {"c": [[[[1]]]]}}}});
    assert!(
        parse_songs(&nested_ok).is_ok(),
        "unknown nested fields are fine"
    );
}

#[test]
fn raw_text_round_trips_through_the_str_entry_points() {
    let text = search(vec![song("31", "Via text")]).to_string();
    let list = parse_search_songs_str(&text).expect("parses");
    assert_eq!(list.songs[0].track.title.as_str(), "Via text");
    assert_eq!(
        parse_songs_str(&data(vec![song("32", "B")]).to_string())
            .expect("parses")
            .songs
            .len(),
        1
    );
    let sf = json!({"data": [{"id": "de", "type": "storefronts"}]}).to_string();
    assert_eq!(parse_storefront_str(&sf).expect("parses").as_str(), "de");
}

// ---------- hostile text ----------

fn title_of(raw: &str) -> Option<String> {
    only(vec![song_changed("name", Some(json!(raw)))])
        .songs
        .first()
        .map(|s| s.track.title.as_str().to_owned())
}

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
        jpg_fixed.resolve_editorial(800, 240, true),
        None,
        "no PNG can be derived from a jpg-only template"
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

#[test]
fn unusable_artwork_costs_the_art_not_the_song() {
    let long = format!(
        "https://is1.mzstatic.com/{}",
        "a".repeat(MAX_ARTWORK_URL_BYTES)
    );
    for url in [
        json!("http://is1-ssl.mzstatic.com/a.jpg"),
        json!("https://mzstatic.com/a.jpg"),
        json!("https://evil.com/a.jpg"),
        json!("https://mzstatic.com.evil.com/a.jpg"),
        json!("https://evil.com/.mzstatic.com/a.jpg"),
        json!("https://user@is1.mzstatic.com/a.jpg"),
        json!("https://is1.mzstatic.com:8443/a.jpg"),
        json!("https://IS1.mzstatic.com/a.jpg"),
        json!("https://is1.mzstatic.com/a b.jpg"),
        json!("https://is1.mzstatic.com/a\u{0}.jpg"),
        json!("https://is1.mzstatic.com/{x}.jpg"),
        json!("https://is1.mzstatic.com/{w.jpg"),
        json!("https://is1.mzstatic.com/w}.jpg"),
        json!("https://is1.mzstatic.com/{"),
        json!("javascript:alert(1)"),
        json!("data:image/png;base64,AAAA"),
        json!("//is1.mzstatic.com/a.jpg"),
        json!(long),
        json!(5),
        json!(null),
    ] {
        let artwork = json!({"url": url});
        let list = only(vec![song_changed("artwork", Some(artwork))]);
        assert_eq!(list.songs.len(), 1, "the song stays for {url}");
        assert_eq!(list.songs[0].artwork, None, "accepted artwork {url}");
    }
    for shape in [
        json!("https://is1.mzstatic.com/a.jpg"),
        json!([]),
        json!({"width": 1}),
    ] {
        let list = only(vec![song_changed("artwork", Some(shape))]);
        assert_eq!(
            (list.songs.len(), list.songs[0].artwork.is_none()),
            (1, true)
        );
    }
}

// ---------- cursor ----------

fn next_offset_of(next: Value) -> (Option<u32>, usize) {
    let mut v = search(vec![song("1", "A")]);
    v["results"]["songs"]["next"] = next;
    let list = parse_search_songs(&v).expect("parses");
    (list.next_offset, list.songs.len())
}

#[test]
fn only_the_validated_offset_of_a_next_link_is_kept() {
    for (next, expected) in [
        ("/v1/catalog/us/search?offset=25&term=test&types=songs", 25),
        ("/v1/catalog/us/search?offset=25", 25),
        ("/v1/catalog/gb/search?term=a&offset=0&types=songs", 0),
        ("/v1/catalog/us/search?term=a&types=songs&offset=007", 7),
        ("/v1/catalog/us/songs?offset=999999999", 999_999_999),
        ("/v1/me/library/songs?offset=100&limit=25", 100),
    ] {
        assert_eq!(next_offset_of(json!(next)), (Some(expected), 1), "{next}");
    }
}

#[test]
fn the_offset_survives_a_next_link_that_echoes_the_longest_search_term() {
    // A search term of 255 bytes, every byte percent-encoded as Apple echoes it, makes a link well over 512 bytes.
    let term = format!("{}a", "\u{e9}".repeat(127));
    assert_eq!(term.len(), 255);
    let encoded: String = term.bytes().map(|b| format!("%{b:02X}")).collect();
    let link =
        format!("/v1/catalog/us/search?l=en-US&limit=25&offset=25&term={encoded}&types=songs");
    assert!(
        link.len() > 512 && link.len() <= MAX_NEXT_LINK_BYTES,
        "{}",
        link.len()
    );
    assert_eq!(next_offset_of(json!(link)), (Some(25), 1));
    // The same link up to the exact limit is read, one byte more is not, and the page itself still parses.
    let pad = |n: usize| format!("/v1/catalog/us/search?offset=25&x={}", "a".repeat(n));
    let base = pad(0).len();
    assert_eq!(pad(MAX_NEXT_LINK_BYTES - base).len(), MAX_NEXT_LINK_BYTES);
    assert_eq!(
        next_offset_of(json!(pad(MAX_NEXT_LINK_BYTES - base))),
        (Some(25), 1)
    );
    assert_eq!(
        next_offset_of(json!(pad(MAX_NEXT_LINK_BYTES - base + 1))),
        (None, 1)
    );
}

#[test]
fn a_next_link_that_could_name_another_path_is_dropped_and_the_page_survives() {
    let long = format!("/v1/catalog/us/search?offset=5&x={}", "a".repeat(1100));
    let hostile = [
        // The reviewed case: the link climbs out of the catalog into the account's library.
        json!("/v1/catalog/us/../../me/library?offset=25"),
        json!("/v1/catalog/us/search/../../me/library?offset=25"),
        json!("/v1/me/../catalog/us/search?offset=25"),
        json!("/v1/catalog/us/./search?offset=25"),
        json!("/v1/catalog/us/-/search?offset=25"),
        json!("/v1/me//library?offset=25"),
        json!("/v1/me/%2e%2e/library?offset=25"),
        json!("/v1/me/a%2Fb?offset=25"),
        json!("/v1/catalog/US/search?offset=25"),
        json!("/v1/catalog/u/search?offset=25"),
        json!("/v1/catalog/usa/search?offset=25"),
        json!("/v1/catalogs/us/search?offset=25"),
        json!("/v1/meow?offset=25"),
        json!("/v1/storefronts/us?offset=25"),
        json!("/v2/catalog/us/search?offset=25"),
        json!("https://api.music.apple.com/v1/catalog/us/search?offset=25"),
        json!("//x/v1/me/library?offset=25"),
        json!("/v1/me/library"),
        json!("/v1/me/library?"),
        json!("/v1/me/library?offset="),
        json!("/v1/me/library?offset=-5"),
        json!("/v1/me/library?offset=+5"),
        json!("/v1/me/library?offset=5.5"),
        json!("/v1/me/library?offset=abc"),
        json!("/v1/me/library?offset=25#frag"),
        json!("/v1/me/library?offset=1000000000"),
        json!("/v1/me/library?offset=\u{663}"),
        json!("/v1/me/library?offset=25&offset=26"),
        json!("/v1/me/library?xoffset=25"),
        json!("/v1/me/library?Offset=25"),
        json!("/v1/me/lib rary?offset=25"),
        json!("/v1/me/library\n?offset=25"),
        json!(long),
        json!(format!("/v1/me/{}?offset=1", "a".repeat(300))),
        json!(5),
        json!(null),
        json!(["/v1/me/library?offset=25"]),
    ];
    for next in hostile {
        assert_eq!(next_offset_of(next.clone()), (None, 1), "kept {next}");
    }
    let no_next = parse_songs(&data(vec![song("1", "A")])).expect("parses");
    assert_eq!(no_next.next_offset, None);
}

// ---------- errors ----------

#[test]
fn errors_are_static_text_and_convert_to_decode() {
    for e in [
        AppleJsonError::Json,
        AppleJsonError::TooLarge,
        AppleJsonError::NotAnObject,
        AppleJsonError::WrongShape,
        AppleJsonError::TooManyItems,
        AppleJsonError::BadStorefront,
    ] {
        assert!(!e.to_string().is_empty());
        assert_eq!(ApiError::from(e), ApiError::Decode);
    }
    let secret = "SECRET-TOKEN-TEXT";
    let err = parse_songs(&json!({"data": secret})).expect_err("wrong shape");
    assert!(!err.to_string().contains(secret));
}

#[test]
fn a_mixed_page_keeps_order_and_counts_what_it_drops() {
    let list = only(vec![
        song("1", "One"),
        song_changed("playParams", None),
        song("3", "Three"),
        json!("junk"),
        song("5", "Five"),
    ]);
    let titles: Vec<&str> = list.songs.iter().map(|s| s.track.title.as_str()).collect();
    assert_eq!(titles, ["One", "Three", "Five"]);
    assert_eq!((list.unplayable, list.malformed), (1, 1));
}

fn library(items: &[Value]) -> Value {
    json!({"data": items, "meta": {"total": items.len()}})
}

fn library_song(id: &str) -> Value {
    json!({"id": id, "type": "library-songs", "attributes": {"name": "Mine"}})
}

#[test]
fn the_library_fingerprint_follows_the_first_library_ids_in_order() {
    let ab =
        parse_library_fingerprint(&library(&[library_song("i.a1"), library_song("i.b2")])).unwrap();
    assert_eq!(ab, crate::library_fingerprint_of(["i.a1", "i.b2"]));
    assert!(
        ab.as_deref()
            .is_some_and(|f| f.len() == 16 && f.bytes().all(|b| b.is_ascii_hexdigit()))
    );
    let ba =
        parse_library_fingerprint(&library(&[library_song("i.b2"), library_song("i.a1")])).unwrap();
    assert_ne!(ab, ba, "API order counts");
    assert_eq!(parse_library_fingerprint(&library(&[])).unwrap(), None);
    // Only the first songs count.
    let many: Vec<Value> = (0..40).map(|n| library_song(&format!("i.{n}"))).collect();
    let first: Vec<Value> = many[..crate::FINGERPRINT_SONGS].to_vec();
    assert_eq!(
        parse_library_fingerprint(&library(&many)).unwrap(),
        parse_library_fingerprint(&library(&first)).unwrap()
    );
}

#[test]
fn a_library_answer_with_anything_but_plain_library_songs_is_refused() {
    for bad in [
        json!({"id": "i.a1", "type": "songs"}),
        json!({"id": "i/../a", "type": "library-songs"}),
        json!({"id": 7, "type": "library-songs"}),
        json!("i.a1"),
    ] {
        assert!(
            parse_library_fingerprint(&library(&[library_song("i.ok"), bad.clone()])).is_err(),
            "{bad}"
        );
    }
    assert!(parse_library_fingerprint(&json!({"results": {}})).is_err());
    let too_many: Vec<Value> = (0..=MAX_ITEMS)
        .map(|n| library_song(&format!("i.{n}")))
        .collect();
    assert!(parse_library_fingerprint(&library(&too_many)).is_err());
}

// ========== Home and Library browse parsers ==========

fn lib_song_item(id: &str, name: &str, catalog_id: Option<&str>) -> Value {
    let mut play = json!({"kind": "song", "id": id, "isLibrary": true});
    if let Some(catalog) = catalog_id {
        play["catalogId"] = json!(catalog);
    }
    json!({
        "id": id,
        "type": "library-songs",
        "attributes": {
            "name": name,
            "artistName": "Library Artist",
            "albumName": "Library Album",
            "durationInMillis": 180_000,
            "inFavorites": true,
            "artwork": {"url": ART},
            "playParams": play,
        }
    })
}

fn catalog_album_item(id: &str, name: &str) -> Value {
    json!({
        "id": id,
        "type": "albums",
        "attributes": {"name": name, "artistName": "Album Artist", "trackCount": 12, "artwork": {"url": ART}}
    })
}

fn library_album_item(id: &str, name: &str) -> Value {
    json!({
        "id": id,
        "type": "library-albums",
        "attributes": {"name": name, "artistName": "Library Album Artist", "trackCount": 9}
    })
}

fn catalog_playlist_item(id: &str, name: &str) -> Value {
    json!({
        "id": id,
        "type": "playlists",
        "attributes": {"name": name, "curatorName": "Apple Music", "trackCount": 30, "artwork": {"url": ART}}
    })
}

fn library_artist_item(id: &str, name: &str, favorite: Option<bool>) -> Value {
    let mut attrs = json!({"name": name});
    if let Some(favorite) = favorite {
        attrs["inFavorites"] = json!(favorite);
    }
    json!({"id": id, "type": "library-artists", "attributes": attrs})
}

fn library_playlist_item(id: &str, name: &str, full: bool) -> Value {
    let mut attrs = json!({"name": name});
    if full {
        attrs["curatorName"] = json!("Curator");
        attrs["canEdit"] = json!(true);
        attrs["hasCatalog"] = json!(false);
        attrs["isPublic"] = json!(true);
        attrs["dateAdded"] = json!("2026-12-01T10:00:00Z");
        attrs["trackCount"] = json!(42);
        attrs["artwork"] = json!({"url": ART});
    }
    json!({"id": id, "type": "library-playlists", "attributes": attrs})
}

fn browse_page(items: Vec<Value>, next: Option<&str>) -> Value {
    let mut page = json!({"data": items});
    if let Some(next) = next {
        page["next"] = json!(next);
    }
    page
}

#[test]
fn browse_ids_language_tags_and_limits_are_strict() {
    assert_eq!(RECOMMENDATIONS_LIMIT, 2);
    assert_eq!(RECOMMENDATION_CONTENTS_LIMIT, 10);
    assert_eq!(RECENT_PLAYED_LIMIT, 10);
    assert_eq!(
        (RECENT_TRACKS_DEFAULT_LIMIT, RECENT_TRACKS_MAX_LIMIT),
        (10, 30)
    );
    assert_eq!(HEAVY_ROTATION_LIMIT, 8);
    assert_eq!(RECENTLY_ADDED_LIMIT, 25);
    assert_eq!(LIBRARY_SONGS_LIMIT, 25);
    assert_eq!(LIBRARY_ALBUMS_LIMIT, 25);
    assert_eq!(LIBRARY_ARTISTS_LIMIT, 25);
    assert_eq!(LIBRARY_PLAYLISTS_LIMIT, 25);
    assert_eq!((TRACKS_DEFAULT_LIMIT, TRACKS_MAX_LIMIT), (25, 100));
    assert_eq!(GENRES_LIMIT, 20);
    assert_eq!((CHARTS_DEFAULT_LIMIT, CHARTS_MAX_LIMIT), (10, 200));
    assert_eq!(MAX_CHART_ITEMS, 200);
    assert!(is_apple_resource_id("i.AbC123"));
    assert!(is_apple_resource_id("pl.u-123_abc"));
    assert!(is_apple_resource_id(&"a".repeat(128)));
    for bad in [
        "", " ", ".", "..", "a..b", "a/b", "a?b", "a b", "a#b", "a\nb", "é", "._-", "---",
    ] {
        assert!(!is_apple_resource_id(bad), "{bad:?}");
    }
    assert!(!is_apple_resource_id(&"a".repeat(129)));
    for ok in ["en", "pt-BR", "zh-Hans-CN", "es-419"] {
        assert!(is_language_tag(ok), "{ok}");
    }
    for bad in [
        "EN",
        "e",
        "en_US",
        "en-",
        "pt-BR-",
        "en--US",
        "en-123456789",
        "en US",
        "en-US!",
        "",
    ] {
        assert!(!is_language_tag(bad), "{bad:?}");
    }
    assert!(!is_language_tag(&"a".repeat(36)));
    assert_eq!(MAX_BROWSE_OFFSET, 1_000_000_000);
}

#[test]
fn recommendations_parse_mixed_groups_and_nested_contents() {
    let fixture = json!({
        "next": "/v1/me/recommendations?offset=2&limit=2",
        "data": [
            {
                "id": "rec.group1",
                "type": "personal-recommendation",
                "attributes": {
                    "title": {"stringForDisplay": "Made for You"},
                    "resourceTypes": ["playlists", "albums"],
                    "isGroupRecommendation": false
                },
                "relationships": {
                    "contents": {
                        "next": "/v1/me/recommendations/rec.group1/contents?offset=10&limit=10",
                        "data": [
                            catalog_playlist_item("pl.1", "Road Trip"),
                            catalog_album_item("alb.1", "Album One"),
                            song("1001", "Song One"),
                            lib_song_item("i.abc", "Mapped", Some("2002")),
                            lib_song_item("i.upload", "Only Upload", None),
                            {"id": "st.1", "type": "stations", "attributes": {"name": "Radio"}},
                            {"id": "songs", "type": "songs", "attributes": {"name": "No Params", "artistName": "A"}},
                            {"id": "bad", "type": "albums", "attributes": {"name": 5}}
                        ]
                    }
                }
            },
            {
                "id": "rec.group2",
                "type": "personal-recommendation",
                "attributes": {"title": {"stringForDisplay": "New Music"}, "resourceTypes": ["albums"]}
            },
            {"id": "other", "type": "something-else"},
            {"id": "bad group", "type": "personal-recommendation", "attributes": {}}
        ]
    });
    let page = parse_recommendations(&fixture, 2, 0, None).expect("parses");
    assert_eq!(page.groups.len(), 2);
    assert_eq!(
        (page.unplayable, page.unsupported, page.malformed),
        (1, 2, 2)
    );
    assert_eq!(page.next_offset, Some(2));
    let first = &page.groups[0];
    assert_eq!(first.id.as_str(), "rec.group1");
    assert_eq!(first.title.as_str(), "Made for You");
    assert_eq!(first.resource_types, ["playlists", "albums"]);
    assert_eq!(first.is_group_recommendation, Some(false));
    assert_eq!(first.contents_next_offset, Some(10));
    assert_eq!(first.items.len(), 5);
    assert!(matches!(&first.items[0], BrowseItem::Playlist(p) if p.title.as_str() == "Road Trip"));
    assert!(matches!(&first.items[1], BrowseItem::Album(a) if a.title.as_str() == "Album One"));
    assert!(matches!(&first.items[2], BrowseItem::Song(s) if s.track.title.as_str() == "Song One"));
    match &first.items[3] {
        BrowseItem::LibrarySong(s) => {
            assert!(s.is_playable());
            assert_eq!(
                s.track.library_id.as_ref().map(|l| l.as_str()),
                Some("i.abc")
            );
            assert_eq!(
                s.track.identity,
                TrackIdentity::Catalog(CatalogId::new("2002").expect("id"))
            );
        }
        other => panic!("not a mapped library song: {other:?}"),
    }
    match &first.items[4] {
        BrowseItem::LibrarySong(s) => {
            assert!(!s.is_playable());
            assert_eq!(
                s.track.identity,
                TrackIdentity::LibraryUpload(
                    banana_core::ids::LibraryId::new("i.upload").expect("id")
                )
            );
        }
        other => panic!("not an upload: {other:?}"),
    }
    let second = &page.groups[1];
    assert!(second.items.is_empty());
    assert_eq!(second.is_group_recommendation, None);
    assert_eq!(second.contents_next_offset, None);
    // A repeated cursor is dropped, the page stays.
    let again = parse_recommendations(&fixture, 2, 2, None).expect("parses");
    assert_eq!(again.next_offset, None);
    assert_eq!(again.groups.len(), 2);
}

#[test]
fn recommendation_contents_parse_mixed_items_and_validate_the_next_route() {
    let items = vec![
        catalog_playlist_item("pl.1", "Mix"),
        catalog_album_item("alb.1", "Album"),
        lib_song_item("i.abc", "Mapped", Some("2002")),
        song("1001", "Song"),
        json!("junk"),
        json!({"id": "v", "type": "music-videos"}),
    ];
    let next = "/v1/me/recommendations/rec.group1/contents?offset=10&limit=10";
    let page = parse_recommendation_contents(
        &browse_page(items.clone(), Some(next)),
        "rec.group1",
        10,
        0,
        None,
    )
    .expect("parses");
    assert_eq!(page.items.len(), 4);
    assert_eq!(
        (page.unplayable, page.unsupported, page.malformed),
        (0, 1, 1)
    );
    assert_eq!(page.next_offset, Some(10));
    // Another group's route and a repeated offset are both dropped.
    assert_eq!(
        parse_recommendation_contents(
            &browse_page(items.clone(), Some(next)),
            "rec.other",
            10,
            0,
            None
        )
        .expect("parses")
        .next_offset,
        None
    );
    assert_eq!(
        parse_recommendation_contents(
            &browse_page(items.clone(), Some(next)),
            "rec.group1",
            10,
            10,
            None
        )
        .expect("parses")
        .next_offset,
        None
    );
    assert_eq!(
        parse_recommendation_contents(
            &browse_page(
                vec![json!({"id": "p", "type": "playlists", "attributes": {"name": "P"}})],
                None
            ),
            "rec.group1",
            10,
            0,
            None
        )
        .expect("parses")
        .items
        .len(),
        1
    );
    assert_eq!(
        parse_recommendation_contents(&json!({"data": "x"}), "rec.group1", 10, 0, None),
        Err(AppleJsonError::WrongShape)
    );
    let too_many: Vec<Value> = (0..=MAX_ITEMS).map(|_| song("1", "A")).collect();
    assert_eq!(
        parse_recommendation_contents(&browse_page(too_many, None), "rec.group1", 10, 0, None),
        Err(AppleJsonError::TooManyItems)
    );
}

#[test]
fn recent_played_containers_parse_mixed_resources_and_reject_other_routes() {
    let items = vec![
        catalog_album_item("alb.1", "Album"),
        library_album_item("l.alb", "Library Album"),
        catalog_playlist_item("pl.1", "Playlist"),
        library_playlist_item("p.lib", "Library Playlist", true),
        catalog_playlist_item("pl.2", "Duplicate Title"),
        json!({"id": "st.1", "type": "stations", "attributes": {"name": "Radio"}}),
        json!({"id": "bad", "type": "albums", "attributes": {"name": 7}}),
        json!("junk"),
    ];
    let next = "/v1/me/recent/played?types=albums,library-albums,playlists,library-playlists&offset=10&limit=10";
    let page =
        parse_recent_played(&browse_page(items.clone(), Some(next)), 10, 0, None).expect("parses");
    assert_eq!(page.items.len(), 5, "mixed order is preserved");
    assert_eq!((page.unsupported, page.malformed), (1, 2));
    assert_eq!(page.next_offset, Some(10));
    match &page.items[0] {
        BrowseItem::Album(a) => {
            assert_eq!(a.id.as_str(), "alb.1");
            assert_eq!(a.title.as_str(), "Album");
            assert_eq!(a.artist.as_ref().map(|t| t.as_str()), Some("Album Artist"));
            assert_eq!(a.track_count, Some(12));
            assert_eq!(a.artwork.as_ref().map(|a| a.as_template()), Some(ART));
        }
        other => panic!("not an album: {other:?}"),
    }
    match &page.items[1] {
        BrowseItem::LibraryAlbum(a) => {
            assert_eq!(a.library_id.as_str(), "l.alb");
            assert_eq!(a.track_count, Some(9));
            assert_eq!(a.artwork, None);
        }
        other => panic!("not a library album: {other:?}"),
    }
    match &page.items[3] {
        BrowseItem::LibraryPlaylist(p) => {
            assert_eq!(p.library_id.as_str(), "p.lib");
            assert_eq!(p.can_edit, Some(true));
            assert_eq!(p.has_catalog, Some(false));
            assert_eq!(p.is_public, Some(true));
            assert_eq!(
                p.date_added.as_ref().map(|d| d.as_str()),
                Some("2026-12-01T10:00:00Z")
            );
        }
        other => panic!("not a library playlist: {other:?}"),
    }
    for bad_next in [
        "/v1/me/recent/played/tracks?offset=10",
        "/v1/me/recent/played?offset=10&include=songs",
        "/v1/me/recent/played?offset=0",
        "/v1/me/recent/played?limit=10",
        "/v1/recent/played?offset=10",
    ] {
        assert_eq!(
            parse_recent_played(&browse_page(items.clone(), Some(bad_next)), 10, 0, None)
                .expect("page survives")
                .next_offset,
            None,
            "{bad_next}"
        );
    }
    // A repeated cursor for the same request is dropped.
    assert_eq!(
        parse_recent_played(&browse_page(items.clone(), Some(next)), 10, 10, None)
            .expect("parses")
            .next_offset,
        None
    );
    // Empty array is success.
    let empty = parse_recent_played(&json!({"data": []}), 10, 0, None).expect("parses");
    assert!(empty.items.is_empty() && empty.next_offset.is_none());
    assert_eq!(
        parse_recent_played(&json!({"data": {}}), 10, 0, None),
        Err(AppleJsonError::WrongShape)
    );
}

#[test]
fn recent_tracks_parse_catalog_and_library_rows() {
    let items = vec![
        song("1001", "Catalog One"),
        lib_song_item("i.abc", "Mapped Library", Some("2002")),
        lib_song_item("i.upload", "Upload Only", None),
        json!({"id": "songs", "type": "songs", "attributes": {"name": "No Params", "artistName": "A"}}),
        json!({"id": "v", "type": "music-videos", "attributes": {"name": "Video"}}),
        json!({"id": "bad", "type": "library-songs", "attributes": {"name": "Broken"}}),
    ];
    let next = "/v1/me/recent/played/tracks?types=songs,library-songs&offset=10&limit=10";
    let page = parse_recent_tracks(&browse_page(items, Some(next)), 10, 0, None).expect("parses");
    assert_eq!(page.tracks.len(), 3);
    assert_eq!(
        (page.unplayable, page.unsupported, page.malformed),
        (1, 1, 1)
    );
    assert_eq!(page.next_offset, Some(10));
    assert!(
        matches!(&page.tracks[0], BrowseTrack::Catalog(s) if s.track.title.as_str() == "Catalog One")
    );
    match &page.tracks[1] {
        BrowseTrack::Library(s) => {
            assert!(s.is_playable());
            assert_eq!(
                s.track.identity,
                TrackIdentity::Catalog(CatalogId::new("2002").expect("id"))
            );
            assert_eq!(
                s.track.library_id.as_ref().map(|l| l.as_str()),
                Some("i.abc")
            );
            assert_eq!(s.in_favorites, Some(true));
        }
        other => panic!("not a mapped row: {other:?}"),
    }
    match &page.tracks[2] {
        BrowseTrack::Library(s) => {
            assert!(!s.is_playable());
            assert!(matches!(s.track.identity, TrackIdentity::LibraryUpload(_)));
            assert_eq!(
                s.track.library_id.as_ref().map(|l| l.as_str()),
                Some("i.upload")
            );
        }
        other => panic!("not an upload: {other:?}"),
    }
    assert_eq!(
        parse_recent_tracks(
            &browse_page(vec![song("1", "A")], Some("/v1/me/recent/played?offset=10")),
            10,
            0,
            None
        )
        .expect("parses")
        .next_offset,
        None
    );
    let empty = parse_recent_tracks(&json!({"data": []}), 10, 0, None).expect("parses");
    assert!(empty.tracks.is_empty());
}

#[test]
fn library_songs_preserve_catalog_mappings_and_upload_only_rows() {
    let mapped = lib_song_item("i.abc", "Mapped", Some("12345"));
    let upload = lib_song_item("i.upload", "Upload Only", None);
    let mut unliked = lib_song_item("i.false", "Not Favorite", None);
    unliked["attributes"]["inFavorites"] = json!(false);
    let mut minimal = lib_song_item("i.min", "Minimal", None);
    let attrs = minimal["attributes"].as_object_mut().expect("attrs");
    for key in ["albumName", "durationInMillis", "inFavorites", "artwork"] {
        attrs.remove(key);
    }
    let mut bad_mapping = lib_song_item("i.badmap", "Bad Mapping", None);
    bad_mapping["attributes"]["playParams"]["catalogId"] = json!("a/b");
    let mut bad_library_flag = lib_song_item("i.badflag", "Bad Flag", None);
    bad_library_flag["attributes"]["playParams"]["isLibrary"] = json!(false);
    let mut wrong_play_id = lib_song_item("i.wrongid", "Wrong Play Id", None);
    wrong_play_id["attributes"]["playParams"]["id"] = json!("i.other");
    let mut hostile = lib_song_item("i.hostile", "Ti\u{202e}tle\u{0}", None);
    hostile["attributes"]["artistName"] = json!("Ar\u{7}tist");
    let fixture = browse_page(
        vec![
            mapped.clone(),
            upload.clone(),
            unliked,
            minimal,
            wrong_play_id,
            bad_mapping,
            bad_library_flag,
            json!({"id": "p.1", "type": "library-playlists", "attributes": {"name": "Other Type"}}),
            json!({"id": "i.notype", "attributes": {"name": "No Type"}}),
            json!("junk"),
            hostile,
        ],
        Some("/v1/me/library/songs?offset=25&limit=25"),
    );
    let page = parse_library_songs(&fixture, 25, 0, None).expect("parses");
    assert_eq!(page.songs.len(), 5);
    assert_eq!((page.unsupported, page.malformed), (1, 5));
    assert_eq!(page.next_offset, Some(25));
    let s = &page.songs[0];
    assert!(s.is_playable());
    assert_eq!(
        s.track.identity,
        TrackIdentity::Catalog(CatalogId::new("12345").expect("id"))
    );
    assert_eq!(
        s.track.library_id.as_ref().map(|l| l.as_str()),
        Some("i.abc")
    );
    assert_eq!(s.in_favorites, Some(true));
    assert_eq!(s.track.title.as_str(), "Mapped");
    assert_eq!(s.track.artist.as_str(), "Library Artist");
    assert_eq!(
        s.track.album.as_ref().map(|a| a.as_str()),
        Some("Library Album")
    );
    assert_eq!(s.track.duration_ms, Some(180_000));
    assert!(s.artwork.is_some());
    let u = &page.songs[1];
    assert!(!u.is_playable());
    assert!(matches!(u.track.identity, TrackIdentity::LibraryUpload(_)));
    assert_eq!(
        u.track.library_id.as_ref().map(|l| l.as_str()),
        Some("i.upload")
    );
    assert_eq!(page.songs[2].in_favorites, Some(false));
    let m = &page.songs[3];
    assert_eq!(m.in_favorites, None);
    assert_eq!(m.track.album, None);
    assert_eq!(m.track.duration_ms, None);
    assert_eq!(m.artwork, None);
    let h = &page.songs[4];
    assert_eq!(h.track.title.as_str(), "Title");
    assert_eq!(h.track.artist.as_str(), "Artist");
    // The mapping is never inferred from text or other fields: only playParams.catalogId maps.
    assert!(!page.songs[1].is_playable());
    // Same-route next with an older or repeated offset is dropped.
    for (offset, next) in [
        (25, "/v1/me/library/songs?offset=25"),
        (25, "/v1/me/library/songs?offset=10"),
        (0, "/v1/me/library/songs?offset=0"),
        (0, "/v1/me/library/albums?offset=25"),
        (0, "/v1/me/library/songs?offset=25&offset=30"),
        (0, "/v1/me/library/songs?offset=25&include=songs"),
        (0, "/v1/me/library/songs?limit=25"),
        (0, "/v1/me/library/songs?offset=25#x"),
        (0, "/v1/me/library/songs?offset=1000000001"),
        (
            0,
            "https://api.music.apple.com/v1/me/library/songs?offset=25",
        ),
        (0, "/v1/catalog/us/library/songs?offset=25"),
    ] {
        let page = parse_library_songs(
            &browse_page(vec![mapped.clone()], Some(next)),
            25,
            offset,
            None,
        )
        .expect("page survives");
        assert_eq!(page.next_offset, None, "{next} at {offset}");
        assert_eq!(page.songs.len(), 1);
    }
    let later = parse_library_songs(
        &browse_page(
            vec![mapped.clone()],
            Some("/v1/me/library/songs?l=en-US&limit=25&offset=30"),
        ),
        25,
        25,
        None,
    )
    .expect("parses");
    assert_eq!(later.next_offset, Some(30));
}

#[test]
fn library_playlists_parse_optional_flags_and_missing_fields() {
    let full = library_playlist_item("p.full", "Full Playlist", true);
    let minimal = library_playlist_item("p.min", "Minimal", false);
    let mut bad_flag = library_playlist_item("p.bad", "Bad Flag", false);
    bad_flag["attributes"]["canEdit"] = json!("yes");
    let mut bad_count = library_playlist_item("p.count", "Bad Count", false);
    bad_count["attributes"]["trackCount"] = json!(-1);
    let fixture = browse_page(
        vec![
            full,
            minimal,
            bad_flag,
            bad_count,
            json!({"id": "p.other", "type": "playlists", "attributes": {"name": "Catalog"}}),
            json!({"id": "p.notype"}),
            json!("junk"),
        ],
        Some("/v1/me/library/playlists?offset=25"),
    );
    let page = parse_library_playlists(&fixture, 25, 0, None).expect("parses");
    assert_eq!(page.playlists.len(), 2);
    assert_eq!((page.unsupported, page.malformed), (1, 4));
    assert_eq!(page.next_offset, Some(25));
    let p = &page.playlists[0];
    assert_eq!(p.library_id.as_str(), "p.full");
    assert_eq!(p.title.as_str(), "Full Playlist");
    assert_eq!(p.curator.as_ref().map(|c| c.as_str()), Some("Curator"));
    assert_eq!(p.can_edit, Some(true));
    assert_eq!(p.has_catalog, Some(false));
    assert_eq!(p.is_public, Some(true));
    assert_eq!(p.track_count, Some(42));
    assert_eq!(
        p.date_added.as_ref().map(|d| d.as_str()),
        Some("2026-12-01T10:00:00Z")
    );
    assert!(p.artwork.is_some());
    let m = &page.playlists[1];
    assert_eq!(m.title.as_str(), "Minimal");
    assert_eq!(
        (m.curator.is_none(), m.can_edit, m.has_catalog, m.is_public),
        (true, None, None, None)
    );
    assert_eq!(
        (m.date_added.is_none(), m.artwork.is_none(), m.track_count),
        (true, true, None)
    );
    let empty = parse_library_playlists(&browse_page(vec![], None), 25, 0, None).expect("parses");
    assert!(empty.playlists.is_empty() && empty.next_offset.is_none());
    assert_eq!(
        parse_library_playlists(&browse_page(vec![], None), 25, 0, None)
            .expect("parses")
            .malformed,
        0
    );
    let too_many: Vec<Value> = (0..=MAX_ITEMS)
        .map(|i| library_playlist_item(&format!("p.{i}"), "P", false))
        .collect();
    assert_eq!(
        parse_library_playlists(&browse_page(too_many, None), 25, 0, None),
        Err(AppleJsonError::TooManyItems)
    );
}

#[test]
fn library_albums_parse_cards_and_validate_their_next_route() {
    let mut full = library_album_item("l.full", "Full Album");
    full["attributes"]["artwork"] = json!({"url": ART});
    let mut minimal = json!({
        "id": "l.min", "type": "library-albums", "attributes": {"name": "Minimal Album"}
    });
    minimal["attributes"]["name"] = json!("Minimal Album");
    let mut bad_count = library_album_item("l.badcount", "Bad Count");
    bad_count["attributes"]["trackCount"] = json!("many");
    let fixture = browse_page(
        vec![
            full,
            minimal,
            library_album_item("l.two", "Second Album"),
            bad_count,
            json!({"id": "l.notid", "type": "library-albums", "attributes": {"artistName": "No Name"}}),
            json!({"id": "i.song", "type": "library-songs", "attributes": {"name": "Song"}}),
            json!({"id": "l.notype", "attributes": {"name": "No Type"}}),
            json!("junk"),
        ],
        Some("/v1/me/library/albums?offset=25&limit=25"),
    );
    let page = parse_library_albums(&fixture, 25, 0, None).expect("parses");
    assert_eq!(
        page.albums.len(),
        4,
        "a malformed optional count never discards a named album"
    );
    assert_eq!((page.unsupported, page.malformed), (1, 3));
    assert_eq!(page.albums[3].library_id.as_str(), "l.badcount");
    assert_eq!(page.albums[3].track_count, None);
    assert_eq!(page.next_offset, Some(25));
    let full = &page.albums[0];
    assert_eq!(full.library_id.as_str(), "l.full");
    assert_eq!(full.title.as_str(), "Full Album");
    assert_eq!(
        full.artist.as_ref().map(|artist| artist.as_str()),
        Some("Library Album Artist")
    );
    assert_eq!(full.track_count, Some(9));
    assert!(full.artwork.is_some());
    let minimal = &page.albums[1];
    assert_eq!(minimal.title.as_str(), "Minimal Album");
    assert_eq!(
        (minimal.artist.is_none(), minimal.track_count),
        (true, None)
    );
    assert_eq!(
        parse_library_albums(&browse_page(vec![], None), 25, 0, None)
            .expect("empty")
            .albums
            .len(),
        0
    );
    for next in [
        "/v1/me/library/albums?offset=25",
        "/v1/me/library/artists?offset=25",
        "/v1/me/library/albums?offset=10",
        "/v1/me/library/albums?offset=25#x",
    ] {
        let dropped = parse_library_albums(
            &browse_page(vec![library_album_item("l.one", "One")], Some(next)),
            25,
            25,
            None,
        )
        .expect("page survives");
        assert_eq!(dropped.next_offset, None, "{next}");
        assert_eq!(dropped.albums.len(), 1);
    }
    let later = parse_library_albums(
        &browse_page(
            vec![library_album_item("l.one", "One")],
            Some("/v1/me/library/albums?limit=25&offset=50&l=en-US"),
        ),
        25,
        25,
        None,
    )
    .expect("parses");
    assert_eq!(later.next_offset, Some(50));
    let too_many: Vec<Value> = (0..=MAX_ITEMS)
        .map(|i| library_album_item(&format!("l.{i}"), "Album"))
        .collect();
    assert_eq!(
        parse_library_albums(&browse_page(too_many, None), 25, 0, None),
        Err(AppleJsonError::TooManyItems)
    );
}

#[test]
fn library_artists_and_artist_albums_parse_typed_cards_and_clean_text() {
    let favorites = library_artist_item("r.one", "First Artist", Some(true));
    let unfavorited = library_artist_item("r.two", "Second Artist", Some(false));
    let minimal = library_artist_item("r.three", "Third Artist", None);
    let mut bad_flag = library_artist_item("r.bad", "Bad Flag", None);
    bad_flag["attributes"]["inFavorites"] = json!("yes");
    let mut no_name = library_artist_item("r.noname", "x", None);
    no_name["attributes"]
        .as_object_mut()
        .expect("attrs")
        .remove("name");
    let mut hostile = library_artist_item("r.hostile", "Ti\u{202e}tle\u{0}", None);
    hostile["attributes"]["inFavorites"] = json!(true);
    let fixture = browse_page(
        vec![
            favorites,
            unfavorited,
            minimal,
            hostile,
            bad_flag,
            no_name,
            json!({"id": "r.bad/id", "type": "library-artists", "attributes": {"name": "Bad Id"}}),
            json!({"id": "l.album", "type": "library-albums", "attributes": {"name": "Album"}}),
            json!({"id": "r.notype", "attributes": {"name": "No Type"}}),
            json!("junk"),
        ],
        Some("/v1/me/library/artists?offset=25"),
    );
    let page = parse_library_artists(&fixture, 25, 0, None).expect("parses");
    assert_eq!(
        page.artists.len(),
        5,
        "a malformed optional favorite flag keeps the named artist"
    );
    assert_eq!((page.unsupported, page.malformed), (1, 4));
    assert_eq!(page.artists[4].library_id.as_str(), "r.bad");
    assert_eq!(page.artists[4].in_favorites, None);
    assert_eq!(page.next_offset, Some(25));
    assert_eq!(page.artists[0].library_id.as_str(), "r.one");
    assert_eq!(page.artists[0].name.as_str(), "First Artist");
    assert_eq!(page.artists[0].in_favorites, Some(true));
    assert_eq!(page.artists[1].in_favorites, Some(false));
    assert_eq!(page.artists[2].in_favorites, None);
    assert_eq!(page.artists[3].name.as_str(), "Title");
    assert_eq!(
        parse_library_artists(&browse_page(vec![], None), 25, 0, None)
            .expect("empty")
            .artists
            .len(),
        0
    );
    for next in [
        "/v1/me/library/artists?offset=25",
        "/v1/me/library/albums?offset=25",
        "/v1/me/library/artists?offset=10",
    ] {
        let dropped = parse_library_artists(
            &browse_page(vec![library_artist_item("r.one", "One", None)], Some(next)),
            25,
            25,
            None,
        )
        .expect("page survives");
        assert_eq!(dropped.next_offset, None, "{next}");
        assert_eq!(dropped.artists.len(), 1);
    }
    let too_many: Vec<Value> = (0..=MAX_ITEMS)
        .map(|i| library_artist_item(&format!("r.{i}"), "Artist", None))
        .collect();
    // Library artists echo include=catalog in their next link: the link still pages when the echoed fixed filter
    // agrees, and a wrong or foreign include still drops only the cursor.
    for next in [
        "/v1/me/library/artists?include=catalog&offset=25&limit=25",
        "/v1/me/library/artists?offset=25&limit=25&include=catalog",
        "/v1/me/library/artists?include=%63atalog&offset=25&limit=25",
    ] {
        let page = parse_library_artists(
            &browse_page(vec![library_artist_item("r.one", "One", None)], Some(next)),
            25,
            0,
            None,
        )
        .expect("page survives");
        assert_eq!(page.next_offset, Some(25), "{next}");
    }
    for next in [
        "/v1/me/library/artists?include=editorialArtwork&offset=25&limit=25",
        "/v1/me/library/artists?include=catalog,catalog&offset=25&limit=25",
        "/v1/me/library/artists?include=catalog&limit=10&offset=25",
        "/v1/me/library/artists?include=catalog&include=catalog&offset=25",
    ] {
        let page = parse_library_artists(
            &browse_page(vec![library_artist_item("r.one", "One", None)], Some(next)),
            25,
            0,
            None,
        )
        .expect("page survives");
        assert_eq!(page.next_offset, None, "{next}");
    }
    // No other library read sends include=catalog, so an echoed include is not a valid next link for them.
    let songs = parse_library_songs(
        &browse_page(
            vec![],
            Some("/v1/me/library/songs?include=catalog&offset=25&limit=25"),
        ),
        25,
        0,
        None,
    )
    .expect("page survives");
    assert_eq!(songs.next_offset, None);
    assert_eq!(
        parse_library_artists(&browse_page(too_many, None), 25, 0, None),
        Err(AppleJsonError::TooManyItems)
    );

    // The artist albums relationship returns library album cards and only follows a next link for the same artist.
    let albums = parse_library_artist_albums(
        &browse_page(
            vec![
                library_album_item("l.one", "Artist Album"),
                json!({"id": "p.other", "type": "library-playlists", "attributes": {"name": "Other"}}),
                json!({"id": "l.bad", "type": "library-albums", "attributes": {"name": ""}}),
            ],
            Some("/v1/me/library/artists/r.one/albums?offset=25&limit=25"),
        ),
        "r.one",
        25,
        0,
        None,
    )
    .expect("parses");
    assert_eq!(albums.albums.len(), 1);
    assert_eq!(albums.albums[0].library_id.as_str(), "l.one");
    assert_eq!((albums.unsupported, albums.malformed), (1, 1));
    assert_eq!(albums.next_offset, Some(25));
    for next in [
        "/v1/me/library/artists/r.two/albums?offset=25",
        "/v1/me/library/artists/r.one/albums?offset=10",
        "/v1/me/library/artists/r.one/albums?offset=25&include=tracks",
    ] {
        let dropped = parse_library_artist_albums(
            &browse_page(vec![library_album_item("l.one", "Album")], Some(next)),
            "r.one",
            25,
            25,
            None,
        )
        .expect("page survives");
        assert_eq!(dropped.next_offset, None, "{next}");
    }
}

#[test]
fn track_pages_preserve_order_duplicates_and_validate_each_route() {
    let items = vec![
        song("1001", "First"),
        song("1001", "First Again"),
        lib_song_item("i.abc", "Mapped", Some("2002")),
        json!({"id": "songs", "type": "songs", "attributes": {"name": "No Params", "artistName": "A"}}),
        json!({"id": "v", "type": "music-videos", "attributes": {"name": "Video"}}),
        json!("junk"),
    ];
    type Parser =
        fn(&Value, &str, &str, u8, u32, Option<&str>) -> Result<TrackPage, AppleJsonError>;
    let parsers: Vec<(&str, Parser, &str, &str, &str, &str)> = vec![
        (
            "library playlist",
            |v, _sf, id, limit, off, lang| parse_library_playlist_tracks(v, id, limit, off, lang),
            "/v1/me/library/playlists/p.1/tracks",
            "/v1/me/library/playlists/p.2/tracks",
            "",
            "p.1",
        ),
        (
            "library album",
            |v, _sf, id, limit, off, lang| parse_library_album_tracks(v, id, limit, off, lang),
            "/v1/me/library/albums/l.1/tracks",
            "/v1/me/library/albums/l.2/tracks",
            "",
            "l.1",
        ),
        (
            "catalog playlist",
            |v, sf, id, limit, off, lang| {
                parse_catalog_playlist_tracks(v, sf, id, limit, off, lang)
            },
            "/v1/catalog/us/playlists/pl.1/tracks",
            "/v1/catalog/gb/playlists/pl.1/tracks",
            "us",
            "pl.1",
        ),
        (
            "catalog album",
            |v, sf, id, limit, off, lang| parse_catalog_album_tracks(v, sf, id, limit, off, lang),
            "/v1/catalog/us/albums/alb.1/tracks",
            "/v1/catalog/gb/albums/alb.1/tracks",
            "us",
            "alb.1",
        ),
    ];
    for (name, parse, route, other_route, storefront, id) in parsers {
        let next = format!("{route}?offset=25&limit=25");
        let page = parse(
            &browse_page(items.clone(), Some(&next)),
            storefront,
            id,
            25,
            0,
            None,
        )
        .expect("parses");
        assert_eq!(page.tracks.len(), 3, "{name}");
        assert_eq!(
            (page.unplayable, page.unsupported, page.malformed),
            (1, 1, 1),
            "{name}"
        );
        assert_eq!(page.next_offset, Some(25), "{name}");
        assert!(
            matches!(&page.tracks[0], BrowseTrack::Catalog(s) if s.track.title.as_str() == "First"),
            "{name}"
        );
        assert!(
            matches!(&page.tracks[1], BrowseTrack::Catalog(s) if s.track.title.as_str() == "First Again"),
            "{name}: duplicate kept"
        );
        assert!(
            matches!(&page.tracks[2], BrowseTrack::Library(s) if s.is_playable()),
            "{name}"
        );
        let wrong = format!("{other_route}?offset=25");
        let wrong_page = parse(
            &browse_page(items.clone(), Some(&wrong)),
            storefront,
            id,
            25,
            0,
            None,
        )
        .expect("parses");
        assert_eq!(wrong_page.next_offset, None, "{name}: wrong route");
        assert_eq!(wrong_page.tracks.len(), 3, "{name}");
        let repeated = parse(
            &browse_page(items.clone(), Some(&next)),
            storefront,
            id,
            25,
            25,
            None,
        )
        .expect("parses");
        assert_eq!(repeated.next_offset, None, "{name}: repeated offset");
        let empty = parse(&browse_page(vec![], None), storefront, id, 25, 0, None).expect("parses");
        assert!(
            empty.tracks.is_empty() && empty.next_offset.is_none(),
            "{name}: empty"
        );
        let too_many: Vec<Value> = (0..=MAX_ITEMS).map(|_| song("1", "A")).collect();
        assert_eq!(
            parse(&browse_page(too_many, None), storefront, id, 25, 0, None),
            Err(AppleJsonError::TooManyItems),
            "{name}: bound"
        );
        assert_eq!(
            parse(&json!({"data": "x"}), storefront, id, 25, 0, None),
            Err(AppleJsonError::WrongShape),
            "{name}: malformed root"
        );
    }
}

#[test]
fn genres_and_charts_parse_with_their_own_limits_and_routes() {
    let genres = browse_page(
        vec![
            json!({"id": "14", "type": "genres", "attributes": {"name": "Pop"}}),
            json!({"id": "34", "type": "genres", "attributes": {"name": "Music"}}),
            json!({"id": "other", "type": "something-else"}),
            json!({"id": "a/b", "type": "genres", "attributes": {"name": "Bad Id"}}),
            json!({"id": "no-name", "type": "genres", "attributes": {}}),
            json!("junk"),
        ],
        Some("/v1/catalog/us/genres?offset=20&limit=20"),
    );
    let page = parse_genres(&genres, "us", 20, 0, None).expect("parses");
    assert_eq!(page.genres.len(), 2);
    assert_eq!((page.unsupported, page.malformed), (1, 3));
    assert_eq!(page.genres[0].id.as_str(), "14");
    assert_eq!(page.genres[0].name.as_str(), "Pop");
    assert_eq!(page.next_offset, Some(20));
    assert_eq!(
        parse_genres(
            &browse_page(
                vec![json!({"id": "14", "type": "genres", "attributes": {"name": "Pop"}})],
                Some("/v1/catalog/gb/genres?offset=20")
            ),
            "us",
            20,
            0,
            None
        )
        .expect("parses")
        .next_offset,
        None
    );
    let empty_genres = parse_genres(&json!({"data": []}), "us", 20, 0, None).expect("parses");
    assert!(empty_genres.genres.is_empty());
    let too_many_genres: Vec<Value> = (0..=MAX_ITEMS)
        .map(|i| json!({"id": i.to_string(), "type": "genres", "attributes": {"name": "G"}}))
        .collect();
    assert_eq!(
        parse_genres(&browse_page(too_many_genres, None), "us", 20, 0, None),
        Err(AppleJsonError::TooManyItems)
    );

    let next = "/v1/catalog/us/charts?types=songs&chart=most-played&genre=14&limit=200&offset=200";
    let charts = json!({
        "results": {
            "songs": [{
                "chart": "most-played",
                "data": [song("1", "One"), song("2", "Two"), {"id": "v", "type": "music-videos"}],
                "next": next
            }]
        }
    });
    let page = parse_charts(&charts, "us", Some("14"), 200, 0, None).expect("parses");
    assert_eq!(page.tracks.len(), 2);
    assert_eq!(
        (page.unplayable, page.unsupported, page.malformed),
        (0, 1, 0)
    );
    assert_eq!(page.next_offset, Some(200));
    // Other charts in the same result list are skipped; two candidate next links are ambiguous and dropped.
    let mixed = json!({
        "results": {
            "songs": [
                {"chart": "most-played", "data": [song("1", "One")], "next": next},
                {"chart": "top-releases", "data": [song("2", "Two")]},
                {"chart": "most-played", "data": [song("3", "Three")], "next": "/v1/catalog/us/charts?offset=400"}
            ]
        }
    });
    let page = parse_charts(&mixed, "us", Some("14"), 200, 0, None).expect("parses");
    assert_eq!(page.tracks.len(), 2);
    assert_eq!(page.next_offset, None, "ambiguous next dropped");
    for bad_next in [
        "/v1/catalog/gb/charts?offset=10",
        "/v1/catalog/us/charts?offset=10&include=songs",
        "/v1/catalog/us/charts?offset=0",
        "/v1/catalog/us/charts?offset=10&offset=20",
        "/v1/me/history/heavy-rotation?offset=10",
    ] {
        let one = json!({"results": {"songs": [{"chart": "most-played", "data": [song("1", "One")], "next": bad_next}]}});
        assert_eq!(
            parse_charts(&one, "us", Some("14"), 200, 0, None)
                .expect("page survives")
                .next_offset,
            None,
            "{bad_next}"
        );
    }
    let repeated = json!({"results": {"songs": [{"chart": "most-played", "data": [song("1", "One")], "next": "/v1/catalog/us/charts?offset=200"}]}});
    assert_eq!(
        parse_charts(&repeated, "us", Some("14"), 200, 200, None)
            .expect("parses")
            .next_offset,
        None
    );
    let empty =
        parse_charts(&json!({"results": {"songs": []}}), "us", None, 10, 0, None).expect("parses");
    assert!(empty.tracks.is_empty() && empty.next_offset.is_none());
    // The chart page allows 200 songs, unlike the 100 item mixed pages.
    let songs_100: Vec<Value> = (0..100)
        .map(|i| song(&format!("{}", 1000 + i), "S"))
        .collect();
    let page_100 = json!({"results": {"songs": [{"chart": "most-played", "data": songs_100}]}});
    assert_eq!(
        parse_charts(&page_100, "us", None, 200, 0, None)
            .expect("parses")
            .tracks
            .len(),
        100
    );
    let songs_200: Vec<Value> = (0..200)
        .map(|i| song(&format!("{}", 1000 + i), "S"))
        .collect();
    let page_200 = json!({"results": {"songs": [{"chart": "most-played", "data": songs_200}]}});
    assert_eq!(
        parse_charts(&page_200, "us", None, 200, 0, None)
            .expect("parses")
            .tracks
            .len(),
        200
    );
    let songs_201: Vec<Value> = (0..201)
        .map(|i| song(&format!("{}", 1000 + i), "S"))
        .collect();
    let page_201 = json!({"results": {"songs": [{"chart": "most-played", "data": songs_201}]}});
    assert_eq!(
        parse_charts(&page_201, "us", None, 200, 0, None),
        Err(AppleJsonError::TooManyItems)
    );
    assert_eq!(
        parse_charts(&json!([]), "us", None, 10, 0, None),
        Err(AppleJsonError::NotAnObject)
    );
    for bad in [
        json!({}),
        json!({"results": []}),
        json!({"results": {"songs": {}}}),
        json!({"data": []}),
    ] {
        assert_eq!(
            parse_charts(&bad, "us", None, 10, 0, None),
            Err(AppleJsonError::WrongShape),
            "{bad}"
        );
    }
}

#[test]
fn heavy_rotation_and_recently_added_parse_mixed_pages() {
    let items = vec![
        catalog_album_item("alb.1", "Heavy Album"),
        song("1001", "Heavy Song"),
        lib_song_item("i.upload", "Recent Upload", None),
        lib_song_item("i.mapped", "Recent Mapped", Some("2002")),
        catalog_playlist_item("pl.1", "Recent Playlist"),
        library_playlist_item("p.1", "Library Playlist", false),
    ];
    for (name, parse, route) in [
        (
            "heavy rotation",
            parse_heavy_rotation
                as fn(&Value, u8, u32, Option<&str>) -> Result<BrowsePage, AppleJsonError>,
            "/v1/me/history/heavy-rotation",
        ),
        (
            "recently added",
            parse_recently_added
                as fn(&Value, u8, u32, Option<&str>) -> Result<BrowsePage, AppleJsonError>,
            "/v1/me/library/recently-added",
        ),
    ] {
        let next = format!("{route}?offset=25");
        let page = parse(&browse_page(items.clone(), Some(&next)), 25, 0, None).expect("parses");
        assert_eq!(page.items.len(), 6, "{name}");
        assert_eq!(page.next_offset, Some(25), "{name}");
        assert!(matches!(&page.items[2], BrowseItem::LibrarySong(s) if !s.is_playable()));
        assert_eq!(
            parse(&browse_page(items.clone(), Some(&next)), 25, 25, None)
                .expect("parses")
                .next_offset,
            None,
            "{name}: repeated"
        );
        assert_eq!(
            parse(
                &browse_page(items.clone(), Some("/v1/me/library/songs?offset=25")),
                25,
                0,
                None
            )
            .expect("parses")
            .next_offset,
            None,
            "{name}: other route"
        );
        let empty = parse(&json!({"data": []}), 25, 0, None).expect("parses");
        assert!(
            empty.items.is_empty() && empty.next_offset.is_none(),
            "{name}: empty"
        );
    }
    // Unsupported item types never become items.
    let unknown = parse_heavy_rotation(
        &browse_page(
            vec![json!({"id": "x", "type": "stations", "attributes": {"name": "Radio"}})],
            None,
        ),
        8,
        0,
        None,
    )
    .expect("parses");
    assert!(unknown.items.is_empty());
    assert_eq!(unknown.unsupported, 1);
}

#[test]
fn browse_pages_are_bounded_clean_text_and_drop_bad_optionals_per_item() {
    // 101 items is over the mix cap, 100 is accepted.
    let many = |n: usize| {
        (0..n)
            .map(|i| catalog_album_item(&format!("alb.{}", 1000 + i), "Album"))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        parse_recent_played(&browse_page(many(100), None), 10, 0, None)
            .expect("parses")
            .items
            .len(),
        100
    );
    assert_eq!(
        parse_recent_played(&browse_page(many(101), None), 10, 0, None),
        Err(AppleJsonError::TooManyItems)
    );
    // Hostile text in a title is cleaned; oversized text rejects only that item.
    let mut hostile_album = catalog_album_item("alb.hostile", "Ti\u{202e}tle\u{0}");
    hostile_album["attributes"]["artistName"] = json!("Ar\u{7}tist\u{2028}");
    let mut long_title = catalog_album_item("alb.long", "ok");
    long_title["attributes"]["name"] = json!("x".repeat(MAX_TEXT_INPUT_BYTES + 1));
    let mut bad_art = catalog_album_item("alb.badart", "Bad Art");
    bad_art["attributes"]["artwork"] = json!({"url": "https://evil.example/a.jpg"});
    let mut null_opt = catalog_album_item("alb.null", "Null Options");
    null_opt["attributes"]["artistName"] = Value::Null;
    null_opt["attributes"]["trackCount"] = Value::Null;
    null_opt["attributes"]["artwork"] = Value::Null;
    let mut wrong_opt = catalog_album_item("alb.badopt", "Bad Option");
    wrong_opt["attributes"]["trackCount"] = json!("12");
    let fixture = browse_page(
        vec![
            hostile_album,
            long_title,
            bad_art,
            null_opt,
            wrong_opt,
            json!({"id": "alb.badtype", "type": "albums", "attributes": []}),
            json!({"type": "albums", "attributes": {"name": "No Id"}}),
            json!({"id": "alb.extra", "type": "albums", "extra": 1, "attributes": {"name": "Extra", "unknown": {"a": [1, 2]}}}),
            json!(7),
            json!(null),
        ],
        None,
    );
    let page = parse_recent_played(&fixture, 10, 0, None).expect("parses");
    assert_eq!(page.items.len(), 4);
    assert_eq!(page.malformed, 6);
    assert_eq!(page.unsupported, 0);
    match &page.items[0] {
        BrowseItem::Album(a) => {
            assert_eq!(a.title.as_str(), "Title");
            assert_eq!(a.artist.as_ref().map(|t| t.as_str()), Some("Artist"));
        }
        other => panic!("{other:?}"),
    }
    match &page.items[1] {
        BrowseItem::Album(a) => assert_eq!(a.artwork, None, "invalid art is dropped, not the item"),
        other => panic!("{other:?}"),
    }
    match &page.items[2] {
        BrowseItem::Album(a) => assert_eq!(
            (a.artist.is_none(), a.track_count, a.artwork.is_none()),
            (true, None, true)
        ),
        other => panic!("{other:?}"),
    }
    assert!(matches!(&page.items[3], BrowseItem::Album(a) if a.title.as_str() == "Extra"));
    // Wrong roots are refused, not guessed.
    for value in [json!([]), json!("x"), json!(null), json!(3)] {
        assert_eq!(
            parse_recent_played(&value, 10, 0, None),
            Err(AppleJsonError::NotAnObject),
            "{value}"
        );
    }
    assert_eq!(
        parse_library_songs(&json!({}), 25, 0, None),
        Err(AppleJsonError::WrongShape)
    );
    assert_eq!(
        parse_library_playlists(&json!({"data": null}), 25, 0, None),
        Err(AppleJsonError::WrongShape)
    );
    assert_eq!(
        parse_recommendations(&json!({"data": {}}), 2, 0, None),
        Err(AppleJsonError::WrongShape)
    );
}

#[test]
fn browse_next_cursors_validate_echoed_filters_and_the_offset_boundary() {
    // Recently Played: the fixed types filter must match when echoed; omitted or re-encoded matching values are fine.
    let albums = || browse_page(vec![catalog_album_item("alb.1", "Album")], None);
    for (next, expected) in [
        (
            "/v1/me/recent/played?types=albums,library-albums,playlists,library-playlists&offset=10&limit=10",
            Some(10),
        ),
        (
            "/v1/me/recent/played?types=albums%2Clibrary-albums%2Cplaylists%2Clibrary-playlists&offset=10",
            Some(10),
        ),
        (
            "/v1/me/recent/played?types=playlists,albums,library-playlists,library-albums&offset=10",
            Some(10),
        ),
        ("/v1/me/recent/played?offset=10", Some(10)),
        ("/v1/me/recent/played?offset=10&limit=10", Some(10)),
        ("/v1/me/recent/played?offset=10&l=en-US", Some(10)),
        ("/v1/me/recent/played?types=stations&offset=10", None),
        (
            "/v1/me/recent/played?types=albums,library-albums,playlists,library-playlists,stations&offset=10",
            None,
        ),
        (
            "/v1/me/recent/played?types=albums,library-albums&offset=10",
            None,
        ),
        (
            "/v1/me/recent/played?types=songs,library-songs&offset=10",
            None,
        ),
        (
            "/v1/me/recent/played?types=albums,library-albums,playlists,library-playlists&offset=10&limit=25",
            None,
        ),
        (
            "/v1/me/recent/played?types=albums,library-albums,playlists,library-playlists&offset=10&l=not_a_tag",
            None,
        ),
    ] {
        let page = parse_recent_played(
            &browse_page(
                albums()["data"].as_array().expect("data").clone(),
                Some(next),
            ),
            10,
            0,
            None,
        )
        .expect("page survives");
        assert_eq!(page.next_offset, expected, "{next}");
        assert_eq!(page.items.len(), 1, "{next}");
    }

    // Recent tracks: its own fixed types filter and the requested limit.
    for (next, expected) in [
        (
            "/v1/me/recent/played/tracks?types=songs,library-songs&offset=10&limit=25",
            Some(10),
        ),
        (
            "/v1/me/recent/played/tracks?types=library-songs%2Csongs&offset=10",
            Some(10),
        ),
        ("/v1/me/recent/played/tracks?offset=10", Some(10)),
        ("/v1/me/recent/played/tracks?types=albums&offset=10", None),
        ("/v1/me/recent/played/tracks?types=songs&offset=10", None),
        (
            "/v1/me/recent/played/tracks?types=songs,library-songs&offset=10&limit=10",
            None,
        ),
    ] {
        let page = parse_recent_tracks(&browse_page(vec![song("1", "A")], Some(next)), 25, 0, None)
            .expect("page survives");
        assert_eq!(page.next_offset, expected, "{next}");
    }

    // Charts: fixed types and chart name plus the optional requested genre, and the limit.
    let chart_with = |next: &str| {
        json!({"results": {"songs": [{
            "chart": "most-played",
            "data": [song("1", "One")],
            "next": next
        }]}})
    };
    for (next, expected) in [
        (
            "/v1/catalog/us/charts?types=songs&chart=most-played&genre=14&limit=200&offset=200",
            Some(200),
        ),
        (
            "/v1/catalog/us/charts?types=songs&chart=most-played&genre=%31%34&limit=200&offset=200",
            Some(200),
        ),
        (
            "/v1/catalog/us/charts?types=songs&chart=most-played&limit=200&offset=200",
            Some(200),
        ),
        ("/v1/catalog/us/charts?offset=200", Some(200)),
        (
            "/v1/catalog/us/charts?types=songs&chart=most-played&genre=34&limit=200&offset=200",
            None,
        ),
        (
            "/v1/catalog/us/charts?types=songs&chart=top-releases&genre=14&limit=200&offset=200",
            None,
        ),
        (
            "/v1/catalog/us/charts?types=albums&chart=most-played&genre=14&limit=200&offset=200",
            None,
        ),
        (
            "/v1/catalog/us/charts?types=songs&chart=most-played&genre=14&limit=25&offset=200",
            None,
        ),
        (
            "/v1/catalog/us/charts?types=songs&chart=most-played&genre=14&offset=200",
            Some(200),
        ),
    ] {
        let page =
            parse_charts(&chart_with(next), "us", Some("14"), 200, 0, None).expect("page survives");
        assert_eq!(page.next_offset, expected, "{next}");
        assert_eq!(page.tracks.len(), 1, "{next}");
    }
    // No genre requested: a next link that adds one is a different collection; omitting it is fine.
    assert_eq!(
        parse_charts(
            &chart_with("/v1/catalog/us/charts?types=songs&chart=most-played&genre=14&offset=200"),
            "us",
            None,
            200,
            0,
            None
        )
        .expect("page survives")
        .next_offset,
        None
    );
    assert_eq!(
        parse_charts(
            &chart_with("/v1/catalog/us/charts?types=songs&chart=most-played&offset=200"),
            "us",
            None,
            200,
            0,
            None
        )
        .expect("page survives")
        .next_offset,
        Some(200)
    );

    // Requested language: an echoed language must match when present, and may be omitted; different case is fine.
    let mapped_song = || lib_song_item("i.abc", "Mapped", Some("2002"));
    for (language, next, expected) in [
        (
            Some("pt-BR"),
            "/v1/me/library/songs?l=pt-BR&limit=25&offset=25",
            Some(25),
        ),
        (
            Some("pt-BR"),
            "/v1/me/library/songs?l=pt-br&limit=25&offset=25",
            Some(25),
        ),
        (
            Some("pt-BR"),
            "/v1/me/library/songs?limit=25&offset=25",
            Some(25),
        ),
        (
            Some("pt-BR"),
            "/v1/me/library/songs?l=en-US&limit=25&offset=25",
            None,
        ),
        (
            None,
            "/v1/me/library/songs?l=en-US&limit=25&offset=25",
            Some(25),
        ),
        (
            None,
            "/v1/me/library/songs?l=not_a_tag&limit=25&offset=25",
            None,
        ),
        (None, "/v1/me/library/songs?limit=25&offset=25", Some(25)),
        (None, "/v1/me/library/songs?limit=50&offset=25", None),
        (
            None,
            "/v1/me/library/songs?limit=25&offset=25&limit=25",
            None,
        ),
    ] {
        let page = parse_library_songs(
            &browse_page(vec![mapped_song()], Some(next)),
            25,
            0,
            language,
        )
        .expect("page survives");
        assert_eq!(page.next_offset, expected, "{language:?} {next}");
        assert_eq!(page.songs.len(), 1, "{next}");
    }

    // The nested recommendation contents cursor gets the same language and sanity checks, with no host limit.
    let rec_group = |contents_next: &str| {
        json!({"data": [{
            "id": "rec.1",
            "type": "personal-recommendation",
            "attributes": {"title": {"stringForDisplay": "Made for You"}},
            "relationships": {"contents": {"next": contents_next, "data": [catalog_playlist_item("pl.1", "Mix")]}}
        }]})
    };
    for (language, contents_next, expected) in [
        (
            Some("pt-BR"),
            "/v1/me/recommendations/rec.1/contents?offset=10&limit=5&l=pt-br",
            Some(10),
        ),
        (
            Some("pt-BR"),
            "/v1/me/recommendations/rec.1/contents?offset=10&limit=5&l=en-US",
            None,
        ),
        (
            Some("pt-BR"),
            "/v1/me/recommendations/rec.1/contents?offset=10&limit=0",
            None,
        ),
    ] {
        let page = parse_recommendations(&rec_group(contents_next), 2, 0, language)
            .expect("page survives");
        assert_eq!(page.groups.len(), 1);
        assert_eq!(
            page.groups[0].contents_next_offset, expected,
            "{contents_next}"
        );
    }

    // Offset upper boundary: 1,000,000,000 is inclusive in both request and cursor; one more is dropped.
    for (next, current, expected) in [
        (
            "/v1/me/library/songs?offset=1000000000",
            0,
            Some(1_000_000_000),
        ),
        (
            "/v1/me/library/songs?offset=1000000000&limit=25",
            25,
            Some(1_000_000_000),
        ),
        (
            "/v1/me/library/songs?offset=999999999",
            0,
            Some(999_999_999),
        ),
        ("/v1/me/library/songs?offset=1000000001", 0, None),
        (
            "/v1/me/library/songs?offset=1000000000",
            1_000_000_000,
            None,
        ),
        ("/v1/me/library/songs?offset=99999999999999999999", 0, None),
    ] {
        let page = parse_library_songs(
            &browse_page(vec![mapped_song()], Some(next)),
            25,
            current,
            None,
        )
        .expect("page survives");
        assert_eq!(page.next_offset, expected, "{next} at {current}");
        assert_eq!(page.songs.len(), 1, "{next}");
    }
}

// ---------- artist references and the artist page ----------

fn with_artist(id: &str, artist: Value) -> Value {
    let mut item = song(id, "Name");
    item["relationships"] = json!({"artists": {"href": "x", "data": [artist]}});
    item
}

#[test]
fn a_song_names_its_first_artist_when_the_response_has_the_relationship() {
    let list = only(vec![
        with_artist(
            "1",
            json!({"id": "5765", "type": "artists", "href": "/v1/catalog/us/artists/5765"}),
        ),
        song("2", "No relationship"),
        with_artist("3", json!({"id": "7", "type": "albums"})),
        with_artist("4", json!({"id": "../x", "type": "artists"})),
        with_artist("5", json!({"id": 7, "type": "artists"})),
    ]);
    let artists: Vec<_> = list
        .songs
        .iter()
        .map(|s| s.artist.as_ref().map(|a| a.as_str().to_owned()))
        .collect();
    assert_eq!(artists, [Some("5765".to_owned()), None, None, None, None]);
    assert_eq!(
        list.songs.len(),
        5,
        "a bad artist reference never costs the song"
    );
    // Search results carry no relationship at all.
    let found = parse_search_songs(&search(vec![song("9", "x")])).expect("parses");
    assert_eq!(found.songs[0].artist, None);
}

#[test]
fn a_song_keeps_every_credited_artist_in_order_with_its_own_id_and_name() {
    let credit =
        |id: &str, name: Value| json!({"id": id, "type": "artists", "attributes": {"name": name}});
    let mut duo = song("1", "Revenant");
    duo["relationships"] = json!({"artists": {"data": [
        credit("5765", json!("Loathe")),
        credit("6001", json!("NOWHERE2RUN")),
        credit("5765", json!("Loathe")),
        {"id": "7", "type": "albums", "attributes": {"name": "Album"}},
        {"id": "../x", "type": "artists", "attributes": {"name": "Bad id"}},
        {"id": "6002", "type": "artists"},
        credit("6003", json!(7)),
        credit("6004", json!("y".repeat(MAX_SONG_ARTIST_NAME_BYTES + 1))),
        credit("6005", json!("Tyler, The Creator\u{202E}")),
        credit("6006", json!("Sixth")),
        credit("6007", json!("Past the cap"))
    ]}});
    let list = only(vec![duo]);
    let s = &list.songs[0];
    let got: Vec<_> = s
        .artists
        .iter()
        .map(|a| (a.id.as_str(), a.name.as_ref().map(|n| n.as_str())))
        .collect();
    // The first stays first and the second keeps its own id; a repeat, another type and a bad id are skipped; an artist
    // without a usable name keeps its id with no name; spoofing marks are removed; at most six are kept.
    assert_eq!(
        got,
        [
            ("5765", Some("Loathe")),
            ("6001", Some("NOWHERE2RUN")),
            ("6002", None),
            ("6003", None),
            ("6004", None),
            ("6005", Some("Tyler, The Creator")),
        ]
    );
    assert_eq!(s.artists.len(), MAX_SONG_ARTISTS);
    assert_eq!(s.artist.as_ref().map(CatalogId::as_str), Some("5765"));
}

#[test]
fn an_artist_page_song_names_the_page_artist_and_keeps_its_other_credits() {
    let mut duo = song("1001", "Together");
    duo["relationships"] = json!({"artists": {"data": [
        {"id": "6001", "type": "artists", "attributes": {"name": "Guest"}},
        {"id": "5765", "type": "artists"}
    ]}});
    let page = parse_artist_page(&artist_page(json!([duo, song("1002", "Solo")]), json!([])))
        .expect("parses");
    let names = |n: usize| -> Vec<(String, Option<String>)> {
        page.songs[n]
            .artists
            .iter()
            .map(|a| {
                (
                    a.id.as_str().to_owned(),
                    a.name.as_ref().map(|t| t.as_str().to_owned()),
                )
            })
            .collect()
    };
    // The page's own artist gets the page's name; the guest keeps theirs and stays first, as Apple credits it.
    assert_eq!(
        names(0),
        [
            ("6001".to_owned(), Some("Guest".to_owned())),
            ("5765".to_owned(), Some("Test Artist".to_owned()))
        ]
    );
    // A top song without credits is the page artist's, by name.
    assert_eq!(
        names(1),
        [("5765".to_owned(), Some("Test Artist".to_owned()))]
    );
}

fn album_item(id: &str, name: &str, date: &str) -> Value {
    json!({
        "id": id, "type": "albums",
        "attributes": {"name": name, "artistName": "Test Artist", "releaseDate": date, "trackCount": 12,
            "artwork": {"url": ART, "width": 1000, "height": 1000}}
    })
}

fn artist_page(top: Value, albums: Value) -> Value {
    json!({"data": [{
        "id": "5765", "type": "artists", "href": "/v1/catalog/us/artists/5765",
        "attributes": {"name": "Test Artist", "url": "https://music.apple.com/us/artist/x/5765",
            "artwork": {"url": ART, "width": 1500, "height": 1500, "bgColor": "000000"}},
        "views": {
            "top-songs": {"href": "x", "attributes": {"title": "Top Songs"}, "data": top},
            "full-albums": {"href": "y", "attributes": {"title": "Albums"}, "data": albums}
        }
    }]})
}

#[test]
fn an_artist_page_gives_the_name_art_top_songs_and_albums() {
    let page = parse_artist_page(&artist_page(
        json!([song("1001", "First"), song("1002", "Second")]),
        json!([
            album_item("2001", "Album One", "2019-05-03"),
            album_item("2002", "Album Two", "1999")
        ]),
    ))
    .expect("parses");
    assert_eq!(page.id.as_str(), "5765");
    assert_eq!(page.name.as_str(), "Test Artist");
    assert_eq!(page.artwork.expect("art").as_template(), ART);
    assert_eq!(page.songs.len(), 2);
    assert!(
        page.songs
            .iter()
            .all(|s| s.artist.as_ref().map(CatalogId::as_str) == Some("5765")),
        "a song of this page belongs to this artist"
    );
    let albums: Vec<_> = page
        .albums
        .iter()
        .map(|a| {
            (
                a.id.as_str().to_owned(),
                a.name.as_str().to_owned(),
                a.year,
                a.track_count,
            )
        })
        .collect();
    assert_eq!(
        albums,
        [
            (
                "2001".to_owned(),
                "Album One".to_owned(),
                Some(2019),
                Some(12)
            ),
            (
                "2002".to_owned(),
                "Album Two".to_owned(),
                Some(1999),
                Some(12)
            ),
        ]
    );
    assert!(page.albums[0].artwork.is_some());
}

#[test]
fn an_artist_song_keeps_the_artist_the_response_names() {
    let mut item = song("1001", "Guest");
    item["relationships"] = json!({"artists": {"data": [{"id": "999", "type": "artists"}]}});
    let page = parse_artist_page(&artist_page(json!([item]), json!([]))).expect("parses");
    assert_eq!(
        page.songs[0].artist.as_ref().map(CatalogId::as_str),
        Some("999")
    );
}

#[test]
fn missing_or_unusable_views_give_empty_lists_not_an_error() {
    let bare = json!({"data": [{"id": "5", "type": "artists", "attributes": {"name": "Solo"}}]});
    let page = parse_artist_page(&bare).expect("parses");
    assert!(page.songs.is_empty() && page.albums.is_empty() && page.artwork.is_none());
    for views in [
        json!({"top-songs": 7, "full-albums": "x"}),
        json!({"top-songs": {"data": "no"}, "full-albums": {"data": {"a": 1}}}),
        json!([]),
        json!(null),
    ] {
        let mut value = bare.clone();
        value["data"][0]["views"] = views;
        let page = parse_artist_page(&value).expect("parses");
        assert!(page.songs.is_empty() && page.albums.is_empty());
    }
    // One bad item costs only itself.
    let page = parse_artist_page(&artist_page(
        json!([song("1", "Good"), {"id": "2", "type": "songs"}, 7]),
        json!([album_item("3", "Good", "2020-01-01"), {"id": "4", "type": "songs"}, album_item("../5", "Bad id", "2020"), json!(null)]),
    ))
    .expect("parses");
    assert_eq!((page.songs.len(), page.albums.len()), (1, 1));
}

#[test]
fn an_artist_page_for_something_else_is_refused() {
    for value in [
        json!(7),
        json!([]),
        json!({}),
        json!({"data": []}),
        json!({"data": "x"}),
        json!({"data": [7]}),
        json!({"data": [{"id": "1", "type": "albums", "attributes": {"name": "x"}}]}),
        json!({"data": [{"id": "../1", "type": "artists", "attributes": {"name": "x"}}]}),
        json!({"data": [{"id": "1", "type": "artists"}]}),
        json!({"data": [{"id": "1", "type": "artists", "attributes": {}}]}),
        json!({"data": [{"id": "1", "type": "artists", "attributes": {"name": ""}}]}),
        json!({"data": [{"id": "1", "type": "artists", "attributes": {"name": 7}}]}),
        json!({"data": [{"id": "1", "type": "artists", "attributes": {"name": "x".repeat(MAX_TEXT_INPUT_BYTES + 1)}}]}),
    ] {
        assert!(parse_artist_page(&value).is_err(), "{value}");
    }
}

#[test]
fn an_artist_page_is_capped_and_its_text_is_cleaned() {
    let many_songs: Vec<Value> = (0..40)
        .map(|n| song(&format!("{}", 100 + n), "S"))
        .collect();
    let many_albums: Vec<Value> = (0..60)
        .map(|n| album_item(&format!("{}", 500 + n), "A", "2020-01-01"))
        .collect();
    let page =
        parse_artist_page(&artist_page(json!(many_songs), json!(many_albums))).expect("parses");
    assert_eq!(page.songs.len(), MAX_ARTIST_SONGS);
    assert_eq!(page.albums.len(), MAX_ARTIST_ALBUMS);
    assert_eq!(page.songs[0].track.title.as_str(), "S");
    // Hostile text: spoofing marks and control characters are removed, remote art is dropped.
    let mut value = artist_page(
        json!([]),
        json!([album_item("9", "Evil\u{202E}name\u{0007}", "20x0")]),
    );
    value["data"][0]["attributes"]["name"] = json!("Ar\u{202E}tist\u{0000}");
    value["data"][0]["attributes"]["artwork"] = json!({"url": "https://evil.example/a.jpg"});
    let page = parse_artist_page(&value).expect("parses");
    assert_eq!(page.name.as_str(), "Artist");
    assert!(page.artwork.is_none());
    assert_eq!(page.albums[0].name.as_str(), "Evilname");
    assert_eq!(
        page.albums[0].year, None,
        "a date that is not a year gives no year"
    );
}

#[test]
fn an_artist_page_round_trips_through_the_str_entry_point_and_obeys_the_size_limit() {
    let text = artist_page(json!([song("1", "x")]), json!([])).to_string();
    assert_eq!(parse_artist_page_str(&text).expect("parses").songs.len(), 1);
    assert_eq!(
        parse_artist_page_str(&format!("{text}{}", " ".repeat(MAX_RESPONSE_BYTES))),
        Err(AppleJsonError::TooLarge)
    );
    assert_eq!(parse_artist_page_str("{"), Err(AppleJsonError::Json));
}

// ---------- the artist page design: dates, latest release, similar artists ----------

fn artist_item(id: &str, name: &str) -> Value {
    json!({
        "id": id, "type": "artists",
        "attributes": {"name": name, "artwork": {"url": ART, "width": 1000, "height": 1000}}
    })
}

fn page_with_views(extra: Value) -> Value {
    let mut value = artist_page(json!([]), json!([]));
    for (key, view) in extra.as_object().expect("views").clone() {
        value["data"][0]["views"][key] = view;
    }
    value
}

#[test]
fn an_album_keeps_its_year_and_its_whole_date_only_when_the_date_is_complete() {
    let page = parse_artist_page(&artist_page(
        json!([]),
        json!([
            album_item("1", "Full", "2018-08-17"),
            album_item("2", "Year only", "1999"),
            album_item("3", "Odd month", "2018-13-17"),
            album_item("4", "Short day", "2018-08-7"),
            album_item("5", "Timestamp", "2018-08-17T00:00:00Z"),
            album_item("6", "Not a date", "soon"),
            album_item("7", "Year zero", "0000-01-01")
        ]),
    ))
    .expect("parses");
    let got: Vec<_> = page
        .albums
        .iter()
        .map(|a| (a.year, a.released.map(|d| d.iso())))
        .collect();
    assert_eq!(
        got,
        [
            (Some(2018), Some("2018-08-17".to_owned())),
            (Some(1999), None),
            (Some(2018), None),
            (Some(2018), None),
            (Some(2018), None),
            (None, None),
            (None, None),
        ]
    );
}

#[test]
fn a_song_keeps_the_release_year_apple_sent() {
    let mut dated = song("1", "Dated");
    dated["attributes"]["releaseDate"] = json!("2018-08-17");
    let mut year_only = song("2", "Year only");
    year_only["attributes"]["releaseDate"] = json!("1997");
    let mut bad = song("3", "Bad");
    bad["attributes"]["releaseDate"] = json!(2018);
    let mut undated = song("4", "None");
    undated["attributes"]
        .as_object_mut()
        .expect("attributes")
        .remove("releaseDate");
    let list = only(vec![dated, year_only, bad, undated]);
    let years: Vec<_> = list.songs.iter().map(|s| s.year).collect();
    assert_eq!(years, [Some(2018), Some(1997), None, None]);
    assert_eq!(list.songs.len(), 4, "a bad date never costs the song");
}

#[test]
fn the_latest_release_is_the_view_when_apple_lists_one() {
    let page = parse_artist_page(&page_with_views(json!({
        "full-albums": {"data": [album_item("1", "Old", "2001-01-01"), album_item("2", "Newer", "2019-05-03")]},
        "latest-release": {"data": [album_item("9", "Brand new", "2026-03-04")]}
    })))
    .expect("parses");
    let latest = page.latest.expect("a latest release");
    assert_eq!(latest.id.as_str(), "9");
    assert_eq!(
        latest.released.map(|d| d.iso()).as_deref(),
        Some("2026-03-04")
    );
    assert!(latest.artwork.is_some());
}

#[test]
fn without_a_latest_release_view_the_newest_dated_album_stands_in() {
    let page = parse_artist_page(&page_with_views(json!({
        "full-albums": {"data": [
            album_item("1", "Old", "2001-01-01"),
            album_item("2", "Newest", "2019-05-03"),
            album_item("3", "Year only", "2024"),
            album_item("4", "Middle", "2010-06-01")
        ]}
    })))
    .expect("parses");
    assert_eq!(page.latest.expect("stand in").id.as_str(), "2");
    // An empty or unusable view counts as no view.
    for view in [json!({"data": []}), json!({"data": "x"}), json!(7)] {
        let page = parse_artist_page(&page_with_views(json!({
            "full-albums": {"data": [album_item("2", "Newest", "2019-05-03")]},
            "latest-release": view
        })))
        .expect("parses");
        assert_eq!(page.latest.expect("stand in").id.as_str(), "2");
    }
    // No dated album and no view: no latest release is made up.
    let page = parse_artist_page(&page_with_views(json!({
        "full-albums": {"data": [album_item("5", "Year only", "2024")]}
    })))
    .expect("parses");
    assert!(page.latest.is_none());
    assert!(
        parse_artist_page(&artist_page(json!([]), json!([])))
            .expect("parses")
            .latest
            .is_none()
    );
}

#[test]
fn similar_artists_are_clean_capped_and_never_the_artist_itself() {
    let mut items = vec![
        artist_item("5765", "Test Artist"),
        artist_item("11", "One"),
        artist_item("11", "One again"),
        json!({"id": "12", "type": "albums", "attributes": {"name": "Not an artist"}}),
        artist_item("../13", "Bad id"),
        artist_item("14", ""),
        json!({"id": "15", "type": "artists"}),
        json!({"id": "16", "type": "artists", "attributes": {"name": "No art"}}),
        json!(7),
    ];
    items.extend((0..30).map(|n| artist_item(&format!("{}", 100 + n), &format!("Other {n}"))));
    let page = parse_artist_page(&page_with_views(
        json!({"similar-artists": {"data": items}}),
    ))
    .expect("parses");
    assert_eq!(page.similar.len(), MAX_ARTIST_SIMILAR);
    let ids: Vec<_> = page.similar.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(&ids[..3], ["11", "16", "100"]);
    assert!(!ids.contains(&"5765") && !ids.contains(&"12"));
    assert_eq!(page.similar[0].name.as_str(), "One");
    assert!(page.similar[0].artwork.is_some());
    assert!(page.similar[1].artwork.is_none(), "art is cosmetic");
    // A missing or unusable view gives none, never an error.
    for view in [json!(7), json!({"data": "x"}), json!({"data": {"a": 1}})] {
        let page =
            parse_artist_page(&page_with_views(json!({"similar-artists": view}))).expect("parses");
        assert!(page.similar.is_empty());
    }
}

#[test]
fn only_a_day_on_the_calendar_is_a_release_date_and_an_impossible_one_never_wins_the_fallback() {
    let page = parse_artist_page(&artist_page(
        json!([]),
        json!([
            album_item("1", "Feb 31", "2030-02-31"),
            album_item("2", "Not leap", "2019-02-29"),
            album_item("3", "April 31", "2031-04-31"),
            album_item("4", "Day zero", "2032-05-00"),
            album_item("5", "Century", "1900-02-29"),
            album_item("6", "Leap", "2000-02-29"),
            album_item("7", "Leap day", "2020-02-29"),
            album_item("8", "Real", "2019-05-03")
        ]),
    ))
    .expect("parses");
    let dates: Vec<_> = page
        .albums
        .iter()
        .map(|a| a.released.map(|d| d.iso()))
        .collect();
    assert_eq!(
        dates,
        [
            None,
            None,
            None,
            None,
            None,
            Some("2000-02-29".to_owned()),
            Some("2020-02-29".to_owned()),
            Some("2019-05-03".to_owned())
        ]
    );
    // The year of an impossible date is still the year Apple named.
    assert_eq!(page.albums[0].year, Some(2030));
    // The stand-in is the newest real date, not the newest looking one.
    assert_eq!(page.latest.expect("stand in").id.as_str(), "7");
    // With only impossible dates there is nothing to stand in.
    let page = parse_artist_page(&artist_page(
        json!([]),
        json!([album_item("1", "Feb 31", "2030-02-31")]),
    ))
    .expect("parses");
    assert!(page.latest.is_none());
}

#[test]
fn a_latest_release_with_no_artwork_takes_the_cover_of_the_album_with_the_same_id() {
    let mut bare = album_item("2001", "Same", "2019-05-03");
    bare["attributes"]
        .as_object_mut()
        .expect("attributes")
        .remove("artwork");
    let page = parse_artist_page(&page_with_views(json!({
        "full-albums": {"data": [album_item("2001", "Same", "2019-05-03")]},
        "latest-release": {"data": [bare.clone()]}
    })))
    .expect("parses");
    let latest = page.latest.expect("latest");
    assert_eq!(latest.artwork.as_ref().map(|a| a.as_template()), Some(ART));
    // Another album's cover is never borrowed, and a latest release with its own cover keeps it.
    let page = parse_artist_page(&page_with_views(json!({
        "full-albums": {"data": [album_item("2002", "Other", "2019-05-03")]},
        "latest-release": {"data": [bare]}
    })))
    .expect("parses");
    assert!(page.latest.expect("latest").artwork.is_none());
    let mut own = album_item("2001", "Same", "2019-05-03");
    own["attributes"]["artwork"] =
        json!({"url": "https://is1-ssl.mzstatic.com/image/thumb/own/{w}x{h}bb.{f}"});
    let page = parse_artist_page(&page_with_views(json!({
        "full-albums": {"data": [album_item("2001", "Same", "2019-05-03")]},
        "latest-release": {"data": [own]}
    })))
    .expect("parses");
    assert!(
        page.latest
            .expect("latest")
            .artwork
            .expect("art")
            .as_template()
            .contains("/own/")
    );
}

#[test]
fn browse_artwork_fixtures_keep_valid_templates_and_drop_hostile_urls() {
    let hostile = "https://evil.example/a.jpg";
    let mut song_bad = song("2", "Bad Song");
    song_bad["attributes"]["artwork"] = json!({"url": hostile});
    let mut lib_song_bad = lib_song_item("i.bad", "Bad Library Song", None);
    lib_song_bad["attributes"]["artwork"] = json!({"url": hostile});
    let mut album_bad = catalog_album_item("al.bad", "Bad Album");
    album_bad["attributes"]["artwork"] = json!({"url": "http://a.mzstatic.com/{w}x{h}.jpg"});
    let mut lib_album_good = library_album_item("l.good", "Library Album Good");
    lib_album_good["attributes"]["artwork"] = json!({"url": ART});
    let mut lib_album_bad = library_album_item("l.bad", "Bad Library Album");
    lib_album_bad["attributes"]["artwork"] = json!({"url": hostile});
    let mut playlist_bad = catalog_playlist_item("pl.bad", "Bad Playlist");
    playlist_bad["attributes"]["artwork"] = json!({"url": hostile});
    let mut lib_playlist_bad = library_playlist_item("p.bad", "Bad Library Playlist", false);
    lib_playlist_bad["attributes"]["artwork"] = json!({"url": hostile});
    let fixture = json!({"data": [
        song("1", "Catalog Good"),
        song_bad,
        lib_song_item("i.good", "Library Good", Some("2002")),
        lib_song_bad,
        catalog_album_item("al.good", "Album Good"),
        album_bad,
        lib_album_good,
        lib_album_bad,
        catalog_playlist_item("pl.good", "Playlist Good"),
        playlist_bad,
        library_playlist_item("p.good", "Library Playlist Good", true),
        lib_playlist_bad,
    ]});
    let page =
        parse_recommendation_contents(&fixture, "rec.1", 10, 0, None).expect("mixed artwork page");
    assert_eq!(page.items.len(), 12);
    assert_eq!((page.unsupported, page.malformed), (0, 0));
    for (index, item) in page.items.iter().enumerate() {
        let artwork = match item {
            BrowseItem::Song(song) => song.artwork.as_ref(),
            BrowseItem::LibrarySong(song) => song.artwork.as_ref(),
            BrowseItem::Album(album) => album.artwork.as_ref(),
            BrowseItem::LibraryAlbum(album) => album.artwork.as_ref(),
            BrowseItem::Playlist(playlist) => playlist.artwork.as_ref(),
            BrowseItem::LibraryPlaylist(playlist) => playlist.artwork.as_ref(),
        };
        if index % 2 == 0 {
            assert_eq!(
                artwork.map(|art| art.as_template()),
                Some(ART),
                "valid artwork at {index}"
            );
        } else {
            assert_eq!(
                artwork, None,
                "hostile artwork is dropped, not the item, at {index}"
            );
        }
    }
}

#[test]
fn real_library_album_shapes_with_optional_fields_and_meta_total_parse() {
    // Apple's documented response includes releaseDate, genreNames, artwork, playParams and meta.total, and may omit
    // trackCount or send it as a numeric string. None of those discard the album.
    let fixture = json!({
        "meta": {"total": 1245},
        "data": [
            {
                "id": "l.sticiFl", "type": "library-albums", "href": "/v1/me/library/albums/l.sticiFl",
                "attributes": {
                    "name": "Bronco", "artistName": "Orville Peck", "releaseDate": "2022-02-11",
                    "genreNames": ["Country"], "artwork": {"url": ART, "width": 1200, "height": 1200},
                    "playParams": {"id": "l.sticiFl", "kind": "album", "isLibrary": true},
                    "dateAdded": "2022-08-06T02:18:57Z"
                }
            },
            {
                "id": "l.strcount", "type": "library-albums",
                "attributes": {"name": "String Count", "artistName": "Artist", "trackCount": "10"}
            },
            {
                "id": "l.floatcount", "type": "library-albums",
                "attributes": {"name": "Float Count", "trackCount": 10.0, "releaseDate": null}
            }
        ]
    });
    let page = parse_library_albums(&fixture, 25, 0, None).expect("parses");
    assert_eq!(page.total, Some(1245));
    assert_eq!(page.albums.len(), 3);
    assert_eq!((page.unsupported, page.malformed), (0, 0));
    assert_eq!(page.albums[0].title.as_str(), "Bronco");
    assert_eq!(
        page.albums[0].artist.as_ref().map(|a| a.as_str()),
        Some("Orville Peck")
    );
    assert_eq!(page.albums[0].track_count, None);
    assert!(page.albums[0].artwork.is_some());
    assert_eq!(page.albums[1].track_count, Some(10));
    assert_eq!(page.albums[2].track_count, Some(10));
}

#[test]
fn library_artist_catalog_relationship_artwork_and_editorial_artwork_parse() {
    let artist = json!({
        "id": "r.one", "type": "library-artists",
        "attributes": {"name": "Orville Peck", "inFavorites": false},
        "relationships": {"catalog": {"data": [{"id": "cat", "type": "artists",
            "attributes": {"name": "Orville Peck", "artwork": {"url": ART}}}]}}
    });
    let page = parse_library_artists(
        &json!({"meta": {"total": 10}, "data": [artist]}),
        25,
        0,
        None,
    )
    .expect("parses");
    assert_eq!(page.total, Some(10));
    assert_eq!(
        page.artists[0].artwork.as_ref().map(|a| a.as_template()),
        Some(ART)
    );

    let page = parse_artist_page(&json!({"data": [{
        "id": "412778295", "type": "artists",
        "attributes": {
            "name": "Ariana Grande",
            "artwork": {"url": ART},
            "editorialArtwork": {
                "centeredFullscreenBackground": {"url": ART},
                "musicContentColorLogoTrimmed": {"dictionary": {"url": ART}}
            }
        }
    }]}))
    .expect("parses artist");
    assert_eq!(page.banner.as_ref().map(|a| a.as_template()), Some(ART));
    assert_eq!(page.logo.as_ref().map(|a| a.as_template()), Some(ART));
    // A hostile URL in the optional editorial fields is ignored; ordinary artwork and the name survive.
    let hostile = parse_artist_page(&json!({"data": [{
        "id": "412778295", "type": "artists",
        "attributes": {
            "name": "Ariana Grande", "artwork": {"url": ART},
            "editorialArtwork": {
                "centeredFullscreenBackground": {"url": "https://evil.example/x.jpg"},
                "bannerUber": {"url": "https://is1-ssl.mzstatic.com/a.jpg"},
                "musicContentColorLogoTrimmed": "bad"
            }
        }
    }]}))
    .expect("parses artist");
    assert!(
        hostile.banner.is_some(),
        "falls through to bannerUber when the first entry is unusable"
    );
    assert_eq!(hostile.logo, None);
}

// ---------- catalog search across four kinds ----------

fn playlist_item(id: &str, name: &str) -> Value {
    json!({
        "id": id, "type": "playlists",
        "attributes": {"name": name, "curatorName": "Apple Music Gaming",
            "artwork": {"url": ART, "width": 1000, "height": 1000}}
    })
}

#[test]
fn a_catalog_search_reads_songs_artists_albums_and_playlists() {
    let value = json!({
        "results": {
            "songs": {"href": "/v1/catalog/us/search?types=songs", "data": [song("901", "His World")]},
            "artists": {"data": [artist_item("4466387", "Crush 40"), {"id": "x", "type": "artists"}]},
            "albums": {"data": [
                album_item("1105573547", "Gotta Go Fast", "2016-05-20"),
                album_item("1105573548", "Undated", "soon"),
                {"id": "1105573549", "type": "albums", "attributes": {}},
                {"id": "1105573550", "type": "playlists", "attributes": {"name": "Wrong bucket"}}
            ]},
            "playlists": {"data": [playlist_item("pl.2b0e6e332fdf4b7a91164da3162127b5", "Sonic Essentials")]},
            "music-videos": {"data": [{"id": "1", "type": "music-videos"}]}
        },
        "meta": {"results": {"order": ["songs", "artists", "albums", "playlists", "music-videos"]}}
    });
    let page = parse_search_all(&value).expect("parses");
    assert_eq!(page.songs.len(), 1);
    assert_eq!(page.songs[0].track.title.as_str(), "His World");
    assert_eq!(
        page.artists
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>(),
        ["Crush 40"]
    );
    assert!(page.artists[0].artwork.is_some());
    assert_eq!(
        page.albums
            .iter()
            .map(|a| (a.title.as_str(), a.year, a.track_count))
            .collect::<Vec<_>>(),
        [
            ("Gotta Go Fast", Some(2016), Some(12)),
            ("Undated", None, Some(12))
        ]
    );
    assert_eq!(page.playlists.len(), 1);
    assert_eq!(page.playlists[0].title.as_str(), "Sonic Essentials");
    assert_eq!(
        page.playlists[0].curator.as_ref().map(|c| c.as_str()),
        Some("Apple Music Gaming")
    );
    // The broken artist, the nameless album and the playlist in the album bucket are counted, not shown.
    assert_eq!(page.malformed, 3);
    // The text form parses the same way.
    assert_eq!(parse_search_all_str(&value.to_string()), Ok(page));
}

#[test]
fn a_catalog_search_with_missing_buckets_is_empty_and_a_wrong_shape_is_refused() {
    for empty in [
        json!({"results": {}}),
        json!({"results": {"songs": null, "albums": null}}),
    ] {
        assert_eq!(
            parse_search_all(&empty),
            Ok(SearchPage::default()),
            "{empty}"
        );
    }
    for bad in [
        json!({}),
        json!({"results": []}),
        json!({"results": {"artists": []}}),
        json!({"results": {"albums": {"data": {}}}}),
        json!({"results": {"playlists": {"href": "x"}}}),
    ] {
        assert!(parse_search_all(&bad).is_err(), "{bad}");
    }
    let many: Vec<Value> = (0..=MAX_ITEMS)
        .map(|i| artist_item(&format!("{}", 1000 + i), "A"))
        .collect();
    assert_eq!(
        parse_search_all(&json!({"results": {"artists": {"data": many}}})),
        Err(AppleJsonError::TooManyItems)
    );
}

#[test]
fn artist_album_pages_skip_other_resources_and_compilations_and_validate_next() {
    let album = |id: &str, compilation: bool| {
        json!({
            "id": id, "type": "albums",
            "attributes": {"name": "An album", "releaseDate": "2024-02-01", "isCompilation": compilation, "isSingle": false}
        })
    };
    let mut body = json!({
        "data": [album("123", false), album("124", true), {"type": "songs", "id": "125"}, album("../bad", false)],
        "next": "/v1/catalog/us/artists/10/albums?offset=100"
    });
    let page = parse_artist_albums(&body, "us", "10", 100, 0, None).unwrap();
    assert_eq!(page.albums.len(), 1);
    assert_eq!(page.albums[0].id.as_str(), "123");
    assert_eq!(page.albums[0].released.unwrap().iso(), "2024-02-01");
    assert_eq!(page.next_offset, Some(100));
    for next in [
        "/v1/catalog/us/artists/11/albums?offset=100",
        "/v1/catalog/us/artists/10/albums?offset=0",
        "/v1/catalog/us/artists/10/albums?offset=100&limit=25",
    ] {
        body["next"] = json!(next);
        assert_eq!(
            parse_artist_albums(&body, "us", "10", 100, 0, None)
                .unwrap()
                .next_offset,
            None
        );
    }
    assert!(parse_artist_albums(&json!({"data": "bad"}), "us", "10", 100, 0, None).is_err());
}
