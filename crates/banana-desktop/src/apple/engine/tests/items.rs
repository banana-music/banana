use super::*;

#[test]
fn a_new_item_sets_the_target_first_then_one_set_queue_seek_and_play() {
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.player(
        ms(0),
        window(1, Some(slot(1, "a1")), [None, None], true, 30_500),
        &mut helper,
    );
    assert_eq!(
        helper.take(),
        ["target a1 30.5 playing", "setQueue a1", "seek 30.5", "play"]
    );
    // Not playing, from the start: only the queue.
    engine.player(
        ms(10),
        window(2, Some(slot(2, "a2")), [None, None], false, 0),
        &mut helper,
    );
    assert_eq!(helper.take(), ["target a2 0 stopped", "setQueue a2"]);
}

/// Security, PR #57: the wired path never leaves an Apple item to the supervisor's mirror. Every `setQueue` is preceded
/// by a target naming the same item, and no target is ever cleared.
#[test]
fn the_wired_path_never_falls_back_to_the_mirror_for_an_apple_item() {
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    let steps = [
        window(1, Some(slot(1, "a1")), [Some(slot(2, "a2")), None], true, 0),
        PlayerCommand::Pause,
        window(2, Some(slot(2, "a2")), [None, None], true, 5_000),
        window(3, None, [None, None], false, 0),
        PlayerCommand::ResetSession,
        window(4, Some(slot(1, "a1")), [None, None], false, 0),
    ];
    let mut log = Vec::new();
    for (n, step) in steps.into_iter().enumerate() {
        engine.player(ms(n as u64 * 2_000), step, &mut helper);
        log.extend(helper.take());
    }
    assert!(!log.contains(&"target none".to_owned()), "{log:?}");
    for (n, line) in log.iter().enumerate() {
        if let Some(id) = line.strip_prefix("setQueue ") {
            let before = log[..n].iter().rev().find(|l| l.starts_with("target "));
            assert!(
                before.is_some_and(|t| t.starts_with(&format!("target {id} "))),
                "setQueue {id} without its target first: {log:?}"
            );
        }
    }
    assert!(
        !log.iter().any(|l| l == "never"),
        "no helper next or previous"
    );
}

#[test]
fn the_same_item_in_a_newer_window_is_not_reloaded() {
    let (mut engine, mut helper) = playing(0);
    engine.player(
        ms(5_000),
        window(2, Some(slot(1, "a1")), [None, None], true, 40_000),
        &mut helper,
    );
    assert!(helper.take().is_empty(), "no setQueue, no seek");
    engine.player(
        ms(6_000),
        window(3, Some(slot(1, "a1")), [None, None], false, 40_000),
        &mut helper,
    );
    assert!(helper.take().contains(&"pause".to_owned()));
}

#[test]
fn helper_events_become_core_reports_for_the_current_item_only() {
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.player(
        ms(0),
        window(7, Some(slot(1, "a1")), [None, None], true, 0),
        &mut helper,
    );
    // Before the helper names the item, nothing counts.
    assert!(reports(&engine.notice(ms(10), time(1.0), &mut helper)).is_empty());
    assert!(reports(&engine.notice(ms(10), now_playing("other"), &mut helper)).is_empty());
    assert_eq!(
        reports(&engine.notice(ms(20), now_playing("a1"), &mut helper)),
        [PlayerReport::Accepted {
            rev: WindowRev(7),
            entry: entry(1)
        }]
    );
    assert!(
        reports(&engine.notice(ms(20), now_playing("a1"), &mut helper)).is_empty(),
        "once"
    );
    assert_eq!(
        reports(&engine.notice(ms(30), state(Playback::Playing), &mut helper)),
        [PlayerReport::Started { entry: entry(1) }]
    );
    assert_eq!(
        reports(&engine.notice(ms(40), time(12.25), &mut helper)),
        [PlayerReport::Position {
            entry: entry(1),
            position_ms: 12_250
        }]
    );
    assert_eq!(
        reports(&engine.notice(ms(50), state(Playback::Ended), &mut helper)),
        [PlayerReport::Ended { entry: entry(1) }]
    );
    assert!(
        reports(&engine.notice(ms(60), state(Playback::Completed), &mut helper)).is_empty(),
        "ended once"
    );
}

#[test]
fn a_settled_helper_side_pause_reaches_the_core_and_the_target() {
    let (mut engine, mut helper) = playing(0);
    engine.notice(ms(500), time(42.0), &mut helper);
    // A pause right after a command may be MusicKit passing through.
    engine.player(
        ms(10_000),
        PlayerCommand::Seek {
            position_ms: 50_000,
        },
        &mut helper,
    );
    helper.take();
    assert!(reports(&engine.notice(ms(10_100), state(Playback::Paused), &mut helper)).is_empty());
    engine.notice(ms(10_200), state(Playback::Playing), &mut helper);
    // The helper pauses on its own (an audio device went away): the core and the restore target follow (W14).
    let out = engine.notice(ms(20_000), state(Playback::Paused), &mut helper);
    assert!(reports(&out).is_empty(), "it may be the end of the song");
    assert!(reports(&engine.tick(ms(20_000) + END_FOLLOWS / 2, &mut helper)).is_empty());
    let out = engine.tick(ms(20_000) + END_FOLLOWS, &mut helper);
    assert_eq!(
        reports(&out),
        [PlayerReport::Paused {
            entry: entry(1),
            position_ms: 50_000
        }]
    );
    assert_eq!(helper.take(), ["target a1 50 stopped"]);
}

#[test]
fn ended_moves_the_target_to_the_next_apple_item_or_stops_it() {
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.player(
        ms(0),
        window(1, Some(slot(1, "a1")), [Some(slot(2, "a2")), None], true, 0),
        &mut helper,
    );
    engine.notice(ms(10), now_playing("a1"), &mut helper);
    engine.notice(ms(10), time(179.5), &mut helper);
    helper.take();
    engine.notice(ms(20), state(Playback::Ended), &mut helper);
    assert_eq!(
        helper.take(),
        ["target a2 0 playing"],
        "TPROBE6: not the end of the finished item"
    );

    let mut engine = AppleEngine::default();
    engine.player(
        ms(0),
        window(1, Some(slot(1, "a1")), [None, None], true, 0),
        &mut helper,
    );
    engine.notice(ms(10), now_playing("a1"), &mut helper);
    engine.notice(ms(10), time(179.5), &mut helper);
    helper.take();
    engine.notice(ms(20), state(Playback::Ended), &mut helper);
    assert_eq!(
        helper.take(),
        ["target a1 179.5 stopped"],
        "a local item or nothing comes next"
    );
}

/// Repeat one plays the same occurrence again: a helper restart from then on must bring back that song, not the next one.
#[test]
fn a_song_played_again_after_its_end_is_the_one_a_restart_restores() {
    let (mut engine, mut helper) = playing(0);
    engine.player(
        ms(1_000),
        window(2, Some(slot(1, "a1")), [Some(slot(2, "a2")), None], true, 0),
        &mut helper,
    );
    engine.notice(ms(180_000), state(Playback::Ended), &mut helper);
    assert_eq!(helper.take(), ["target a2 0 playing"]);
    // What the core sends for Repeat one.
    engine.player(
        ms(180_010),
        window(
            3,
            Some(slot(1, "a1")),
            [Some(slot(2, "a2")), None],
            true,
            180_000,
        ),
        &mut helper,
    );
    engine.player(
        ms(180_010),
        PlayerCommand::Seek { position_ms: 0 },
        &mut helper,
    );
    engine.player(ms(180_010), PlayerCommand::Play, &mut helper);
    let log = helper.take();
    let target = log.iter().rfind(|line| line.starts_with("target"));
    assert_eq!(
        target.map(String::as_str),
        Some("target a1 0 playing"),
        "{log:?}"
    );
    assert!(
        log.ends_with(&["seek 0".to_owned(), "play".to_owned()]),
        "{log:?}"
    );
}

/// The helper sends its state again after a volume change, and MusicKit reports `ended` for the song and `completed` for the
/// queue. Until the song plays again, that is still the end it was started again after.
#[test]
fn an_old_end_reported_again_before_the_replay_starts_counts_once() {
    let (mut engine, mut helper) = playing(0);
    engine.player(
        ms(1_000),
        window(2, Some(slot(1, "a1")), [Some(slot(2, "a2")), None], true, 0),
        &mut helper,
    );
    let out = engine.notice(ms(180_000), state(Playback::Ended), &mut helper);
    assert_eq!(reports(&out), [PlayerReport::Ended { entry: entry(1) }]);
    engine.player(
        ms(180_010),
        PlayerCommand::Seek { position_ms: 0 },
        &mut helper,
    );
    engine.player(ms(180_010), PlayerCommand::Play, &mut helper);
    helper.take();
    for old in [Playback::Ended, Playback::Seeking, Playback::Completed] {
        let out = engine.notice(ms(180_020), state(old), &mut helper);
        assert!(reports(&out).is_empty(), "{old:?}: {out:?}");
    }
    assert!(helper.take().is_empty(), "the restart target stays");
    let out = engine.notice(ms(180_100), state(Playback::Playing), &mut helper);
    assert_eq!(reports(&out), [PlayerReport::Started { entry: entry(1) }]);
    // The end of the second time counts again.
    let out = engine.notice(ms(360_000), state(Playback::Ended), &mut helper);
    assert_eq!(reports(&out), [PlayerReport::Ended { entry: entry(1) }]);
}

/// What MusicKit reported at the end of a song and when the song was started again, recorded from the real player.
const END: [Playback; 4] = [
    Playback::Paused,
    Playback::Paused,
    Playback::Ended,
    Playback::Stopped,
];
const AGAIN: [Playback; 7] = [
    Playback::Stopped,
    Playback::Stopped,
    Playback::Playing,
    Playback::Waiting,
    Playback::Loading,
    Playback::Playing,
    Playback::Playing,
];

#[test]
fn the_pause_that_the_player_reports_at_the_end_of_a_song_is_no_pause() {
    let (mut engine, mut helper) = playing(0);
    let mut seen = Vec::new();
    for at_the_end in END {
        seen.extend(reports(&engine.notice(
            ms(180_000),
            state(at_the_end),
            &mut helper,
        )));
    }
    seen.extend(reports(&engine.tick(ms(181_000), &mut helper)));
    assert_eq!(seen, [PlayerReport::Ended { entry: entry(1) }]);
}

/// The real queue and the real engine. Before, the song played again while Banana showed it paused, and the sleep timer had
/// nothing to pause.
#[test]
fn repeat_one_goes_on_playing_and_can_be_paused_at_once() {
    use banana_core::{queue::RepeatMode, session::Command, session::QueueSnapshot};
    use banana_host::{AppleRequest, HostMode, Router};
    use banana_ipc::Inbound;

    struct World(Router, AppleEngine, FakeHelper);
    impl World {
        fn pass_on(&mut self, now: u64, out: Vec<EngineOut>) {
            for out in out {
                if let EngineOut::Event(event) = out {
                    self.0.apple_event(event);
                }
            }
            self.0.advance_stream_fade(now);
            for request in self.0.take_apple_requests() {
                if let AppleRequest::Player(command) = request {
                    let out = self.1.player(ms(now), command, &mut self.2);
                    self.pass_on(now, out);
                }
            }
        }
        fn command(&mut self, now: u64, command: Command) {
            self.0.relay(Inbound::Command(command));
            self.pass_on(now, Vec::new());
        }
        fn says(&mut self, now: u64, notice: Notice) {
            let out = self.1.notice(ms(now), notice, &mut self.2);
            self.pass_on(now, out);
            let out = self.1.tick(ms(now), &mut self.2);
            self.pass_on(now, out);
        }
        fn plays(&self) -> bool {
            matches!(self.0.snapshot(), QueueSnapshot::Open { playing: true, .. })
        }
    }

    let track = slot(1, "101").track;
    let mut router = Router::new(HostMode::Local);
    assert!(router.start_apple_route());
    router.apple_event(AppleEvent::Tracks(vec![track.clone()]));
    let mut world = World(router, AppleEngine::default(), FakeHelper::default());
    let origin = banana_core::queue::Origin::Pick;
    world.command(0, Command::PlayNow { track, origin });
    let mode = RepeatMode::One;
    world.command(0, Command::SetRepeat { mode });
    world.says(500, now_playing("101"));
    world.says(1_000, state(Playback::Playing));
    assert!(world.plays());
    for round in 1..=2 {
        let end = round * 181_000;
        world.2.take();
        for at_the_end in END {
            world.says(end, state(at_the_end));
        }
        assert_eq!(
            world.2.take().last().map(String::as_str),
            Some("play"),
            "round {round}"
        );
        world.says(end + 20, now_playing("101"));
        for (step, again) in (0..).zip(AGAIN) {
            world.says(end + 20 + step * 200, state(again));
        }
        assert!(world.plays(), "round {round}");
    }
    // One press, and the sleep timer does the same.
    world.command(364_000, Command::TogglePlay);
    assert!(!world.plays());
    assert!(world.2.take().contains(&"pause".to_owned()));
}
