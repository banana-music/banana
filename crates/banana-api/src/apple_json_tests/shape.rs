use super::*;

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
