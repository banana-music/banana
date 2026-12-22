use super::*;

#[test]
fn only_the_current_apple_entry_shows_its_art() {
    const ART: &str = "/art/0123456789abcdef0123456789abcdef.jpg";
    let (mut router, _) = router();
    found(&mut router, &[apple("1", "One"), apple("2", "Two")]);
    play_now(&mut router, apple("1", "One"));
    let entry = apple_window(&mut router).current.expect("current").entry;
    let art = |entry, path: &str| AppleEvent::Art {
        entry,
        path: path.into(),
    };
    // Another entry, or anything that is not an art route path, is ignored.
    let other = EntryId::from_raw(999_999);
    assert!(router.apple_event(art(other, ART)).is_empty());
    for bad in [
        "https://is1-ssl.mzstatic.com/a.jpg",
        "/art/0123456789ABCDEF0123456789abcdef.jpg",
        "/art/0123456789abcdef0123456789abcdef.gif",
        "/art/../0123456789abcdef0123456789abcd.jpg",
    ] {
        assert!(router.apple_event(art(entry, bad)).is_empty(), "{bad}");
    }
    let shown = router.apple_event(art(entry, ART));
    assert_eq!(art_in(&shown), Some(Some(ART.into())));
    assert!(matches!(
        router.current_with_art(),
        QueueSnapshot::Open { current: Some(view), .. } if view.art_url.as_deref() == Some(ART)
    ));
    // Later snapshots keep it while the entry is current.
    let paused = command(&mut router, Command::TogglePlay);
    assert_eq!(art_in(&paused), Some(Some(ART.into())));
    // The next item has none until its own art arrives.
    let moved = play_now(&mut router, apple("2", "Two"));
    assert_eq!(art_in(&moved), Some(None));
}

#[test]
fn a_refused_apple_command_reaches_the_page_as_a_calm_error() {
    let (mut router, _) = router();
    for (busy, code) in [
        (true, IpcError::AppleBusy),
        (false, IpcError::AppleUnavailable),
    ] {
        let out = router.apple_event(AppleEvent::CommandFailed { busy });
        assert!(refused(&out, code), "{out:?}");
    }
}

/// Someone with no music folders runs in Demo: the Apple card still shows its status and setup line, while the route
/// (sign in, search, Apple items) stays off and nothing reaches the worker.
#[test]
fn demo_shows_the_apple_status_but_keeps_the_route_off() {
    let mut demo = Router::new(HostMode::Demo);
    assert!(!demo.enable_apple(), "the route stays off in Demo");
    let out = demo.apple_event(AppleEvent::Status {
        state: AppleState::NotSetUp,
        reason: None,
    });
    assert!(
        matches!(
            out.as_slice(),
            [Outbound::AppleStatus {
                state: AppleState::NotSetUp,
                reason: None,
                click: None,
                ..
            }]
        ),
        "{out:?}"
    );
    assert!(matches!(
        demo.relay(Inbound::RequestSettings).as_slice(),
        [
            Outbound::Settings(_),
            Outbound::AppleStatus {
                state: AppleState::NotSetUp,
                ..
            }
        ]
    ));
    // Never a Sign in button in Demo, even for a signed out status.
    let out = demo.apple_event(AppleEvent::Status {
        state: AppleState::SignedOut,
        reason: None,
    });
    assert!(
        matches!(out.as_slice(), [Outbound::AppleStatus { click: None, .. }]),
        "{out:?}"
    );
    for message in [
        Inbound::AppleSignIn { click: 1 },
        Inbound::AppleSignOut,
        Inbound::AppleRetry,
        Inbound::AppleSearch { query: "x".into() },
    ] {
        assert!(refused(&demo.relay(message), IpcError::NotAllowed));
    }
    assert!(
        demo.apple_event(AppleEvent::SearchResults {
            query_id: 1,
            tracks: vec![apple("1", "One")],
        })
        .is_empty()
    );
    assert!(
        demo.apple_event(AppleEvent::CommandFailed { busy: true })
            .is_empty()
    );
    assert!(demo.take_apple_requests().is_empty());
    assert_eq!(demo.mode(), HostMode::Demo);
}

#[test]
fn the_route_is_off_until_enabled_and_only_in_local_mode() {
    let mut demo = Router::new(HostMode::Demo);
    assert!(!demo.enable_apple());
    let mut router = Router::with_local(Box::new(Recorder::default()), library());
    for message in [
        Inbound::AppleSignIn { click: 1 },
        Inbound::AppleSignOut,
        Inbound::AppleRetry,
        Inbound::AppleSearch { query: "x".into() },
        Inbound::AppleArtist {
            artist: CatalogId::new("5").unwrap(),
        },
    ] {
        assert!(refused(&router.relay(message), IpcError::NotAllowed));
    }
    found(&mut router, &[apple("1", "One")]);
    assert!(refused(
        &play_now(&mut router, apple("1", "One")),
        IpcError::NotAllowed
    ));
    assert!(router.take_apple_requests().is_empty());
    assert!(router.apple_status().is_none());
}

#[test]
fn saving_a_level_before_the_route_is_on_is_seeded_once_apple_starts() {
    use banana_store::Preferences;
    let engine = Recorder::default();
    let mut router = Router::with_local(Box::new(engine.clone()), library());
    router.set_preferences(Preferences {
        volume: 25,
        muted: true,
        ..Preferences::default()
    });
    // The route is off, so only the local engine gets the saved gain.
    let local: Vec<_> = engine
        .take()
        .into_iter()
        .filter(|command| matches!(command, PlayerCommand::SetVolume { .. }))
        .collect();
    assert_eq!(
        local.last(),
        Some(&PlayerCommand::SetVolume {
            percent: 25,
            muted: true
        })
    );
    assert!(router.enable_apple());
    assert!(apple_players(&mut router).is_empty());
    router.sync_apple_volume();
    assert_eq!(
        apple_players(&mut router),
        [PlayerCommand::SetVolume {
            percent: 25,
            muted: true
        }]
    );
    // Apple's seed does not rewrite the saved settings or apply the local gain a second time.
    assert_eq!(router.settings_snapshot().volume, 25);
    assert!(router.settings_snapshot().muted);
    assert!(
        engine
            .take()
            .iter()
            .all(|command| !matches!(command, PlayerCommand::SetVolume { .. }))
    );
}

#[test]
fn startup_with_apple_is_local_and_stays_local_without_folders() {
    let mut router = Router::with_engines(Box::new(Recorder::default()));
    assert_eq!(router.mode(), HostMode::Demo);
    assert!(router.start_apple_route());
    assert_eq!(router.mode(), HostMode::Local);
    router.set_roots(vec![PlainText::sanitize("C:/Music")]);
    router.set_roots(Vec::new());
    assert_eq!(
        router.mode(),
        HostMode::Local,
        "no switch back to Demo mid-session"
    );
}

#[test]
fn page_metadata_for_an_unknown_catalog_id_is_refused() {
    let (mut router, _) = router();
    assert!(refused(
        &play_now(&mut router, apple("7", "Page title")),
        IpcError::NotAllowed
    ));
    let library = TrackMeta {
        identity: TrackIdentity::LibraryUpload(LibraryId::new("i.AbC").unwrap()),
        ..apple("7", "x")
    };
    assert!(refused(
        &play_now(&mut router, library),
        IpcError::NotAllowed
    ));
    found(&mut router, &[apple("7", "Trusted title")]);
    play_now(&mut router, apple("7", "Spoofed <title>"));
    let (current, _, _) = open(&router);
    assert_eq!(
        title(&current.unwrap()),
        "Trusted title",
        "the router's metadata, not the page's"
    );
    // Results carry only catalog songs; anything else never enters the allowlist.
    router.apple_event(AppleEvent::Tracks(vec![TrackMeta {
        identity: TrackIdentity::Local(local_id(9)),
        ..apple("8", "x")
    }]));
    assert_eq!(router.apple.allowed.len(), 1);
}

#[test]
fn the_allowlist_is_bounded_and_forgets_the_oldest_first() {
    let (mut router, _) = router();
    let tracks: Vec<TrackMeta> = (0..=APPLE_ALLOWLIST_CAP)
        .map(|n| apple(&n.to_string(), "t"))
        .collect();
    router.apple_event(AppleEvent::Tracks(tracks));
    assert_eq!(router.apple.allowed.len(), APPLE_ALLOWLIST_CAP);
    assert!(refused(
        &play_now(&mut router, apple("0", "t")),
        IpcError::NotAllowed
    ));
    assert!(!refused(
        &play_now(&mut router, apple("1", "t")),
        IpcError::NotAllowed
    ));
}
