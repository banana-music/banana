use super::*;

/// Sol finding 2: a refused play shows the item paused and tells the page; an unknown id only logs.
#[test]
fn a_refused_play_is_a_calm_failure_and_shows_the_item_paused() {
    let (mut engine, mut helper) = playing(0);
    engine.player(ms(5_000), PlayerCommand::Pause, &mut helper);
    engine.player(ms(6_000), PlayerCommand::Play, &mut helper);
    let play = helper.last_id;
    helper.take();
    let out = engine.notice(ms(6_100), dropped(play, DropReason::Busy), &mut helper);
    assert_eq!(failed_commands(&out), [true]);
    assert_eq!(
        reports(&out),
        [PlayerReport::Paused {
            entry: entry(1),
            position_ms: 0
        }]
    );
    assert_eq!(helper.take(), ["target a1 0 stopped"]);
    // A refusal nobody sent from here (a catalog read, say) is only logged.
    let out = engine.notice(ms(6_200), dropped(999, DropReason::NotReady), &mut helper);
    assert!(
        failed_commands(&out).is_empty() && reports(&out).is_empty(),
        "{out:?}"
    );
}

/// Sol finding 2: a refused pause is sent again, a few times at most, so the music does stop.
#[test]
fn a_refused_pause_is_sent_again_until_it_goes_through() {
    let (mut engine, mut helper) = playing(0);
    engine.player(ms(5_000), PlayerCommand::Pause, &mut helper);
    helper.take();
    let mut now = ms(5_000);
    for _ in 0..PAUSE_RETRIES {
        let out = engine.notice(now, dropped(helper.last_id, DropReason::Busy), &mut helper);
        assert_eq!(failed_commands(&out), [true]);
        assert!(engine.tick(now + PAUSE_RETRY / 2, &mut helper).is_empty());
        assert!(helper.take().is_empty(), "not before the retry time");
        now += PAUSE_RETRY;
        engine.tick(now, &mut helper);
        assert_eq!(helper.take(), ["pause"]);
    }
    // The limit is reached: the next refusal is reported, not retried.
    engine.notice(
        now,
        dropped(helper.last_id, DropReason::Unwritable),
        &mut helper,
    );
    engine.tick(now + PAUSE_RETRY * 4, &mut helper);
    assert!(helper.take().is_empty());
    // While the helper is not ready the restore keeps the pause: no retry. A play in between cancels a retry.
    let (mut engine, mut helper) = playing(0);
    engine.player(ms(5_000), PlayerCommand::Pause, &mut helper);
    engine.notice(
        ms(5_000),
        dropped(helper.last_id, DropReason::NotReady),
        &mut helper,
    );
    engine.tick(ms(9_000), &mut helper);
    assert_eq!(helper.take(), ["pause", "target a1 0 stopped"]);
    engine.player(ms(10_000), PlayerCommand::Pause, &mut helper);
    engine.notice(
        ms(10_000),
        dropped(helper.last_id, DropReason::Busy),
        &mut helper,
    );
    engine.player(ms(10_100), PlayerCommand::Play, &mut helper);
    helper.take();
    engine.tick(ms(12_000), &mut helper);
    assert!(helper.take().is_empty(), "the user wants music again");
}

/// Sol finding 1: a time report from before a seek must not move the core or the restore target back.
#[test]
fn a_report_from_before_the_newest_seek_does_not_undo_it() {
    let (mut engine, mut helper) = playing(0);
    engine.player(
        ms(5_000),
        PlayerCommand::Seek {
            position_ms: 42_000,
        },
        &mut helper,
    );
    let out = engine.notice(ms(5_100), time(2.0), &mut helper);
    assert!(
        reports(&out).is_empty(),
        "the old position is not reported: {out:?}"
    );
    engine.player(ms(5_200), PlayerCommand::Pause, &mut helper);
    assert_eq!(
        helper.take(),
        ["seek 42", "pause", "target a1 42 stopped"],
        "the target keeps the seek position"
    );
    // A report near the seek shows it landed; reports are followed again from then on.
    let out = engine.notice(ms(5_300), time(42.5), &mut helper);
    assert_eq!(
        reports(&out),
        [PlayerReport::Position {
            entry: entry(1),
            position_ms: 42_500
        }]
    );
    let out = engine.notice(ms(5_400), time(3.0), &mut helper);
    assert_eq!(reports(&out).len(), 1);
    // A seek that never shows up stops holding reports back after the settle window.
    let (mut engine, mut helper) = playing(0);
    engine.player(
        ms(5_000),
        PlayerCommand::Seek {
            position_ms: 42_000,
        },
        &mut helper,
    );
    let late = ms(5_000) + SEEK_SETTLE;
    assert_eq!(
        reports(&engine.notice(late, time(2.0), &mut helper)).len(),
        1
    );
}

#[test]
fn a_seek_soon_after_sound_came_waits_for_four_seconds_of_it_and_goes_as_much_further() {
    let seeks = |helper: &mut FakeHelper| {
        helper
            .take()
            .into_iter()
            .filter(|line| line.starts_with("seek") || line.starts_with("setQueue"))
            .collect::<Vec<_>>()
    };
    let seek = |engine: &mut AppleEngine, helper: &mut FakeHelper, at: u64, s: u32| {
        engine.player(
            ms(at),
            PlayerCommand::Seek {
                position_ms: s * 1_000,
            },
            helper,
        );
    };
    // Sound since 1 s after loading: a seek at 3 s waits until 5 s, and the song played 2 s meanwhile.
    let (mut engine, mut helper) = playing(0);
    engine.notice(ms(0), state(Playback::Loading), &mut helper);
    engine.notice(ms(1_000), state(Playback::Playing), &mut helper);
    helper.take();
    seek(&mut engine, &mut helper, 3_000, 6);
    engine.tick(ms(4_900), &mut helper);
    assert!(seeks(&mut helper).is_empty());
    engine.tick(ms(5_000), &mut helper);
    assert_eq!(seeks(&mut helper), ["seek 8"]);
    // Its own report counts as landed.
    assert_eq!(
        reports(&engine.notice(ms(5_300), time(8.05), &mut helper)),
        [PlayerReport::Position {
            entry: entry(1),
            position_ms: 8_050
        }]
    );

    // Waiting for sound mid-song: no time passes in the song until the sound is back, and never more than eight seconds.
    let (mut engine, mut helper) = playing(0);
    engine.notice(ms(9_000), state(Playback::Waiting), &mut helper);
    seek(&mut engine, &mut helper, 9_100, 30);
    engine.notice(ms(10_000), state(Playback::Playing), &mut helper);
    engine.tick(ms(13_900), &mut helper);
    assert!(seeks(&mut helper).is_empty());
    engine.tick(ms(14_000), &mut helper);
    assert_eq!(seeks(&mut helper), ["seek 34"]);
    let (mut engine, mut helper) = playing(0);
    engine.notice(ms(9_000), state(Playback::Waiting), &mut helper);
    seek(&mut engine, &mut helper, 9_100, 30);
    engine.tick(ms(17_000), &mut helper);
    assert!(seeks(&mut helper).is_empty());
    engine.tick(ms(17_100), &mut helper);
    assert_eq!(seeks(&mut helper), ["seek 30"], "never waits for ever");

    // Playing for a while, resumed after a pause, or playing on after a seek: at once.
    let (mut engine, mut helper) = playing(0);
    seek(&mut engine, &mut helper, 1_000, 7);
    assert_eq!(seeks(&mut helper), ["seek 7"]);
    engine.notice(ms(5_000), state(Playback::Paused), &mut helper);
    engine.notice(ms(6_000), state(Playback::Playing), &mut helper);
    seek(&mut engine, &mut helper, 6_100, 9);
    assert_eq!(seeks(&mut helper), ["seek 9"]);
    engine.notice(ms(6_200), state(Playback::Seeking), &mut helper);
    engine.notice(ms(6_300), state(Playback::Waiting), &mut helper);
    engine.notice(ms(6_400), state(Playback::Playing), &mut helper);
    seek(&mut engine, &mut helper, 6_500, 20);
    assert_eq!(seeks(&mut helper), ["seek 20"]);
}
#[test]
fn a_seek_after_which_musickit_keeps_waiting_is_sent_again_where_the_song_should_be() {
    let seeks = |helper: &mut FakeHelper| {
        helper
            .take()
            .into_iter()
            .filter(|line| line.starts_with("seek"))
            .collect::<Vec<_>>()
    };
    let (mut engine, mut helper) = playing(0);
    engine.player(
        ms(10_000),
        PlayerCommand::Seek {
            position_ms: 30_000,
        },
        &mut helper,
    );
    assert_eq!(seeks(&mut helper), ["seek 30"]);
    engine.notice(ms(10_100), state(Playback::Seeking), &mut helper);
    engine.notice(ms(10_200), state(Playback::Waiting), &mut helper);
    engine.tick(ms(13_400), &mut helper);
    assert!(seeks(&mut helper).is_empty(), "a seek may take a moment");
    engine.tick(ms(13_500), &mut helper);
    assert_eq!(seeks(&mut helper), ["seek 33.5"]);
    engine.tick(ms(17_000), &mut helper);
    assert_eq!(seeks(&mut helper), ["seek 37"]);
    engine.tick(ms(20_500), &mut helper);
    assert_eq!(seeks(&mut helper), ["seek 40.5"]);
    engine.tick(ms(24_000), &mut helper);
    assert!(seeks(&mut helper).is_empty(), "three times at most");

    // A seek that landed is left alone, also when MusicKit waits for sound later; and so is a paused song.
    let (mut engine, mut helper) = playing(0);
    engine.player(
        ms(10_000),
        PlayerCommand::Seek {
            position_ms: 30_000,
        },
        &mut helper,
    );
    engine.notice(ms(10_400), time(30.1), &mut helper);
    engine.notice(ms(11_000), state(Playback::Waiting), &mut helper);
    helper.take();
    engine.tick(ms(15_000), &mut helper);
    assert!(seeks(&mut helper).is_empty());
    let (mut engine, mut helper) = playing(0);
    engine.player(
        ms(10_000),
        PlayerCommand::Seek {
            position_ms: 30_000,
        },
        &mut helper,
    );
    engine.notice(ms(10_100), state(Playback::Waiting), &mut helper);
    engine.player(ms(10_200), PlayerCommand::Pause, &mut helper);
    helper.take();
    engine.tick(ms(15_000), &mut helper);
    assert!(seeks(&mut helper).is_empty());
}
/// The seeks sent to the helper since the last look.
fn seeks_sent(helper: &mut FakeHelper) -> Vec<String> {
    helper
        .take()
        .into_iter()
        .filter(|line| line.starts_with("seek"))
        .collect()
}
/// How many of `n` reports, 0.26 s apart from `from` and starting at `start` seconds, reach the core.
fn reports_shown(
    engine: &mut AppleEngine,
    helper: &mut FakeHelper,
    from: u64,
    start: f64,
    n: u64,
) -> usize {
    (0..n)
        .filter(|i| {
            let at = from + i * 260;
            !reports(&engine.notice(ms(at), time(start + *i as f64 * 0.26), helper)).is_empty()
        })
        .count()
}

#[test]
fn a_seek_to_the_place_already_set_lands_with_its_first_report() {
    let (mut engine, mut helper) = playing(0);
    engine.notice(ms(20_000), time(20.0), &mut helper);
    for at in [20_100, 20_500] {
        engine.player(ms(at), PlayerCommand::Seek { position_ms: 0 }, &mut helper);
    }
    assert_eq!(reports_shown(&mut engine, &mut helper, 21_000, 0.1, 30), 30);
}

#[test]
fn a_small_step_back_lands_although_it_looks_like_playing_on() {
    for back in [260, 300, 500, 800] {
        for late in [50, 200, 350] {
            let (mut engine, mut helper) = playing(0);
            engine.notice(ms(50_000), time(50.0), &mut helper);
            engine.player(
                ms(50_100),
                PlayerCommand::Seek {
                    position_ms: 50_000 - back,
                },
                &mut helper,
            );
            let start = f64::from(50_000 - back + late) / 1000.0;
            assert_eq!(
                reports_shown(&mut engine, &mut helper, 50_600, start, 30),
                30,
                "back {back} ms, first report {late} ms in"
            );
        }
    }
}

#[test]
fn a_seek_of_an_earlier_song_is_never_sent_again_for_the_next_one() {
    let (mut engine, mut helper) = playing(0);
    engine.player(
        ms(10_000),
        PlayerCommand::Seek {
            position_ms: 30_000,
        },
        &mut helper,
    );
    engine.notice(ms(10_400), time(30.1), &mut helper);
    // 90 s later the next song loads in its middle, plays, and waits for sound before its first time report.
    engine.player(
        ms(100_000),
        window(2, Some(slot(2, "b2")), [None, None], true, 60_000),
        &mut helper,
    );
    engine.notice(ms(100_100), now_playing("b2"), &mut helper);
    engine.notice(ms(100_800), state(Playback::Playing), &mut helper);
    engine.notice(ms(100_900), state(Playback::Waiting), &mut helper);
    helper.take();
    for at in [101_000, 105_000, 110_000] {
        engine.tick(ms(at), &mut helper);
    }
    assert!(
        !helper.take().iter().any(|line| line.starts_with("seek")),
        "no seek of the song before"
    );
}

#[test]
fn a_second_seek_while_one_waits_goes_on_only_by_the_time_since_itself() {
    let (mut engine, mut helper) = playing(0);
    engine.notice(ms(0), state(Playback::Loading), &mut helper);
    engine.notice(ms(1_000), state(Playback::Playing), &mut helper);
    for (at, to) in [(1_200, 30_000), (4_800, 90_000)] {
        engine.player(ms(at), PlayerCommand::Seek { position_ms: to }, &mut helper);
    }
    helper.take();
    engine.tick(ms(5_100), &mut helper);
    let seeks: Vec<String> = helper
        .take()
        .into_iter()
        .filter(|line| line.starts_with("seek"))
        .collect();
    assert_eq!(seeks, ["seek 90.3"]);
}

#[test]
fn a_seek_whose_sound_comes_late_lands_with_its_first_report() {
    let (mut engine, mut helper) = playing(0);
    engine.notice(ms(50_000), time(50.0), &mut helper);
    engine.player(
        ms(50_100),
        PlayerCommand::Seek {
            position_ms: 100_000,
        },
        &mut helper,
    );
    engine.notice(ms(50_150), state(Playback::Seeking), &mut helper);
    engine.notice(ms(50_200), state(Playback::Waiting), &mut helper);
    engine.notice(ms(52_600), state(Playback::Playing), &mut helper);
    assert_eq!(
        reports_shown(&mut engine, &mut helper, 52_700, 100.1, 30),
        30
    );
}

#[test]
fn a_load_in_the_middle_of_a_song_whose_sound_comes_late_lands_with_its_first_report() {
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.player(
        ms(0),
        window(1, Some(slot(1, "a1")), [None, None], true, 60_000),
        &mut helper,
    );
    engine.notice(ms(200), now_playing("a1"), &mut helper);
    engine.notice(ms(300), state(Playback::Loading), &mut helper);
    engine.notice(ms(4_000), state(Playback::Playing), &mut helper);
    assert_eq!(reports_shown(&mut engine, &mut helper, 4_100, 60.1, 30), 30);
}

#[test]
fn a_seek_while_paused_lands_with_the_first_report_after_play() {
    let (mut engine, mut helper) = playing(0);
    engine.notice(ms(50_000), time(50.0), &mut helper);
    engine.player(ms(50_100), PlayerCommand::Pause, &mut helper);
    engine.notice(ms(50_200), state(Playback::Paused), &mut helper);
    engine.player(
        ms(55_000),
        PlayerCommand::Seek {
            position_ms: 100_000,
        },
        &mut helper,
    );
    engine.player(ms(58_000), PlayerCommand::Play, &mut helper);
    engine.notice(ms(58_200), state(Playback::Playing), &mut helper);
    assert_eq!(
        reports_shown(&mut engine, &mut helper, 58_300, 100.1, 30),
        30
    );
}

#[test]
fn a_late_old_report_after_a_waited_seek_does_not_stop_it_being_sent_again() {
    let (mut engine, mut helper) = playing(0);
    engine.notice(ms(0), state(Playback::Loading), &mut helper);
    engine.notice(ms(1_000), state(Playback::Playing), &mut helper);
    for i in 0..12u64 {
        engine.notice(
            ms(1_100 + i * 250),
            time(0.1 + i as f64 * 0.25),
            &mut helper,
        );
    }
    engine.player(
        ms(4_000),
        PlayerCommand::Seek { position_ms: 3_500 },
        &mut helper,
    );
    for i in 0..4u64 {
        engine.notice(
            ms(4_100 + i * 250),
            time(3.1 + i as f64 * 0.25),
            &mut helper,
        );
    }
    helper.take();
    engine.tick(ms(5_000), &mut helper);
    assert_eq!(seeks_sent(&mut helper).len(), 1);
    assert!(
        reports(&engine.notice(ms(5_050), time(4.05), &mut helper)).is_empty(),
        "4.05 s is from before the seek"
    );
    engine.notice(ms(5_100), state(Playback::Waiting), &mut helper);
    for at in (5_200..30_000).step_by(100) {
        engine.tick(ms(at), &mut helper);
    }
    assert!(
        !seeks_sent(&mut helper).is_empty(),
        "the hung seek is sent again"
    );
}
#[test]
fn after_a_short_seek_a_time_nearer_the_old_place_is_still_from_before() {
    // Listen together moves a song by a second or two. MusicKit may still tell the old time, in milliseconds, after that.
    let (mut engine, mut helper) = playing(0);
    engine.notice(ms(4_000), time(2.2), &mut helper);
    engine.player(
        ms(4_100),
        PlayerCommand::Seek { position_ms: 4_400 },
        &mut helper,
    );
    for (at, old) in [(4_200, 2.44), (4_400, 2.77)] {
        assert!(
            reports(&engine.notice(ms(at), time(old), &mut helper)).is_empty(),
            "{old} s is from before the seek"
        );
    }
    assert_eq!(
        reports(&engine.notice(ms(4_700), time(4.45), &mut helper)),
        [PlayerReport::Position {
            entry: entry(1),
            position_ms: 4_450
        }]
    );
}

#[test]
fn scrub_seeks_are_coalesced_to_four_a_second_and_the_last_one_is_sent() {
    // A one second drag ending on a position that has to wait, and one ending right on a send.
    for last_step in [39u64, 40] {
        let (mut engine, mut helper) = playing(0);
        let mut seeks = Vec::new();
        let mut collect = |helper: &mut FakeHelper| {
            seeks.extend(helper.take().into_iter().filter(|l| l.starts_with("seek")));
        };
        for step in 0..=last_step {
            let t = 10_000 + step * 25;
            engine.player(
                ms(t),
                PlayerCommand::Seek {
                    position_ms: 1_000 * step as u32,
                },
                &mut helper,
            );
            engine.tick(ms(t), &mut helper);
            collect(&mut helper);
        }
        for t in [11_300, 12_000, 13_000] {
            engine.tick(ms(t), &mut helper);
            collect(&mut helper);
        }
        let last = format!("seek {last_step}");
        // At most five (the first at once, then one per 250 ms); the final position always goes out, last and once.
        assert!(seeks.len() <= 5, "{seeks:?}");
        assert_eq!(seeks.last(), Some(&last), "{seeks:?}");
        assert_eq!(seeks.iter().filter(|s| **s == last).count(), 1, "{seeks:?}");
    }
}

#[test]
fn commands_matching_the_settled_state_are_not_sent() {
    let (mut engine, mut helper) = playing(0);
    engine.player(ms(5_000), PlayerCommand::Play, &mut helper);
    assert!(helper.take().is_empty(), "already playing");
    engine.player(
        ms(5_000),
        PlayerCommand::SetVolume {
            percent: 100,
            muted: false,
        },
        &mut helper,
    );
    assert!(helper.take().is_empty(), "already at full volume");
    engine.player(
        ms(5_000),
        PlayerCommand::SetVolume {
            percent: 100,
            muted: true,
        },
        &mut helper,
    );
    assert_eq!(helper.take(), ["volume 0"]);
    engine.player(ms(5_000), PlayerCommand::Pause, &mut helper);
    assert_eq!(helper.take(), ["pause", "target a1 0 stopped"]);
    // The helper still says playing, but a pause was just sent: a play is not dropped.
    engine.player(ms(5_100), PlayerCommand::Play, &mut helper);
    assert_eq!(helper.take(), ["play"]);
    engine.notice(ms(5_200), state(Playback::Paused), &mut helper);
    // A pause is never dropped while a play may still be landing.
    engine.player(ms(5_300), PlayerCommand::Pause, &mut helper);
    assert!(helper.take().contains(&"pause".to_owned()));
    engine.player(ms(9_000), PlayerCommand::Pause, &mut helper);
    assert_eq!(
        helper.take(),
        ["target a1 0 stopped"],
        "settled paused: only the target"
    );
}

#[test]
fn volume_syncs_mute_unmute_and_page_scoped_dedupe() {
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    // The saved level can arrive before any item is loaded.
    engine.player(
        ms(0),
        PlayerCommand::SetVolume {
            percent: 25,
            muted: false,
        },
        &mut helper,
    );
    assert_eq!(helper.take(), [volume_at(25, 1_000)]);
    engine.player(
        ms(10),
        window(1, Some(slot(1, "a1")), [None, None], false, 0),
        &mut helper,
    );
    helper.take();
    engine.player(
        ms(20),
        PlayerCommand::SetVolume {
            percent: 25,
            muted: true,
        },
        &mut helper,
    );
    assert_eq!(helper.take(), ["volume 0"]);
    engine.player(
        ms(30),
        PlayerCommand::SetVolume {
            percent: 25,
            muted: false,
        },
        &mut helper,
    );
    assert_eq!(
        helper.take(),
        [volume_at(25, 1_000)],
        "unmute restores the saved percentage"
    );
    // The current page reports the settled level: a repeated 25% edit is not sent again on this page.
    engine.notice(
        ms(40),
        state_volume(Playback::Idle, level_at(25, 1_000)),
        &mut helper,
    );
    engine.player(
        ms(50),
        PlayerCommand::SetVolume {
            percent: 25,
            muted: false,
        },
        &mut helper,
    );
    assert!(helper.take().is_empty());
    // A new page clears the previous page's report, so the same level is written again.
    engine.notice(ms(60), Notice::Status(Status::Recovering), &mut helper);
    engine.notice(ms(70), Notice::Status(Status::Ready), &mut helper);
    helper.take();
    engine.player(
        ms(80),
        PlayerCommand::SetVolume {
            percent: 25,
            muted: false,
        },
        &mut helper,
    );
    assert_eq!(
        helper.take(),
        [volume_at(25, 1_000)],
        "a report from the previous page does not suppress the new page's write"
    );
    // The lowest settings are tiny levels, and none of them passes for silence: a mute there is still sent.
    listener(&mut engine, &mut helper, 1, false);
    assert_eq!(helper.take(), [volume_at(1, 1_000)]);
    engine.notice(
        ms(90),
        state_volume(Playback::Idle, level_at(1, 1_000)),
        &mut helper,
    );
    listener(&mut engine, &mut helper, 1, true);
    assert_eq!(helper.take(), ["volume 0"]);
}

#[test]
fn a_quick_volume_reversal_to_the_reported_level_is_still_sent() {
    let (mut engine, mut helper) = playing(0);
    helper.take();
    engine.notice(
        ms(10),
        state_volume(Playback::Playing, level_at(25, 1_000)),
        &mut helper,
    );
    helper.take();
    // 25% is reported, then 80% is requested, then 25% again before either write reported back.
    engine.player(
        ms(20),
        PlayerCommand::SetVolume {
            percent: 80,
            muted: false,
        },
        &mut helper,
    );
    engine.player(
        ms(30),
        PlayerCommand::SetVolume {
            percent: 25,
            muted: false,
        },
        &mut helper,
    );
    assert_eq!(
        helper.take(),
        [volume_at(80, 1_000), volume_at(25, 1_000)],
        "the reversal is sent against the newest request, not dropped against the old report"
    );
    // The 80% report landing late changes neither the newest request nor a repeated 25% edit.
    engine.notice(
        ms(40),
        state_volume(Playback::Playing, level_at(80, 1_000)),
        &mut helper,
    );
    assert!(helper.take().is_empty());
    engine.notice(
        ms(50),
        state_volume(Playback::Playing, level_at(25, 1_000)),
        &mut helper,
    );
    engine.player(
        ms(60),
        PlayerCommand::SetVolume {
            percent: 25,
            muted: false,
        },
        &mut helper,
    );
    assert!(
        helper.take().is_empty(),
        "25% is the newest request and the page reports it"
    );
}

/// The commands of a load, by id: the queue first, the play last.
fn load_dropped(
    engine: &mut AppleEngine,
    helper: &mut FakeHelper,
    now: Duration,
    reason: DropReason,
) -> Vec<EngineOut> {
    let play = helper.last_id;
    let mut out = engine.notice(now, dropped(play - 1, reason), helper);
    out.extend(engine.notice(now, dropped(play, reason), helper));
    out
}

/// Pressing Next quickly fills the supervisor's limit of waiting commands, and the song that ends up current is refused.
#[test]
fn a_song_refused_as_busy_is_loaded_again_and_plays() {
    let (mut engine, mut helper) = playing(0);
    engine.player(
        ms(5_000),
        window(2, Some(slot(2, "a2")), [None, None], true, 0),
        &mut helper,
    );
    helper.take();
    let out = load_dropped(&mut engine, &mut helper, ms(5_010), DropReason::Busy);
    assert!(reports(&out).is_empty(), "still starting: {out:?}");
    engine.tick(ms(5_020), &mut helper);
    assert!(helper.take().is_empty(), "not at once");
    engine.tick(ms(6_000), &mut helper);
    assert_eq!(
        helper.take(),
        ["target a2 0 playing", "setQueue a2", "play"]
    );
    engine.tick(ms(9_000), &mut helper);
    assert!(helper.take().is_empty(), "once per refusal");
    engine.notice(ms(9_100), now_playing("a2"), &mut helper);
    let out = engine.notice(ms(9_200), state(Playback::Playing), &mut helper);
    assert_eq!(reports(&out), [PlayerReport::Started { entry: entry(2) }]);
}

/// A song picked while the helper restarts: the supervisor restores the queue but plays only what played before.
#[test]
fn a_song_picked_while_the_helper_restarts_plays_once_it_is_ready() {
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
    engine.notice(ms(1_000), Notice::Status(Status::Recovering), &mut helper);
    engine.player(
        ms(2_000),
        window(1, Some(slot(1, "a1")), [None, None], true, 7_000),
        &mut helper,
    );
    helper.take();
    load_dropped(&mut engine, &mut helper, ms(2_010), DropReason::NotReady);
    engine.tick(ms(4_000), &mut helper);
    assert!(helper.take().is_empty(), "nothing before it is ready");
    engine.notice(ms(6_000), Notice::Status(Status::Ready), &mut helper);
    assert_eq!(
        helper.take(),
        ["target a1 7 playing", "setQueue a1", "seek 7", "play"]
    );
}

fn listener(engine: &mut AppleEngine, helper: &mut FakeHelper, percent: u8, muted: bool) {
    engine.player(
        ms(1_000),
        PlayerCommand::SetVolume { percent, muted },
        helper,
    );
}

/// The supervisor takes only a few unreported commands, so the steps of a fade must never pile up in it.
#[test]
fn the_steps_of_a_fade_wait_for_each_other_and_its_end_is_the_listeners_volume_exactly() {
    let (mut engine, mut helper) = playing(0);
    listener(&mut engine, &mut helper, 30, false);
    engine.notice(
        ms(1_010),
        state_volume(Playback::Playing, level_at(30, 1_000)),
        &mut helper,
    );
    helper.take();
    engine.set_gain(ms(1_050), 900, &mut helper);
    assert_eq!(helper.take().len(), 1);
    // The page has not said yet that it plays at that level.
    engine.set_gain(ms(1_100), 800, &mut helper);
    engine.set_gain(ms(1_150), 500, &mut helper);
    engine.tick(ms(1_160), &mut helper);
    assert!(helper.take().is_empty());
    engine.notice(
        ms(1_170),
        state_volume(Playback::Playing, level_at(30, 900)),
        &mut helper,
    );
    engine.tick(ms(1_180), &mut helper);
    assert_eq!(helper.take(), [volume_at(30, 500)], "only the newest step");
    // A page that says nothing does not hold the fade for ever.
    engine.set_gain(ms(1_200), 400, &mut helper);
    engine.tick(ms(2_100), &mut helper);
    assert!(helper.take().is_empty());
    engine.tick(ms(2_200), &mut helper);
    assert_eq!(helper.take(), [volume_at(30, 400)]);
    // The ends do not wait.
    engine.set_gain(ms(2_210), 0, &mut helper);
    engine.set_gain(ms(2_220), 1_000, &mut helper);
    assert_eq!(helper.take(), ["volume 0".to_owned(), volume_at(30, 1_000)]);
    engine.tick(ms(9_000), &mut helper);
    assert!(helper.take().is_empty(), "nothing is left to send");
}

#[test]
fn a_volume_change_or_a_mute_during_a_fade_counts_at_once_and_after_it() {
    let (mut engine, mut helper) = playing(0);
    listener(&mut engine, &mut helper, 40, false);
    engine.set_gain(ms(1_000), 0, &mut helper);
    engine.notice(ms(1_010), state_volume(Playback::Playing, 0.0), &mut helper);
    engine.set_gain(ms(1_020), 500, &mut helper);
    helper.take();
    listener(&mut engine, &mut helper, 80, false);
    assert_eq!(helper.take(), [volume_at(80, 500)]);
    listener(&mut engine, &mut helper, 80, true);
    assert_eq!(helper.take(), ["volume 0"]);
    engine.set_gain(ms(1_100), 700, &mut helper);
    engine.set_gain(ms(1_150), 1_000, &mut helper);
    assert!(helper.take().is_empty(), "a muted fade stays muted");
    listener(&mut engine, &mut helper, 80, false);
    assert_eq!(helper.take(), [volume_at(80, 1_000)]);
}

#[test]
fn a_new_page_in_the_middle_of_a_fade_gets_the_level_of_the_fade() {
    let (mut engine, mut helper) = playing(0);
    listener(&mut engine, &mut helper, 50, false);
    engine.set_gain(ms(1_000), 0, &mut helper);
    engine.notice(ms(1_100), Notice::Status(Status::Recovering), &mut helper);
    engine.notice(ms(1_200), Notice::Status(Status::Ready), &mut helper);
    engine.notice(ms(1_210), state_volume(Playback::Playing, 1.0), &mut helper);
    helper.take();
    engine.set_gain(ms(1_300), 200, &mut helper);
    assert_eq!(helper.take(), [volume_at(50, 200)]);
    engine.set_gain(ms(1_350), 1_000, &mut helper);
    assert_eq!(helper.take(), [volume_at(50, 1_000)]);
}

const BASS: &str = "equalizer [6.0, 5.0, 4.0, 2.5, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0]";
const FLAT: &str = "equalizer [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]";

#[test]
fn a_new_page_gets_the_equalizer_again_and_a_flat_one_is_not_told() {
    let bass = [12, 10, 8, 5, 2, 0, 0, 0, 0, 0];
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.set_equalizer(ms(0), bass, &mut helper);
    assert!(helper.take().is_empty(), "no page yet");
    engine.notice(ms(10), Notice::Status(Status::Ready), &mut helper);
    assert_eq!(helper.take(), [BASS]);
    engine.notice(ms(20), Notice::Status(Status::Ready), &mut helper);
    assert!(helper.take().is_empty(), "the same page has it");
    engine.notice(ms(30), Notice::Status(Status::Recovering), &mut helper);
    engine.notice(ms(40), Notice::Status(Status::Ready), &mut helper);
    assert_eq!(helper.take(), [BASS]);
    engine.set_equalizer(ms(50), [0; 10], &mut helper);
    assert_eq!(helper.take(), [FLAT], "a page that has a curve is told");
    engine.notice(ms(60), Notice::Status(Status::Recovering), &mut helper);
    engine.notice(ms(70), Notice::Status(Status::Ready), &mut helper);
    assert!(helper.take().is_empty());
}

#[test]
fn an_equalizer_curve_the_helper_did_not_take_goes_out_again() {
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
    engine.set_equalizer(ms(10), [12, 10, 8, 5, 2, 0, 0, 0, 0, 0], &mut helper);
    helper.take();
    let id = helper.last_id;
    let reason = banana_apple::supervisor::DropReason::Busy;
    engine.notice(ms(20), Notice::Dropped { id, reason }, &mut helper);
    engine.tick(ms(1_000), &mut helper);
    assert!(helper.take().is_empty());
    engine.tick(ms(1_020), &mut helper);
    assert_eq!(helper.take(), [BASS]);
    engine.tick(ms(9_000), &mut helper);
    assert!(helper.take().is_empty(), "once is enough");
}
