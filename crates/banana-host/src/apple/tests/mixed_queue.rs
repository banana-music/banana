use super::*;

#[test]
fn a_drop_before_a_widget_pick_resolves_every_track_and_undo_keeps_the_pick() {
    let (mut router, _) = router();
    router.enable_soundcloud();
    found(&mut router, &[apple("1", "From Apple")]);
    router.apply(Input::Command(Command::QueueSoundCloud {
        track: TrackMeta {
            identity: TrackIdentity::SoundCloud(
                Permalink::parse("https://soundcloud.com/a/b").unwrap(),
            ),
            ..local(1)
        },
        thumbnail_url: None,
        placement: Default::default(),
    }));
    let anchor = open(&router).2[0].entry.clone();
    let insert = |id| Command::InsertBefore {
        tracks: vec![local(1), apple(id, "page title")],
        before: Some(anchor.id),
    };
    command(&mut router, insert("999"));
    assert_eq!(open(&router).2.len(), 1);
    command(&mut router, insert("1"));
    let picks = open(&router).2;
    assert_eq!(picks[0].entry.track.title.as_str(), "Local 1");
    assert_eq!(picks[1].entry.track.title.as_str(), "From Apple");
    assert_eq!(picks[2].entry, anchor);
    command(
        &mut router,
        Command::Undo {
            scope: banana_core::undo::UndoScope::Global,
        },
    );
    let remaining = open(&router).2;
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].entry, anchor);
}

#[test]
fn an_apple_item_right_after_a_playing_soundcloud_item_is_checked_before_it_plays() {
    let (mut router, _) = router();
    router.enable_soundcloud();
    found(&mut router, &[apple("1", "One")]);
    router.apply(Input::Command(Command::QueueSoundCloud {
        track: TrackMeta {
            identity: TrackIdentity::SoundCloud(
                Permalink::parse("https://soundcloud.com/a/b").unwrap(),
            ),
            library_id: None,
            title: PlainText::sanitize("Widget track"),
            artist: PlainText::sanitize("Uploader"),
            album: None,
            duration_ms: None,
        },
        thumbnail_url: None,
        placement: Default::default(),
    }));
    command(&mut router, Command::TogglePlay);
    apple_players(&mut router);
    command(
        &mut router,
        Command::PlayNext {
            track: apple("1", "One"),
        },
    );
    // The SoundCloud item stays current and owns transport; the Apple engine sees the Apple item coming up.
    let window = apple_window(&mut router);
    assert!(window.current.is_none(), "{window:?}");
    let upcoming = window.next[0].clone().expect("the Apple item is next");
    assert_eq!(upcoming.track.title.as_str(), "One");
    // Its catalog answer counts.
    router.apple_event(AppleEvent::Report(PlayerReport::Accepted {
        rev: window.rev,
        entry: upcoming.entry,
    }));
    let (_, _, picks) = open(&router);
    let view = picks
        .iter()
        .find(|view| view.entry.id == upcoming.entry)
        .expect("queued");
    assert_eq!(view.availability, Availability::Confirmed);
    router.take_soundcloud_commands();
    command(&mut router, Command::TogglePlay);
    assert_eq!(router.take_soundcloud_commands(), [PlayerCommand::Pause]);
    assert!(apple_players(&mut router).is_empty());
}

#[test]
fn a_mixed_queue_routes_soundcloud_apple_and_local_to_their_own_engines() {
    let (mut router, engine) = router();
    router.enable_soundcloud();
    found(&mut router, &[apple("1", "One")]);
    // What a resolved link queues (the SoundCloud tests cover the lookup itself).
    router.apply(Input::Command(Command::QueueSoundCloud {
        track: TrackMeta {
            identity: TrackIdentity::SoundCloud(
                Permalink::parse("https://soundcloud.com/a/b").unwrap(),
            ),
            library_id: None,
            title: PlainText::sanitize("Widget track"),
            artist: PlainText::sanitize("Uploader"),
            album: None,
            duration_ms: None,
        },
        thumbnail_url: None,
        placement: Default::default(),
    }));
    command(&mut router, Command::TogglePlay);
    // Then an Apple item and a local item behind it.
    command(&mut router, Command::PlayNext { track: local(1) });
    command(
        &mut router,
        Command::PlayNext {
            track: apple("1", "One"),
        },
    );
    // The SoundCloud item plays: the Apple engine and the base engine hold nothing current.
    let (current, _, picks) = open(&router);
    let sc = current.unwrap();
    assert!(matches!(
        sc.entry.track.identity,
        TrackIdentity::SoundCloud(_)
    ));
    assert_eq!(picks.len(), 2);
    assert!(
        router
            .take_soundcloud_commands()
            .iter()
            .any(|c| matches!(c, PlayerCommand::LoadWindow(_)))
    );
    assert!(apple_players(&mut router).iter().all(|c| match c {
        PlayerCommand::LoadWindow(window) => window.current.is_none(),
        _ => true,
    }));
    assert!(
        engine.take().iter().all(|c| match c {
            PlayerCommand::LoadWindow(window) => window.current.is_none(),
            _ => true,
        }),
        "the base engine holds nothing current"
    );
    command(&mut router, Command::TogglePlay);
    assert_eq!(router.take_soundcloud_commands(), [PlayerCommand::Pause]);
    assert!(
        apple_players(&mut router).is_empty(),
        "transport goes to the owner of current only"
    );
    assert!(engine.take().is_empty());

    // The widget ends: the Apple item is next and goes to the Apple engine, the base engine gets an empty window.
    router.report_soundcloud(PlayerReport::Ended { entry: sc.entry.id });
    router.tick(1_000);
    let (current, _, _) = open(&router);
    assert_eq!(title(current.as_ref().unwrap()), "One");
    assert_eq!(
        router.take_soundcloud_commands(),
        [PlayerCommand::ResetSession]
    );
    let window = apple_window(&mut router);
    assert_eq!(window.current.unwrap().track.title.as_str(), "One");
    assert!(engine.take().iter().all(|c| match c {
        PlayerCommand::LoadWindow(window) => window.current.is_none(),
        _ => true,
    }));
}
