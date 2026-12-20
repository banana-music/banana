use super::*;

#[test]
fn clear_retires_artist_play_before_a_late_chunk_can_enter_the_allowlist() {
    let (mut router, _) = router();
    let artist = cid("51");
    router.allow_apple_artist(artist.clone());
    assert!(
        router
            .relay_with_id(7, Inbound::AppleArtistPlay { artist })
            .is_empty()
    );
    assert!(matches!(
        router.take_apple_requests().as_slice(),
        [AppleRequest::ArtistPlay { request: 7, .. }]
    ));
    command(&mut router, Command::ClearQueue);
    assert!(
        router
            .take_apple_requests()
            .iter()
            .any(|request| matches!(request, AppleRequest::CancelArtistPlay))
    );
    let late = apple("611", "Late song");
    assert!(
        router
            .apple_event(AppleEvent::ArtistPlay {
                request: 7,
                tracks: vec![late.clone()],
                done: false
            })
            .is_empty()
    );
    assert!(router.allowed_apple_track(&late.identity).is_none());
}

#[test]
fn artist_appends_add_known_catalog_songs_quietly_and_refuse_everything_else() {
    let (mut router, _) = router();
    found(&mut router, &[apple("100", "Seed"), apple("200", "One")]);
    play_now(&mut router, apple("100", "Seed"));
    let out = command(
        &mut router,
        Command::AppendArtistTrack {
            track: apple("200", "One"),
        },
    );
    assert!(
        !out.iter()
            .any(|message| matches!(message, Outbound::Notice(_))),
        "no notice and no Undo for a background add"
    );
    let QueueSnapshot::Open { tail, .. } = router.snapshot() else {
        panic!("open snapshot");
    };
    assert_eq!(
        tail.iter()
            .map(|view| view.entry.track.title.as_str())
            .collect::<Vec<_>>(),
        ["One"]
    );
    // A song the router never listed, and a local song, are refused.
    assert!(refused(
        &command(
            &mut router,
            Command::AppendArtistTrack {
                track: apple("999", "Stranger"),
            },
        ),
        IpcError::NotAllowed
    ));
    let mut local = apple("200", "One");
    local.identity = TrackIdentity::Local(local_id(1));
    assert!(refused(
        &command(&mut router, Command::AppendArtistTrack { track: local }),
        IpcError::NotAllowed
    ));
    // With the Apple route off the command is refused too.
    let mut off = Router::with_local(Box::new(Recorder::default()), library());
    assert!(refused(
        &command(
            &mut off,
            Command::AppendArtistTrack {
                track: apple("200", "One"),
            },
        ),
        IpcError::NotAllowed
    ));
}
