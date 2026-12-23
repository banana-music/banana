use super::*;

#[test]
fn an_apple_item_plays_pauses_seeks_and_ends_on_the_apple_engine() {
    let (mut router, engine) = router();
    found(&mut router, &[apple("1", "One")]);
    play_now(&mut router, apple("1", "One"));
    let window = apple_window(&mut router);
    let slot = window.current.clone().expect("the Apple engine plays it");
    assert!(window.playing);
    let base = engine.last_window().expect("the base engine is told");
    assert!(
        base.current.is_none() && base.next == [None, None],
        "{base:?}"
    );
    let entry = slot.entry;
    router.apple_event(AppleEvent::Report(PlayerReport::Accepted {
        rev: window.rev,
        entry,
    }));
    router.apple_event(AppleEvent::Report(PlayerReport::Started { entry }));
    router.apple_event(AppleEvent::Report(PlayerReport::Position {
        entry,
        position_ms: 31_000,
    }));
    let (current, playing, _) = open(&router);
    let current = current.unwrap();
    assert_eq!(current.availability, Availability::Confirmed);
    assert!(playing);

    command(&mut router, Command::TogglePlay);
    assert_eq!(apple_players(&mut router), [PlayerCommand::Pause]);
    assert!(
        engine
            .take()
            .iter()
            .all(|c| !matches!(c, PlayerCommand::Pause)),
        "not the base engine"
    );
    command(
        &mut router,
        Command::SeekCommit {
            position_ms: 40_000,
        },
    );
    assert!(apple_players(&mut router).contains(&PlayerCommand::Seek {
        position_ms: 40_000
    }));
    command(
        &mut router,
        Command::SetVolume {
            percent: 30,
            muted: false,
        },
    );
    assert!(
        apple_players(&mut router).contains(&PlayerCommand::SetVolume {
            percent: 30,
            muted: false
        })
    );
    assert!(engine.take().contains(&PlayerCommand::SetVolume {
        percent: 30,
        muted: false
    }));

    router.apple_event(AppleEvent::Report(PlayerReport::Ended { entry }));
    router.tick(1_000);
    let (_, playing, _) = open(&router);
    assert!(!playing, "the queue ran out and nothing plays");
}

#[test]
fn auto_advance_goes_apple_to_local_to_apple() {
    let (mut router, engine) = router();
    found(&mut router, &[apple("1", "One"), apple("2", "Two")]);
    play_now(&mut router, apple("1", "One"));
    command(
        &mut router,
        Command::PlayNext {
            track: apple("2", "Two"),
        },
    );
    command(&mut router, Command::PlayNext { track: local(1) });
    // Queue: One (Apple), Local 1, Two (Apple).
    let window = apple_window(&mut router);
    let one = window.current.clone().unwrap().entry;
    assert!(
        window.next[0].is_none(),
        "a local slot is not the Apple engine's"
    );
    let two = window.next[1]
        .clone()
        .expect("the Apple engine checks Two ahead")
        .entry;
    router.apple_event(AppleEvent::Report(PlayerReport::Accepted {
        rev: window.rev,
        entry: two,
    }));
    let (_, _, picks) = open(&router);
    let two_view = picks.iter().find(|view| view.entry.id == two).unwrap();
    assert_eq!(two_view.availability, Availability::Confirmed);

    router.apple_event(AppleEvent::Report(PlayerReport::Ended { entry: one }));
    router.tick(1_000);
    let (current, _, _) = open(&router);
    assert_eq!(title(current.as_ref().unwrap()), "Local 1");
    let base = engine
        .last_window()
        .expect("the base engine plays the local item");
    assert!(
        base.current
            .as_ref()
            .is_some_and(|slot| matches!(slot.track.identity, TrackIdentity::Local(_)))
    );
    assert_eq!(base.next, [None, None], "cut before the Apple item");
    let window = apple_window(&mut router);
    assert!(window.current.is_none(), "the Apple engine stops");
    let local_entry = base.current.unwrap().entry;

    engine.push(PlayerReport::Ended { entry: local_entry });
    router.tick(2_000);
    router.tick(3_000);
    let (current, _, _) = open(&router);
    assert_eq!(title(current.as_ref().unwrap()), "Two");
    assert_eq!(apple_window(&mut router).current.unwrap().entry, two);
}

#[test]
fn the_sleep_timer_pauses_a_song_that_is_still_starting() {
    let (mut router, _) = router();
    found(&mut router, &[apple("1", "One"), apple("2", "Two")]);
    play_now(&mut router, apple("1", "One"));
    command(
        &mut router,
        Command::PlayNext {
            track: apple("2", "Two"),
        },
    );
    let one = apple_window(&mut router).current.unwrap().entry;
    router.apple_event(AppleEvent::Report(PlayerReport::Started { entry: one }));
    router.apple_event(AppleEvent::Report(PlayerReport::Ended { entry: one }));
    router.tick(1_000);
    let (current, playing, _) = open(&router);
    let current = current.unwrap();
    assert_eq!(title(&current), "Two");
    assert!(!playing, "Two is not heard yet");
    apple_players(&mut router);

    router.relay(Inbound::SleepAt { at: Some(0) });
    router.tick(1_250);
    assert_eq!(apple_players(&mut router), [PlayerCommand::Pause]);
    // A start that was on its way does not bring the music back.
    router.apple_event(AppleEvent::Report(PlayerReport::Started {
        entry: current.entry.id,
    }));
    assert!(!open(&router).1);

    router.relay(Inbound::SleepAt { at: Some(0) });
    router.tick(1_500);
    assert!(apple_players(&mut router).is_empty(), "paused stays paused");
}

#[test]
fn reports_count_only_for_items_the_apple_engine_was_given() {
    let (mut router, _) = router();
    found(&mut router, &[apple("1", "One")]);
    command(&mut router, Command::PlayNext { track: local(1) });
    command(&mut router, Command::TogglePlay);
    let (current, _, _) = open(&router);
    let local_entry = current.unwrap().entry.id;
    let before = router.snapshot();
    for report in [
        PlayerReport::Ended { entry: local_entry },
        PlayerReport::Failed {
            entry: local_entry,
            reason: UnavailableReason::Connection,
        },
        PlayerReport::Accepted {
            rev: WindowRev(1),
            entry: local_entry,
        },
        PlayerReport::EngineRestarted,
    ] {
        assert!(router.apple_event(AppleEvent::Report(report)).is_empty());
    }
    assert_eq!(router.snapshot(), before);
}
