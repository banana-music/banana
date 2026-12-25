use super::*;

#[test]
fn an_internet_code_is_a_room_and_a_secret() {
    let (room_id, secret) = parse_code("k7mq4-xp2rt9").expect("code");
    assert_eq!(room_id, "K7MQ4");
    assert_eq!(secret.plain(), "XP2RT9");
    // A pasted link: only the part after `#` counts.
    let (room_id, _) = parse_code("https://bananatunes.com/listen#K7MQ4-XP2RT9").expect("link");
    assert_eq!(room_id, "K7MQ4");
    assert!(parse_code(" K7MQ4 XP2RT9 ").is_some());
    for bad in [
        "K7MQ4-XP2RT",
        "K7MQ4-XP2RT99",
        "K7MQ0-XP2RT9",
        "K7MQ4-XP2RT1",
        "ABC-DEF",
        "K7MQ4/XP2RT9",
        "ÄÄÄÄÄ-XP2RT9",
    ] {
        assert!(parse_code(bad).is_none(), "{bad}");
    }
    assert!(parse_code(&"A".repeat(65)).is_none());
}

#[test]
fn the_room_id_is_part_of_the_pairing() {
    let secret = Code::parse("XP2RT9").unwrap();
    let (guest, to_host) = Pairing::start_in(Role::Guest, &secret, Some("K7MQ4"));
    let (host, to_guest) = Pairing::start_in(Role::Host, &secret, Some("AAAAA"));
    let mut guest_keys = guest.finish(&to_guest).unwrap();
    let mut host_keys = host.finish(&to_host).unwrap();
    let sealed = guest_keys.send.seal(b"hello").unwrap();
    assert!(
        host_keys.recv.open(&sealed).is_err(),
        "a host in another room can't open the guest's frames"
    );

    let (guest, to_host) = Pairing::start_in(Role::Guest, &secret, Some("K7MQ4"));
    let (host, to_guest) = Pairing::start_in(Role::Host, &secret, Some("K7MQ4"));
    let mut guest_keys = guest.finish(&to_guest).unwrap();
    let mut host_keys = host.finish(&to_host).unwrap();
    let sealed = guest_keys.send.seal(b"hello").unwrap();
    assert_eq!(host_keys.recv.open(&sealed).unwrap(), b"hello");
}

#[test]
fn the_server_s_messages_are_read_exactly() {
    let read = |text: &str| serde_json::from_str::<FromServer>(text).ok();
    assert_eq!(
        read(r#"{"t":"room","room":"K7MQ4"}"#),
        Some(FromServer::Room {
            room: "K7MQ4".into()
        })
    );
    assert_eq!(
        read(r#"{"t":"closed","why":"wrong"}"#),
        Some(FromServer::Closed {
            why: "wrong".into()
        })
    );
    for bad in [
        r#"{"t":"room"}"#,
        r#"{"t":"peer","x":1}"#,
        r#"{"t":"other"}"#,
        r#"{"t":"frame","data":1}"#,
        "[]",
    ] {
        assert_eq!(read(bad), None, "{bad}");
    }
    assert_eq!(
        serde_json::to_string(&ToServer::Join { room: "K7MQ4" }).unwrap(),
        r#"{"t":"join","room":"K7MQ4"}"#
    );
    assert_eq!(
        serde_json::to_string(&ToServer::Open).unwrap(),
        r#"{"t":"open"}"#
    );
    assert_eq!(
        serde_json::to_string(&ToServer::Frame {
            data: "AA==".into()
        })
        .unwrap(),
        r#"{"t":"frame","data":"AA=="}"#
    );
}

#[test]
fn a_frame_from_the_server_is_bounded_before_it_is_decoded() {
    assert_eq!(decode("aGk=", 2).unwrap(), b"hi");
    assert!(decode("aGk=", 1).is_err());
    assert!(decode("not base64!", 100).is_err());
    assert!(decode(&"A".repeat(5_600), wire::MAX_FRAME).is_err());
}

#[test]
fn every_way_the_server_ends_a_connection_has_an_end() {
    assert_eq!(end_of("wrong", true), End::TooManyTries);
    assert_eq!(end_of("timeout", true), End::Expired);
    assert_eq!(end_of("timeout", false), End::Lost);
    assert_eq!(end_of("bye", false), End::Left);
    assert_eq!(end_of("abuse", false), End::Refused);
    assert_eq!(end_of("full", false), End::Failed);
    assert_eq!(end_of("anything", false), End::Lost);
}

#[test]
fn frames_keep_under_the_server_s_limit_in_any_second() {
    let mut budget = Budget::default();
    let t0 = Instant::now();
    // 40 tries a second, every 25 ms, for 3 seconds: no second, wherever it starts, holds more than 15.
    let sent: Vec<Duration> = (0..120u64)
        .map(|n| Duration::from_millis(n * 25))
        .filter(|after| budget.take_at(t0 + *after))
        .collect();
    for start in (0..2000u64).step_by(5).map(Duration::from_millis) {
        let in_it = sent
            .iter()
            .filter(|at| **at >= start && **at < start + Duration::from_secs(1))
            .count();
        assert!(
            in_it <= FRAMES_PER_SECOND,
            "{in_it} in the second from {start:?}"
        );
    }
    assert!(
        sent.len() >= 2 * FRAMES_PER_SECOND,
        "it keeps sending: {}",
        sent.len()
    );
    let mut fresh = Budget::default();
    assert!(fresh.take());
    fresh.give_back();
    assert!(fresh.sent.is_empty(), "an unused turn is given back");
}

#[test]
fn a_listen_link_only_names_a_code() {
    assert_eq!(
        parse_link("banana-music://listen/K7MQ4-XP2RT9").as_deref(),
        Some("K7MQ4-XP2RT9")
    );
    assert_eq!(
        parse_link("BANANA-MUSIC://listen/k7mq4-xp2rt9/").as_deref(),
        Some("K7MQ4-XP2RT9")
    );
    for bad in [
        "banana-music://listen/K7MQ4-XP2RT9?join=1",
        "banana-music://listen/K7MQ4-XP2RT9#x",
        "banana-music://listen/K7MQ4-XP2RT9//",
        "banana-music://listen/K7MQ4XP2RT9",
        "banana-music://listen/K7MQ4-XP2RT",
        "banana-music://listen/K7MQ0-XP2RT9",
        "banana-music://listen/K7MQ4-XP2R%54",
        "banana-music://user@listen/K7MQ4-XP2RT9",
        "banana-music://song/k3v9x2m1qa",
        "banana-music://listen/../K7MQ4-XP2RT9",
        "https://bananatunes.com/listen#K7MQ4-XP2RT9",
        "banana-music:listen/K7MQ4-XP2RT9",
        "banana-music://listen/ÄK7MQ-XP2RT9",
    ] {
        assert_eq!(parse_link(bad), None, "{bad}");
    }
    assert_eq!(
        parse_link(&format!(
            "banana-music://listen/K7MQ4-XP2RT9{}",
            "/".repeat(60)
        )),
        None
    );
}
