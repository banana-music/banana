use super::*;
use banana_core::account::WipeReason;
use banana_core::ids::EntryId;
use banana_core::player::PlayerCommand;
use banana_core::queue::Origin;
use banana_core::session::{Command, QueueSnapshot, Session};
use banana_host::{HostMode, Router};
use banana_ipc::{Inbound, IpcError};
use std::io::Cursor;

const TOGGLE: &[u8] = br#"{"v":1,"id":7,"sender":"ui","op":"togglePlay","payload":{}}"#;

fn tagged(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut bytes = vec![tag];
    bytes.extend_from_slice(&u32::try_from(body.len()).unwrap().to_le_bytes());
    bytes.extend_from_slice(body);
    bytes
}

struct OneByte<R>(R);

impl<R: Read> Read for OneByte<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = buffer.len().min(1);
        self.0.read(&mut buffer[..count])
    }
}

#[test]
fn partial_reads_keep_consecutive_ipc_frames_intact() {
    let first = tagged(1, TOGGLE);
    let second = tagged(
        3,
        br#"{"v":1,"id":8,"sender":"shell","op":"activate","payload":{}}"#,
    );
    let mut input = OneByte(Cursor::new([first.clone(), second.clone()].concat()));
    let ui = read_frame(&mut input).unwrap().unwrap();
    assert_eq!(ui.sender, Sender::Ui);
    assert_eq!(ui.bytes.as_slice(), &first[1..]);
    assert!(matches!(
        banana_ipc::decode(&ui.bytes, ui.sender),
        Ok((7, Inbound::Command(Command::TogglePlay)))
    ));
    let shell = read_frame(&mut input).unwrap().unwrap();
    assert_eq!(shell.sender, Sender::Shell);
    assert_eq!(shell.bytes.as_slice(), &second[1..]);
    assert!(read_frame(&mut input).unwrap().is_none());
}

#[test]
fn framing_rejects_an_oversize_length_without_reading_the_body() {
    let mut frame = vec![1];
    frame.extend_from_slice(
        &u32::try_from(banana_ipc::MAX_FRAME_BYTES + 1)
            .unwrap()
            .to_le_bytes(),
    );
    frame.push(b'x');
    let mut input = Cursor::new(frame);
    assert!(matches!(
        read_frame(&mut input),
        Err(TransportError::Protocol)
    ));
    assert_eq!(input.position(), 5);
}

#[test]
fn bad_tag_and_eof_mid_frame_are_protocol_failures() {
    let frame = tagged(1, TOGGLE);
    for input in [
        &[4_u8][..],
        &frame[..1],
        &frame[..4],
        &frame[..frame.len() - 1],
    ] {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        assert_eq!(
            run(input, &mut stdout, &mut stderr),
            Err(TransportError::Protocol)
        );
        assert!(stdout.is_empty());
        assert_eq!(stderr, b"v0 id=0 sender=shell op=quit bytes=0\n");
    }
}

#[test]
fn player_effects_and_ui_updates_get_distinct_tags_and_unchanged_frames() {
    for (tag, message) in [
        (2, Outbound::Player(PlayerCommand::Pause)),
        (1, Outbound::Snapshot(Session::default().snapshot())),
    ] {
        let mut output = Vec::new();
        write_message(&mut output, &message).unwrap();
        assert_eq!(output[0], tag);
        assert_eq!(output[1..], banana_ipc::encode(&message).unwrap());
    }
}

#[test]
fn channel_mismatch_cannot_relay_to_core_and_ui_commands_get_a_snapshot() {
    let input = [tagged(2, TOGGLE), tagged(1, TOGGLE)].concat();
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    run(input.as_slice(), &mut stdout, &mut stderr).unwrap();

    let mut frames = Cursor::new(stdout);
    let error = read_frame(&mut frames).unwrap().unwrap();
    assert_eq!(error.sender, Sender::Ui);
    assert_eq!(
        error.bytes.as_slice(),
        banana_ipc::encode(&Outbound::Error {
            code: IpcError::SenderMismatch
        })
        .unwrap()
    );
    let snapshot = read_frame(&mut frames).unwrap().unwrap();
    assert_eq!(snapshot.sender, Sender::Ui);
    assert_eq!(
        snapshot.bytes.as_slice(),
        banana_ipc::encode(&Outbound::Snapshot(Session::default().snapshot())).unwrap()
    );
    assert!(read_frame(&mut frames).unwrap().is_none());
    assert_eq!(
        stderr,
        format!("v1 id=7 sender=ui op=togglePlay bytes={}\n", TOGGLE.len()).as_bytes()
    );
}

#[test]
fn authorized_frame_logs_only_validated_metadata() {
    let body = br#"{"v":1,"id":42,"sender":"player","op":"authorized","payload":{"music_user_token":"test-only-credential"}}"#;
    let frame = tagged(2, body);
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    run(frame.as_slice(), &mut stdout, &mut stderr).unwrap();
    assert_eq!(
        stderr,
        format!(
            "v1 id=42 sender=player op=authorized bytes={}\n",
            body.len()
        )
        .as_bytes()
    );
    let response = read_frame(&mut stdout.as_slice()).unwrap().unwrap();
    assert_eq!(response.sender, Sender::Ui);
    assert_eq!(
        response.bytes.as_slice(),
        banana_ipc::encode(&Outbound::Error {
            code: IpcError::NotAllowed
        })
        .unwrap()
    );
}

const TRACK_A: &str = r#"{"identity":{"catalog":"101"},"libraryId":null,"title":"Alpha","artist":"Artist","album":null,"durationMs":1000}"#;
const TRACK_B: &str = r#"{"identity":{"catalog":"102"},"libraryId":null,"title":"Bravo","artist":"Artist","album":null,"durationMs":1000}"#;

/// A decoder-ready frame: 4-byte little-endian length, then the JSON body.
fn wire(sender: &str, id: u32, op: &str, payload: &str) -> Vec<u8> {
    let body =
        format!(r#"{{"v":1,"id":{id},"sender":"{sender}","op":"{op}","payload":{payload}}}"#);
    let mut frame = u32::try_from(body.len()).unwrap().to_le_bytes().to_vec();
    frame.extend_from_slice(body.as_bytes());
    frame
}

fn current_of(outbound: &[Outbound]) -> Option<(EntryId, Origin)> {
    outbound.iter().rev().find_map(|message| match message {
        Outbound::Snapshot(QueueSnapshot::Open {
            current: Some(view),
            ..
        }) => Some((view.entry.id, view.entry.origin.clone())),
        _ => None,
    })
}

fn loads_window(outbound: &[Outbound]) -> bool {
    outbound
        .iter()
        .any(|message| matches!(message, Outbound::Player(PlayerCommand::LoadWindow(_))))
}

#[test]
fn activated_session_play_now_rewrites_source_origin_to_pick() {
    let mut router = Router::new(HostMode::Demo);
    assert_eq!(router.mode(), HostMode::Demo);
    let payload = format!(
        r#"{{"track":{TRACK_A},"origin":{{"source":{{"source":{{"kind":"album","id":"alb1","title":"Album"}},"position":3,"lane_seq":9}}}}}}"#
    );
    let outbound = router.handle(Sender::Ui, &wire("ui", 1, "playNow", &payload));

    assert!(loads_window(&outbound), "no LoadWindow in {outbound:?}");
    let (id, origin) = current_of(&outbound).expect("an open snapshot with a current track");
    assert_eq!(id, EntryId::from_raw(1));
    assert_eq!(origin, Origin::Pick);
}

#[test]
fn router_tick_advances_the_handoff() {
    let mut router = Router::new(HostMode::Demo);
    let now = format!(r#"{{"track":{TRACK_A},"origin":"pick"}}"#);
    router.handle(Sender::Ui, &wire("ui", 1, "playNow", &now));
    let next = format!(r#"{{"track":{TRACK_B}}}"#);
    router.handle(Sender::Ui, &wire("ui", 2, "playNext", &next));
    assert!(router.tick(0).is_empty(), "nothing awaits a handoff yet");

    let ended = router.handle(
        Sender::Player,
        &wire("player", 3, "playerReport", r#"{"type":"ended","entry":1}"#),
    );
    assert!(!ended.is_empty(), "Ended publishes the awaiting state");
    assert_eq!(current_of(&ended).unwrap().0, EntryId::from_raw(1));

    let advanced = router.tick(1_000);
    assert!(loads_window(&advanced), "no LoadWindow in {advanced:?}");
    assert_eq!(current_of(&advanced).unwrap().0, EntryId::from_raw(2));
    assert!(router.tick(2_000).is_empty(), "the handoff happens once");
}

#[test]
fn router_surfaces_wiped_effect_on_sign_out() {
    let mut router = Router::new(HostMode::Demo);
    let outbound = router.handle(Sender::Ui, &wire("ui", 1, "signOut", "{}"));

    assert!(
        matches!(
            outbound.iter().find(|m| matches!(m, Outbound::Snapshot(_))),
            Some(Outbound::Snapshot(QueueSnapshot::Locked { .. }))
        ),
        "no locked snapshot in {outbound:?}"
    );
    assert!(matches!(router.snapshot(), QueueSnapshot::Locked { .. }));
    assert_eq!(router.take_wiped(), vec![WipeReason::SignOut]);
    assert!(router.take_wiped().is_empty(), "take_wiped drains");
}
