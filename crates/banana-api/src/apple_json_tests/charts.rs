use super::*;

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
