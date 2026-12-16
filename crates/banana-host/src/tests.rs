use super::*;
use banana_core::account::{AccountMatch, WipeReason};
use banana_core::ids::EntryId;
use banana_core::player::PlayerCommand;
use banana_core::queue::Origin;
use banana_core::session::{AccountEvent, Command, Input, QueueSnapshot, Session};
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
    let mut session = Session::default();
    session.handle(Input::Account(AccountEvent::Reauthorized {
        result: AccountMatch::Confirmed,
    }));
    assert_eq!(
        snapshot.bytes.as_slice(),
        banana_ipc::encode(&Outbound::Snapshot(session.snapshot())).unwrap()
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

#[test]
fn stdio_routes_to_the_external_player_and_stops_on_shell_quit() {
    let play = format!(
        r#"{{"v":1,"id":1,"sender":"ui","op":"playNow","payload":{{"track":{TRACK_A},"origin":"pick"}}}}"#
    );
    let quit = br#"{"v":1,"id":2,"sender":"shell","op":"quit","payload":{}}"#;
    let input = [
        tagged(1, play.as_bytes()),
        tagged(3, quit),
        tagged(1, TOGGLE),
    ]
    .concat();
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    run(input.as_slice(), &mut stdout, &mut stderr).unwrap();

    let mut frames = stdout.as_slice();
    let mut has_player_frame = false;
    while let Some(frame) = read_frame(&mut frames).unwrap() {
        has_player_frame |= frame.sender == Sender::Player;
    }
    assert!(
        has_player_frame,
        "stdio did not send an external player frame"
    );
    assert_eq!(
        stderr,
        format!(
            "v1 id=1 sender=ui op=playNow bytes={}\nv1 id=2 sender=shell op=quit bytes={}\n",
            play.len(),
            quit.len()
        )
        .as_bytes()
    );
}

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
    let mut router = Router::new(HostMode::HeadlessTest);
    assert_eq!(router.mode(), HostMode::HeadlessTest);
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
    let mut router = Router::new(HostMode::HeadlessTest);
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

// Demo mode: catalog, fake engine and tray mapping.

const GOLDEN_HOUR: &str =
    r#"{"source":{"kind":"playlist","id":"pl.golden-hour","title":"Golden Hour"},"startAt":0}"#;

struct Open {
    current: Option<u64>,
    playing: bool,
    position_ms: u32,
    lane: usize,
    lane_source: Option<String>,
}

fn last_open(outbound: &[Outbound]) -> Option<Open> {
    outbound.iter().rev().find_map(|message| match message {
        Outbound::Snapshot(snapshot) => open_of(snapshot),
        _ => None,
    })
}

fn open_of(snapshot: &QueueSnapshot) -> Option<Open> {
    match snapshot {
        QueueSnapshot::Open {
            current,
            playing,
            position_ms,
            lane,
            lane_source,
            ..
        } => Some(Open {
            current: current.as_ref().map(|view| view.entry.id.get()),
            playing: *playing,
            position_ms: *position_ms,
            lane: lane.len(),
            lane_source: lane_source.as_ref().map(|s| s.id.as_str().to_owned()),
        }),
        QueueSnapshot::Locked { .. } => None,
    }
}

fn state(router: &Router) -> Open {
    open_of(&router.snapshot()).expect("demo session is open")
}

fn no_player(outbound: &[Outbound]) -> bool {
    !outbound.iter().any(|m| matches!(m, Outbound::Player(_)))
}

fn error_code(outbound: &[Outbound]) -> Option<IpcError> {
    match outbound {
        [Outbound::Error { code }] => Some(*code),
        _ => None,
    }
}

/// Ticks in 250 ms steps from `from_ms` up to and including `to_ms`.
fn tick_range(router: &mut Router, from_ms: u64, to_ms: u64) -> Vec<Outbound> {
    let mut all = Vec::new();
    let mut now = from_ms;
    while now <= to_ms {
        all.extend(router.tick(now));
        now += 250;
    }
    all
}

fn tray(router: &mut Router, id: u32, action: &str) -> Vec<Outbound> {
    router.handle(
        Sender::Shell,
        &wire(
            "shell",
            id,
            "trayAction",
            &format!(r#"{{"action":"{action}"}}"#),
        ),
    )
}

/// Plays A (1 s long), then queues B (1 s long) as the next pick.
fn demo_with_two_picks() -> (Router, Vec<Outbound>) {
    let mut router = Router::new(HostMode::Demo);
    let mut all = router.handle(
        Sender::Ui,
        &wire(
            "ui",
            1,
            "playNow",
            &format!(r#"{{"track":{TRACK_A},"origin":"pick"}}"#),
        ),
    );
    all.extend(router.handle(
        Sender::Ui,
        &wire("ui", 2, "playNext", &format!(r#"{{"track":{TRACK_B}}}"#)),
    ));
    (router, all)
}

#[test]
fn demo_search_returns_both_harbor_tracks_under_the_envelope_id() {
    let mut router = Router::new(HostMode::Demo);
    let outbound = router.handle(
        Sender::Ui,
        &wire("ui", 41, "search", r#"{"query":"harbor"}"#),
    );
    match outbound.as_slice() {
        [Outbound::SearchResults { query_id, tracks }] => {
            assert_eq!(*query_id, 41);
            let titles: Vec<&str> = tracks.iter().map(|t| t.title.as_str()).collect();
            assert_eq!(titles.len(), 2, "{titles:?}");
            assert!(titles.contains(&"Harbor") && titles.contains(&"Harbor (Live)"));
        }
        other => panic!("expected search results, got {other:?}"),
    }
}

#[test]
fn search_over_the_query_bound_is_a_bounds_error() {
    let mut router = Router::new(HostMode::Demo);
    let long = "h".repeat(banana_ipc::MAX_QUERY_BYTES + 1);
    let outbound = router.handle(
        Sender::Ui,
        &wire("ui", 3, "search", &format!(r#"{{"query":"{long}"}}"#)),
    );
    assert_eq!(error_code(&outbound), Some(IpcError::Bounds));
}

#[test]
fn demo_start_collection_opens_the_golden_hour_lane_with_nine_tracks() {
    let mut router = Router::new(HostMode::Demo);
    let outbound = router.handle(Sender::Ui, &wire("ui", 5, "startCollection", GOLDEN_HOUR));
    assert!(no_player(&outbound), "{outbound:?}");
    let open = last_open(&outbound).expect("an open snapshot");
    assert_eq!(open.lane_source.as_deref(), Some("pl.golden-hour"));
    assert_eq!(usize::from(open.current.is_some()) + open.lane, 9);
    assert!(open.playing);
}

#[test]
fn demo_unknown_collection_is_not_allowed_and_leaves_the_queue_alone() {
    let mut router = Router::new(HostMode::Demo);
    let outbound = router.handle(
        Sender::Ui,
        &wire(
            "ui",
            6,
            "startCollection",
            r#"{"source":{"kind":"playlist","id":"pl.missing","title":"Missing"},"startAt":0}"#,
        ),
    );
    assert_eq!(error_code(&outbound), Some(IpcError::NotAllowed));
    assert_eq!(state(&router).current, None);
}

#[test]
fn demo_scripted_run_never_emits_player_commands_and_the_engine_drives_state() {
    let (mut router, mut all) = demo_with_two_picks();
    all.extend(tick_range(&mut router, 0, 500));
    let playing = state(&router);
    assert!(playing.playing);
    assert!(playing.position_ms > 0, "position stays at 0");

    for (id, op) in [
        (10, "next"),
        (11, "previous"),
        (12, "togglePlay"),
        (13, "togglePlay"),
    ] {
        all.extend(router.handle(Sender::Ui, &wire("ui", id, op, "{}")));
        // 100 ms steps keep each 1 s fixture track from running out.
        let now = 500 + u64::from(id - 9) * 100;
        all.extend(router.tick(now));
        let after = state(&router);
        if op == "next" {
            assert_eq!(after.current, Some(2), "next did not move to B");
        }
        if op == "previous" {
            assert_eq!(after.current, Some(1), "previous did not return to A");
        }
    }
    assert!(no_player(&all), "Outbound::Player leaked: {all:?}");
    let last = state(&router);
    assert!(last.playing);
    assert!(last.position_ms > 0, "position did not move after resume");
}

#[test]
fn demo_tick_moves_position_and_pause_holds_it() {
    let mut router = Router::new(HostMode::Demo);
    router.handle(Sender::Ui, &wire("ui", 1, "playNow", r#"{"track":{"identity":{"catalog":"c001"},"libraryId":null,"title":"Low Tide","artist":"North Hall","album":"Shoreline","durationMs":222000},"origin":"pick"}"#));
    tick_range(&mut router, 0, 1_000);
    let first = state(&router).position_ms;
    tick_range(&mut router, 1_250, 2_000);
    let second = state(&router).position_ms;
    assert!(first > 0 && second > first, "{first} then {second}");

    router.handle(Sender::Ui, &wire("ui", 2, "togglePlay", "{}"));
    let paused = state(&router);
    assert!(!paused.playing);
    tick_range(&mut router, 2_250, 4_000);
    assert_eq!(state(&router).position_ms, paused.position_ms);
}

#[test]
fn demo_track_auto_advances_at_its_end() {
    let (mut router, _) = demo_with_two_picks();
    assert_eq!(state(&router).current, Some(1));
    let outbound = tick_range(&mut router, 0, 2_000);
    assert!(no_player(&outbound));
    let after = state(&router);
    assert_eq!(after.current, Some(2), "B did not take over");
}

#[test]
fn demo_tick_gap_is_capped_at_five_seconds() {
    let mut router = Router::new(HostMode::Demo);
    router.handle(Sender::Ui, &wire("ui", 1, "playNow", r#"{"track":{"identity":{"catalog":"c001"},"libraryId":null,"title":"Low Tide","artist":"North Hall","album":"Shoreline","durationMs":222000},"origin":"pick"}"#));
    router.tick(0);
    router.tick(60_000);
    let position = state(&router).position_ms;
    assert!(position > 0 && position <= 5_000, "{position}");
}

#[test]
fn demo_tray_play_pause_next_previous_and_show_window() {
    let (mut router, _) = demo_with_two_picks();
    tick_range(&mut router, 0, 500);

    let paused = tray(&mut router, 20, "playPause");
    assert!(!last_open(&paused).expect("a snapshot").playing);
    let resumed = tray(&mut router, 21, "playPause");
    assert!(last_open(&resumed).expect("a snapshot").playing);

    tray(&mut router, 22, "next");
    assert_eq!(state(&router).current, Some(2));
    tray(&mut router, 23, "previous");
    assert_eq!(state(&router).current, Some(1));

    let shown = tray(&mut router, 24, "showWindow");
    assert!(
        matches!(shown.as_slice(), [Outbound::Snapshot(_)]),
        "{shown:?}"
    );
    assert!(no_player(&shown));
}

#[test]
fn demo_tray_quit_sets_quit_requested_and_shell_quit_does_too() {
    let mut router = Router::new(HostMode::Demo);
    assert!(!router.quit_requested());
    assert!(tray(&mut router, 30, "quit").is_empty());
    assert!(router.quit_requested());

    let mut shell = Router::new(HostMode::Demo);
    assert!(shell.relay(Inbound::Quit).is_empty());
    assert!(shell.quit_requested());
}

#[test]
fn demo_catalog_errors_map_to_not_allowed_and_are_logged_by_name() {
    let mut catalog = banana_api::MockAppleCatalog::demo();
    catalog.fail_next(banana_api::ApiError::Offline);
    catalog.fail_next(banana_api::ApiError::Server { status: 503 });
    let mut router = Router::with_demo_fixtures(catalog, banana_playback::FakeScript::default());

    let search = router.handle(
        Sender::Ui,
        &wire("ui", 1, "search", r#"{"query":"harbor"}"#),
    );
    assert_eq!(error_code(&search), Some(IpcError::NotAllowed));
    let lane = router.handle(Sender::Ui, &wire("ui", 2, "startCollection", GOLDEN_HOUR));
    assert_eq!(error_code(&lane), Some(IpcError::NotAllowed));
    assert_eq!(state(&router).current, None);
    let log = router.drain_log();
    assert_eq!(log.len(), 2, "{log:?}");
    assert!(log.iter().all(|line| !line.contains("harbor")), "{log:?}");

    let retry = router.handle(
        Sender::Ui,
        &wire("ui", 3, "search", r#"{"query":"harbor"}"#),
    );
    assert!(matches!(
        retry.as_slice(),
        [Outbound::SearchResults { query_id: 3, .. }]
    ));
}

#[test]
fn demo_play_now_still_rewrites_the_origin_to_pick_without_player_output() {
    let mut router = Router::new(HostMode::Demo);
    let payload = format!(
        r#"{{"track":{TRACK_A},"origin":{{"source":{{"source":{{"kind":"album","id":"alb1","title":"Album"}},"position":3,"lane_seq":9}}}}}}"#
    );
    let outbound = router.handle(Sender::Ui, &wire("ui", 1, "playNow", &payload));
    assert!(no_player(&outbound), "{outbound:?}");
    let (id, origin) = current_of(&outbound).expect("an open snapshot with a current track");
    assert_eq!(id, EntryId::from_raw(1));
    assert_eq!(origin, Origin::Pick);
}

#[test]
fn relay_without_an_envelope_uses_query_id_zero() {
    let mut router = Router::new(HostMode::Demo);
    let outbound = router.relay(Inbound::Search {
        query: "harbor".to_owned(),
    });
    assert!(matches!(
        outbound.as_slice(),
        [Outbound::SearchResults { query_id: 0, .. }]
    ));
    let with_id = router.relay_with_id(
        9,
        Inbound::Search {
            query: "harbor".to_owned(),
        },
    );
    assert!(matches!(
        with_id.as_slice(),
        [Outbound::SearchResults { query_id: 9, .. }]
    ));
}

#[test]
fn diagnostics_stay_not_allowed_in_every_mode() {
    for mode in [HostMode::Demo, HostMode::HeadlessTest, HostMode::Live] {
        let mut router = Router::new(mode);
        assert_eq!(
            error_code(&router.relay(Inbound::RequestDiagnostics)),
            Some(IpcError::NotAllowed),
            "{mode:?}"
        );
    }
}

#[test]
fn headless_test_mode_keeps_search_and_tray_not_allowed() {
    let mut router = Router::new(HostMode::HeadlessTest);
    let search = router.handle(
        Sender::Ui,
        &wire("ui", 1, "search", r#"{"query":"harbor"}"#),
    );
    assert_eq!(error_code(&search), Some(IpcError::NotAllowed));
    assert_eq!(
        error_code(&tray(&mut router, 2, "playPause")),
        Some(IpcError::NotAllowed)
    );
}

#[test]
fn router_is_send() {
    fn assert_send<T: Send>() {}
    assert_send::<Router>();
}

#[test]
fn live_mode_keeps_search_and_tray_not_allowed() {
    let mut router = Router::new(HostMode::Live);
    let search = router.handle(
        Sender::Ui,
        &wire("ui", 1, "search", r#"{"query":"harbor"}"#),
    );
    assert_eq!(error_code(&search), Some(IpcError::NotAllowed));
    for action in ["playPause", "next", "previous", "showWindow", "quit"] {
        assert_eq!(
            error_code(&tray(&mut router, 2, action)),
            Some(IpcError::NotAllowed)
        );
    }
}

#[test]
fn only_demo_serves_a_valid_bounded_library() {
    let request = wire("ui", 45, "requestLibrary", "{}");
    for mode in [HostMode::HeadlessTest, HostMode::Live] {
        let reply = Router::new(mode).handle(Sender::Ui, &request);
        assert_eq!(error_code(&reply), Some(IpcError::NotAllowed));
    }

    let reply = Router::new(HostMode::Demo).handle(Sender::Ui, &request);
    let [message @ Outbound::Library(library)] = reply.as_slice() else {
        panic!("expected library, got {reply:?}");
    };
    let frame = banana_ipc::encode(message).unwrap();
    let body = &frame[4..];
    assert!(body.len() < 48 * 1024 && body.len() < banana_ipc::MAX_FRAME_BYTES);
    let json: serde_json::Value = serde_json::from_slice(body).unwrap();
    assert_eq!(json["op"], "library");
    assert_eq!(json["payload"]["demo"], true);
    assert_eq!(json["payload"]["songs"][0]["durationMs"], 222_000);
    assert_eq!(json["payload"]["albums"][0]["artistId"], "ar.north-hall");
    assert_eq!(json["payload"]["albums"][0]["songIds"][0], "c001");
    assert!(json["payload"].get("seed").is_none());

    let has_artist = |id: &str| library.artists.iter().any(|artist| artist.id == id);
    let find_song = |id: &str| library.songs.iter().find(|song| song.id == id);
    let check_colour = |value: &str| {
        assert_eq!(value.len(), 7, "{value}");
        assert!(value.starts_with('#'), "{value}");
        assert!(
            value.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit),
            "{value}"
        );
    };
    let check_cover = |cover: &[String]| {
        let count = match cover[0].as_str() {
            "bands" => 5,
            "sunset" | "arch" | "orb" | "slope" => 4,
            kind => panic!("unsupported cover kind: {kind}"),
        };
        assert_eq!(cover.len(), count);
        for colour in &cover[1..] {
            check_colour(colour);
        }
    };
    for artist in &library.artists {
        for colour in &artist.avatar {
            check_colour(colour);
        }
        if let Some(banner) = &artist.banner {
            for colour in [&banner.sky, &banner.sun, &banner.hill] {
                check_colour(colour);
            }
        }
    }
    for (artist, related) in &library.related {
        assert!(has_artist(artist));
        assert!(related.iter().all(|id| has_artist(id) && id != artist));
    }
    for album in &library.albums {
        assert!(album.collection);
        assert!(has_artist(&album.artist_id));
        check_cover(&album.cover);
        for id in &album.song_ids {
            let song = find_song(id).unwrap();
            assert_eq!(song.album_id, album.id);
            assert_eq!(song.artist_id, album.artist_id);
        }
    }
    for song in &library.songs {
        assert!(has_artist(&song.artist_id));
        assert!(
            library
                .albums
                .iter()
                .any(|album| { album.id == song.album_id && album.song_ids.contains(&song.id) })
        );
    }
    for playlist in &library.playlists {
        check_cover(&playlist.cover);
        assert!(playlist.song_ids.iter().all(|id| find_song(id).is_some()));
    }
}

#[test]
fn demo_starts_an_album_in_library_order() {
    let mut router = Router::new(HostMode::Demo);
    let reply = router.handle(
        Sender::Ui,
        &wire(
            "ui",
            46,
            "startCollection",
            r#"{"source":{"kind":"album","id":"al.shoreline","title":"Shoreline"},"startAt":0}"#,
        ),
    );
    let snapshot = reply.iter().rev().find_map(|message| match message {
        Outbound::Snapshot(QueueSnapshot::Open {
            current: Some(current),
            lane,
            ..
        }) => Some((current, lane)),
        _ => None,
    });
    let (current, lane) = snapshot.expect("album should be playing");
    assert_eq!(current.entry.track.title.as_str(), "Low Tide");
    assert_eq!(lane.len(), 6);
    assert_eq!(lane[0].entry.track.title.as_str(), "Salt Lines");
}

#[test]
fn demo_search_includes_library_tracks_and_deduplicates_catalog_hits() {
    let mut router = Router::new(HostMode::Demo);
    for (query, expected) in [
        ("bReAkWaTeR", vec!["d102", "d111"]),
        ("harbor", vec!["c003", "c007"]),
    ] {
        let reply = router.handle(
            Sender::Ui,
            &wire(
                "ui",
                47,
                "search",
                &serde_json::json!({"query": query}).to_string(),
            ),
        );
        let [
            Outbound::SearchResults {
                query_id: 47,
                tracks,
            },
        ] = reply.as_slice()
        else {
            panic!("expected search results, got {reply:?}");
        };
        let mut ids: Vec<_> = tracks
            .iter()
            .map(|track| match &track.identity {
                banana_core::ids::TrackIdentity::Catalog(id) => id.as_str(),
                identity @ (banana_core::ids::TrackIdentity::LibraryUpload(_)
                | banana_core::ids::TrackIdentity::Local(_)) => {
                    panic!("unexpected identity: {identity:?}")
                }
            })
            .collect();
        ids.sort_unstable();
        assert_eq!(ids, expected);
    }
}

fn settings_of(reply: &[Outbound]) -> serde_json::Value {
    let [message @ Outbound::Settings(_)] = reply else {
        panic!("expected one settings message, got {reply:?}");
    };
    let frame = banana_ipc::encode(message).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&frame[4..]).unwrap();
    assert_eq!(json["op"], "settings");
    json["payload"].clone()
}

#[test]
fn request_settings_answers_the_authoritative_snapshot_in_every_mode() {
    let request = wire("ui", 50, "requestSettings", "{}");
    for mode in [HostMode::Demo, HostMode::HeadlessTest, HostMode::Live] {
        let mut router = Router::new(mode);
        let settings = settings_of(&router.handle(Sender::Ui, &request));
        assert_eq!(
            settings,
            serde_json::json!({
                "mode": "demo",
                "keepInTray": true,
                "mediaKeys": true,
                "locked": ["openAtStartup", "discord", "autoUpdate"],
                "folders": [],
                "scan": {"state": "idle", "songs": 0,
                         "skipped": {"unsupported": 0, "unreadable": 0, "overCap": 0}}
            }),
            "{mode:?}"
        );
        // Asking changes nothing and saves nothing.
        assert!(router.take_prefs_to_save().is_none());
    }
}

#[test]
fn set_setting_updates_replies_with_the_new_snapshot_and_marks_one_save() {
    let mut router = Router::new(HostMode::Demo);
    let off = |key: &str| {
        wire(
            "ui",
            51,
            "setSetting",
            &format!(r#"{{"key":"{key}","value":false}}"#),
        )
    };

    let settings = settings_of(&router.handle(Sender::Ui, &off("keepInTray")));
    assert_eq!(settings["keepInTray"], false);
    assert_eq!(settings["mediaKeys"], true);
    let saved = router.take_prefs_to_save().expect("a change is saved");
    assert!(!saved.close_to_tray && saved.media_keys);
    assert!(router.take_prefs_to_save().is_none(), "one save per change");

    let settings = settings_of(&router.handle(Sender::Ui, &off("mediaKeys")));
    assert_eq!(
        (
            settings["keepInTray"].clone(),
            settings["mediaKeys"].clone()
        ),
        (false.into(), false.into())
    );
    let saved = router.take_prefs_to_save().expect("second change is saved");
    assert!(!saved.close_to_tray && !saved.media_keys);

    // Setting the same value again answers but does not ask for another save.
    let settings = settings_of(&router.handle(Sender::Ui, &off("mediaKeys")));
    assert_eq!(settings["mediaKeys"], false);
    assert!(router.take_prefs_to_save().is_none());

    // The router also stays out of the queue: a setting never emits a snapshot.
    let on = wire(
        "ui",
        52,
        "setSetting",
        r#"{"key":"keepInTray","value":true}"#,
    );
    let reply = router.handle(Sender::Ui, &on);
    assert!(matches!(reply.as_slice(), [Outbound::Settings(_)]));
    assert!(router.preferences().close_to_tray);
}

#[test]
fn set_setting_works_in_every_mode_and_rejects_locked_keys_and_other_senders() {
    for mode in [HostMode::Demo, HostMode::HeadlessTest, HostMode::Live] {
        let mut router = Router::new(mode);
        let ok = wire(
            "ui",
            53,
            "setSetting",
            r#"{"key":"mediaKeys","value":false}"#,
        );
        assert_eq!(
            settings_of(&router.handle(Sender::Ui, &ok))["mediaKeys"],
            false
        );
        assert!(router.take_prefs_to_save().is_some());

        for key in ["openAtStartup", "discord", "autoUpdate", "volume"] {
            let bad = wire(
                "ui",
                54,
                "setSetting",
                &format!(r#"{{"key":"{key}","value":true}}"#),
            );
            assert_eq!(
                error_code(&router.handle(Sender::Ui, &bad)),
                Some(IpcError::Schema),
                "{key}"
            );
        }
        for (name, sender) in [("player", Sender::Player), ("shell", Sender::Shell)] {
            for op in ["setSetting", "requestSettings"] {
                let frame = wire(name, 55, op, r#"{"key":"keepInTray","value":false}"#);
                assert_eq!(
                    error_code(&router.handle(sender, &frame)),
                    Some(IpcError::NotAllowed),
                    "{name} {op}"
                );
            }
        }
        // None of the rejected frames changed or dirtied anything.
        assert!(router.take_prefs_to_save().is_none());
        assert!(router.preferences().close_to_tray);
    }
}

#[test]
fn loaded_preferences_show_in_the_snapshot_without_being_saved_back() {
    let mut router = Router::new(HostMode::Demo);
    router.set_preferences(banana_store::Preferences {
        close_to_tray: false,
        media_keys: false,
        ..banana_store::Preferences::default()
    });
    assert!(router.take_prefs_to_save().is_none());
    let settings =
        settings_of(&router.handle(Sender::Ui, &wire("ui", 56, "requestSettings", "{}")));
    assert_eq!(
        (
            settings["keepInTray"].clone(),
            settings["mediaKeys"].clone()
        ),
        (false.into(), false.into())
    );
}
