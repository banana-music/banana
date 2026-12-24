use super::*;

fn frame(payload: &str) -> String {
    format!(r#"{{"v":1,"id":7,"sender":"ui","op":"account","payload":{payload}}}"#)
}

#[test]
fn the_page_can_ask_only_what_it_may() {
    assert_eq!(
        page_request(&frame(r#"{"do":"signIn"}"#)),
        Some(PageRequest::SignIn)
    );
    assert_eq!(
        page_request(&frame(r#"{"do":"sync","on":false}"#)),
        Some(PageRequest::Sync(false))
    );
    assert_eq!(
        page_request(&frame(r#"{"do":"tz","minutes":-180}"#)),
        Some(PageRequest::Tz(-180))
    );
    assert_eq!(
        page_request(&frame(r#"{"do":"old","on":false}"#)),
        Some(PageRequest::Old(false, Vec::new()))
    );
    let like = r#"{"title":"A","artist":"B","source":"pc","liked":true,"at":5}"#;
    assert!(
        matches!(page_request(&frame(&format!(r#"{{"do":"likes","changes":[{like}]}}"#))), Some(PageRequest::Likes(l)) if l.len() == 1)
    );
    for bad in [
        r#"{"do":"signIn","on":true}"#,
        r#"{"do":"sync"}"#,
        r#"{"do":"tz","minutes":5000}"#,
        r#"{"do":"likes"}"#,
        r#"{"do":"applied","ids":["UPPER"]}"#,
        r#"{"do":"likes","changes":[{"title":"A","artist":"B","source":"pc","liked":true,"path":"C:\\x"}]}"#,
        r#"{"do":"likes","changes":[{"title":"A","artist":"B","source":"web","liked":true}]}"#,
        r#"{"do":"token"}"#,
        r#"{"do":"signIn","extra":1}"#,
    ] {
        assert_eq!(page_request(&frame(bad)), None, "{bad}");
    }
    let many = vec![like; 51].join(",");
    assert_eq!(
        page_request(&frame(&format!(r#"{{"do":"likes","changes":[{many}]}}"#))),
        None
    );
    assert_eq!(
        page_request(r#"{"v":1,"id":0,"sender":"ui","op":"account","payload":{"do":"signIn"}}"#),
        None
    );
    assert_eq!(
        page_request(r#"{"v":1,"id":3,"sender":"ui","op":"other","payload":{"do":"signIn"}}"#),
        None
    );
}

#[test]
fn the_site_is_https_unless_a_test_build_points_at_this_pc() {
    assert_eq!(
        Site::public("https://banana.example/")
            .map(|s| s.base)
            .as_deref(),
        Some("https://banana.example")
    );
    for bad in [
        "http://banana.example",
        "https://",
        "https://a.b/path",
        "https://user@a.b",
        "https://A.B",
        "https://a.b:8080",
    ] {
        assert_eq!(Site::public(bad), None, "{bad}");
    }
    assert_eq!(
        Site::local("http://localhost:8080").map(|s| (s.base, s.local)),
        Some(("http://localhost:8080".into(), true))
    );
    assert!(Site::local("http://127.0.0.1:8080/").is_some());
    for bad in [
        "http://example.com:8080",
        "http://localhost",
        "http://localhost:0",
        "https://localhost:8080",
        "http://localhost:8080/x",
    ] {
        assert_eq!(Site::local(bad), None, "{bad}");
    }
}

#[test]
fn times_go_out_and_come_back_the_same() {
    assert_eq!(iso(0), "1970-01-01T00:00:00.000Z");
    assert_eq!(iso(1_798_131_293_785), "2026-12-24T16:54:53.785Z");
    for ms in [0, 951_782_400_123, 1_798_131_293_785, 4_102_444_799_999] {
        assert_eq!(parse_iso_ms(&iso(ms)), Some(ms));
    }
    assert_eq!(
        parse_iso_ms("2026-12-24T17:08:13Z"),
        Some(1_798_132_093_000)
    );
    for bad in [
        "2026-13-01T00:00:00Z",
        "2026-12-24 17:08:13Z",
        "2026-12-24T17:08:13",
        "yesterday",
    ] {
        assert_eq!(parse_iso_ms(bad), None, "{bad}");
    }
}

#[test]
fn the_browser_answer_counts_only_with_the_state_banana_made() {
    let get = |q: &str| format!("GET /done?{q} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
    assert_eq!(
        net::code_from(&get("code=abc-1_2&state=s1"), "s1")
            .as_deref()
            .map(String::as_str),
        Some("abc-1_2")
    );
    assert_eq!(
        net::code_from(&get("state=s1&code=abc"), "s1")
            .as_deref()
            .map(String::as_str),
        Some("abc")
    );
    for (q, why) in [
        ("code=abc&state=s2", "another state"),
        ("code=abc", "no state"),
        ("code=a%20b&state=s1", "escapes"),
        ("code=abc&state=s1&code=def", "twice"),
        ("code=abc&state=s1&x=1", "something more"),
    ] {
        assert!(net::code_from(&get(q), "s1").is_none(), "{why}");
    }
    assert!(net::code_from("POST /done?code=a&state=s1 HTTP/1.1\r\n\r\n", "s1").is_none());
    assert!(net::code_from("GET /other?code=a&state=s1 HTTP/1.1\r\n\r\n", "s1").is_none());
}

fn listened(identity: TrackIdentity) -> ListenSong {
    ListenSong {
        identity,
        artist: "Artist".into(),
        title: "Title".into(),
        album: None,
        duration_ms: Some(200_000),
    }
}

#[test]
fn a_song_from_the_pc_goes_without_any_id_and_services_with_their_public_one() {
    use banana_core::ids::{AddonTrackRef, CatalogId, LocalId};
    let pc = song_of(&listened(TrackIdentity::Local(LocalId::from_bytes(
        [1; 16],
    ))))
    .expect("song");
    assert_eq!((pc.source, pc.reference), (Source::Pc, None));
    let apple = song_of(&listened(TrackIdentity::Catalog(
        CatalogId::new("1440857781").expect("id"),
    )))
    .expect("song");
    assert_eq!(apple.reference.as_deref(), Some("1440857781"));
    let spotify = song_of(&listened(TrackIdentity::Addon(
        AddonTrackRef::new("spotify", "spotify:track:4uLU6hMCjMI75M1A2tKUQC").expect("id"),
    )))
    .expect("song");
    assert_eq!(
        (spotify.source, spotify.reference.as_deref()),
        (Source::Spotify, Some("4uLU6hMCjMI75M1A2tKUQC"))
    );
    assert!(
        song_of(&listened(TrackIdentity::Addon(
            AddonTrackRef::new("other", "x:1").expect("id")
        )))
        .is_none()
    );
}

#[test]
fn a_cursor_reaches_the_query_only_as_plain_characters() {
    assert_eq!(query_text("c_12"), "c_12");
    assert_eq!(query_text("a&b=c d/"), "a%26b%3Dc%20d%2F");
}
