use super::*;
use banana_core::player::{PlayerCommand, PlayerReport};
use serde_json::json;

fn envelope(sender: &str, op: &str, payload: Value) -> Value {
    json!({ "v": 1, "id": 7, "sender": sender, "op": op, "payload": payload })
}

fn input(value: &Value) -> Vec<u8> {
    frame(&serde_json::to_vec(value).unwrap()).unwrap()
}

#[test]
fn all_operations_have_exactly_one_channel() {
    for (sender, names) in [
        (
            Sender::Ui,
            "search playNext playNow startCollection resolveKeepQueue move remove jump next previous togglePlay seekPreview seekCommit seekCancel setShuffle setRepeat undo retryEntry skipUnavailable setVolume signOut requestDiagnostics",
        ),
        (Sender::Player, "playerReport authorized authFailed"),
        (Sender::Shell, "activate windowClosed quit trayAction"),
    ] {
        for name in names.split_whitespace() {
            let op: OpName = parse(json!(name)).unwrap();
            for channel in [Sender::Ui, Sender::Player, Sender::Shell] {
                assert_eq!(allowed(channel, op), channel == sender, "{name}");
            }
        }
    }
}

#[test]
fn length_prefix_is_little_endian_and_checked_before_json() {
    assert_eq!(
        decode(&[0; 3], Sender::Ui).unwrap_err(),
        IpcError::Malformed
    );
    assert_eq!(
        decode(&u32::MAX.to_le_bytes(), Sender::Ui).unwrap_err(),
        IpcError::TooLarge
    );
    let mut bytes = input(&envelope("ui", "next", json!({})));
    assert_eq!(
        u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize,
        bytes.len() - 4
    );
    assert!(matches!(
        decode(&bytes, Sender::Ui),
        Ok((7, Inbound::Command(Command::Next)))
    ));
    bytes.push(0);
    assert_eq!(decode(&bytes, Sender::Ui).unwrap_err(), IpcError::Malformed);
    assert_eq!(
        decode(&frame(&vec![b' '; MAX_FRAME_BYTES]).unwrap(), Sender::Ui).unwrap_err(),
        IpcError::Malformed
    );
}

#[test]
fn every_error_is_redacted_and_stage_one_precedes_payload_validation() {
    let token = "secret-sentinel-value";
    let mut wrong_version = envelope("ui", "authorized", json!(token));
    wrong_version["v"] = json!(2);
    let mut oversized = u32::MAX.to_le_bytes().to_vec();
    oversized.extend_from_slice(token.as_bytes());
    let malformed = frame(format!("{{\"{token}\":").as_bytes()).unwrap();
    let cases = [
        (oversized, Sender::Ui, IpcError::TooLarge),
        (malformed, Sender::Ui, IpcError::Malformed),
        (input(&wrong_version), Sender::Ui, IpcError::Version),
        (
            input(&envelope("shell", "authorized", json!(token))),
            Sender::Player,
            IpcError::SenderMismatch,
        ),
        (
            input(&envelope("ui", "authorized", json!(token))),
            Sender::Ui,
            IpcError::NotAllowed,
        ),
        (
            input(&envelope(
                "ui",
                "move",
                json!({"entry": token, "direction": "up"}),
            )),
            Sender::Ui,
            IpcError::Schema,
        ),
        (
            input(&envelope(
                "ui",
                "search",
                json!({"query": token.repeat(20)}),
            )),
            Sender::Ui,
            IpcError::Bounds,
        ),
    ];
    for (bytes, sender, expected) in cases {
        let error = decode(&bytes, sender).unwrap_err();
        assert_eq!(error, expected);
        assert!(!format!("{error:?} {error}").contains(token));
        if let Ok(env) = serde_json::from_slice::<RawEnvelope>(&bytes[4..]) {
            assert!(!format!("{env:?} {}", log_line(&env, bytes.len() - 4)).contains(token));
        }
    }
    let env: RawEnvelope = parse(envelope("ui", "playNext", json!(token))).unwrap();
    assert_eq!(
        log_line(&env, 231),
        "v1 id=7 sender=ui op=playNext bytes=231"
    );
}

#[test]
fn credentials_are_bounded_and_debug_is_redacted() {
    for token in ["".into(), "n\u{2003}o".into(), "x".repeat(4097)] {
        let msg = envelope("player", "authorized", json!({"music_user_token": token}));
        assert_eq!(
            decode(&input(&msg), Sender::Player).unwrap_err(),
            IpcError::Bounds
        );
    }
    let token = "x".repeat(4096);
    let msg = envelope("player", "authorized", json!({"music_user_token": token}));
    let (_, authorized) = decode(&input(&msg), Sender::Player).unwrap();
    assert_eq!(
        format!("{authorized:?}"),
        "Authorized { music_user_token: Secret([REDACTED]) }"
    );
    let Inbound::Authorized { music_user_token } = authorized else {
        panic!("wrong message")
    };
    assert_eq!(music_user_token.expose_secret(), token);
}

#[test]
fn field_validation_is_byte_based_and_rejects_unknown_fields() {
    let search = |query: String| {
        decode(
            &input(&envelope("ui", "search", json!({"query": query}))),
            Sender::Ui,
        )
    };
    assert!(matches!(
        search("é".repeat(128)),
        Ok((7, Inbound::Search { .. }))
    ));
    assert_eq!(search("é".repeat(129)).unwrap_err(), IpcError::Bounds);
    for percent in [101, 256] {
        let msg = envelope(
            "ui",
            "setVolume",
            json!({"percent": percent, "muted": false}),
        );
        assert_eq!(
            decode(&input(&msg), Sender::Ui).unwrap_err(),
            IpcError::Bounds
        );
    }
    let mut outer = envelope("ui", "next", json!({}));
    outer["extra"] = json!("unknown");
    assert_eq!(
        decode(&input(&outer), Sender::Ui).unwrap_err(),
        IpcError::Schema
    );
    for (sender, op, payload, channel) in [
        ("ui", "next", json!({"extra": 1}), Sender::Ui),
        (
            "ui",
            "move",
            json!({"entry": 1, "direction": "up", "extra": 1}),
            Sender::Ui,
        ),
        (
            "player",
            "playerReport",
            json!({"type":"ready", "extra": 1}),
            Sender::Player,
        ),
        (
            "player",
            "playerReport",
            json!({"type":"started", "entry": 1, "extra": 1}),
            Sender::Player,
        ),
        ("shell", "activate", json!({"extra": 1}), Sender::Shell),
    ] {
        assert_eq!(
            decode(&input(&envelope(sender, op, payload)), channel).unwrap_err(),
            IpcError::Schema
        );
    }
}

#[test]
fn search_debug_shows_only_the_query_byte_length() {
    let query = "é private search";
    let message = envelope("ui", "search", json!({"query": query}));
    let (_, inbound) = decode(&input(&message), Sender::Ui).unwrap();
    assert_eq!(format!("{inbound:?}"), "Search { query_len: 17 }");
}

#[test]
fn collection_requests_carry_only_a_source_and_start_position() {
    let mut payload = json!({"source": {"id":"playlist-id", "kind":"playlist", "title":"<literal>"}, "startAt": 3});
    let run = |payload| {
        decode(
            &input(&envelope("ui", "startCollection", payload)),
            Sender::Ui,
        )
    };
    let (_, message) = run(payload.clone()).unwrap();
    let Inbound::Command(Command::StartCollection {
        source,
        tracks,
        start_at,
    }) = message
    else {
        panic!("expected collection request");
    };
    assert_eq!(start_at, 3);
    assert_eq!(source.title.as_str(), "<literal>");
    assert!(tracks.is_empty());
    let snake_case = json!({"source": payload["source"].clone(), "start_at": 3});
    assert_eq!(run(snake_case).unwrap_err(), IpcError::Schema);
    payload["tracks"] = json!([]);
    assert_eq!(run(payload).unwrap_err(), IpcError::Schema);
}

#[test]
fn typed_player_report_and_tray_action_decode() {
    let msg = envelope(
        "player",
        "playerReport",
        json!({"type":"accepted","rev":4,"entry":3}),
    );
    assert!(matches!(
        decode(&input(&msg), Sender::Player),
        Ok((7, Inbound::PlayerReport(PlayerReport::Accepted { .. })))
    ));
    let msg = envelope("shell", "trayAction", json!({"action":"playPause"}));
    assert!(matches!(
        decode(&input(&msg), Sender::Shell),
        Ok((7, Inbound::TrayAction(TrayActionWire::PlayPause)))
    ));
}

#[test]
fn only_player_configure_serializes_the_secret_and_json_escaping_is_correct() {
    let raw = "quoted\"\\token";
    let token = Secret::new(raw.into());
    let bytes = encode_player_configure(&token).unwrap();
    let body: Value = serde_json::from_slice(&bytes[4..]).unwrap();
    assert_eq!(
        body,
        json!({"op":"configure","payload":{"developerToken":raw}})
    );
    assert_eq!(
        bytes.len() - 4,
        u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize
    );
    let normal = encode(&Outbound::Player(PlayerCommand::Pause)).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&normal[4..]).unwrap(),
        json!({"op":"player","payload":{"type":"pause"}})
    );
    let error = encode(&Outbound::Error {
        code: IpcError::SenderMismatch,
    })
    .unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&error[4..]).unwrap(),
        json!({"op":"error","payload":{"code":"senderMismatch"}})
    );
}

#[test]
fn player_configure_rejects_oversize_developer_token() {
    let oversize = Secret::new("a".repeat(MAX_FRAME_BYTES));
    assert_eq!(
        encode_player_configure(&oversize).unwrap_err(),
        IpcError::TooLarge
    );
}
