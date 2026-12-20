use super::*;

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
