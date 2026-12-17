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
