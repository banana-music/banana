use super::*;
use banana_core::ids::{AddonTrackRef, CatalogId, LibraryId, LocalId};
use banana_core::queue::Origin;
use banana_core::track::{PlainText, TrackMeta};

fn entry(raw: u64, identity: TrackIdentity) -> Entry {
    Entry {
        id: EntryId::from_raw(raw),
        track: TrackMeta {
            identity,
            library_id: None,
            title: PlainText::sanitize("Title"),
            artist: PlainText::sanitize("Artist"),
            album: None,
            duration_ms: Some(200_000),
        },
        origin: Origin::Pick,
    }
}

fn spotify() -> TrackIdentity {
    TrackIdentity::Addon(
        AddonTrackRef::new("spotify", "spotify:track:4uLU6hMCjMI75M1A2tKUQC").unwrap(),
    )
}

/// Plays `entry` in quarter seconds of song and clock, from `at` for `ms`.
fn play(listen: &mut Listen, clock: &mut u64, entry: &Entry, at: u32, ms: u32) {
    for step in 0..=ms / 250 {
        listen.step(*clock, Some((entry, true, at + step * 250)), false);
        *clock += 250;
    }
}

fn taken(listen: &mut Listen) -> Vec<ListenEvent> {
    std::mem::take(&mut listen.events)
}

#[test]
fn a_play_is_told_with_its_pause_resume_seek_and_end() {
    let mut listen = Listen::default();
    let mut clock = 0;
    let song = entry(1, spotify());
    play(&mut listen, &mut clock, &song, 0, 1_000);
    assert!(matches!(
        taken(&mut listen).as_slice(),
        [ListenEvent::Start {
            id: 1,
            position_ms: 0,
            now_playing: false,
            ..
        }]
    ));
    listen.step(clock, Some((&song, false, 1_000)), false);
    assert_eq!(
        taken(&mut listen),
        [ListenEvent::Pause {
            id: 1,
            position_ms: 1_000
        }]
    );
    clock += 60_000;
    play(&mut listen, &mut clock, &song, 1_000, 500);
    assert_eq!(
        taken(&mut listen),
        [ListenEvent::Resume {
            id: 1,
            position_ms: 1_000
        }]
    );
    play(&mut listen, &mut clock, &song, 90_000, 500);
    assert_eq!(
        taken(&mut listen),
        [ListenEvent::Seek {
            id: 1,
            from_ms: 1_500,
            position_ms: 90_000
        }]
    );
    listen.step(clock, None, false);
    assert_eq!(
        taken(&mut listen),
        [ListenEvent::End {
            id: 1,
            position_ms: 90_500
        }]
    );
}

#[test]
fn repeat_one_is_a_new_play_and_a_stall_is_a_pause() {
    let mut listen = Listen::default();
    let mut clock = 0;
    let song = entry(1, spotify());
    play(&mut listen, &mut clock, &song, 0, 500);
    listen.ends += 1;
    play(&mut listen, &mut clock, &song, 0, 500);
    let events = taken(&mut listen);
    assert!(
        matches!(
            events.as_slice(),
            [
                ListenEvent::Start { id: 1, .. },
                ListenEvent::End { id: 1, .. },
                ListenEvent::Start { id: 2, .. }
            ]
        ),
        "{events:?}"
    );
    for _ in 0..50 {
        listen.step(clock, Some((&song, true, 500)), false);
        clock += 250;
    }
    assert_eq!(
        taken(&mut listen),
        [ListenEvent::Pause {
            id: 2,
            position_ms: 500
        }]
    );
}

#[test]
fn local_soundcloud_and_demo_songs_are_never_told() {
    let soundcloud =
        banana_core::soundcloud::Permalink::parse("https://soundcloud.com/a/b").unwrap();
    for identity in [
        TrackIdentity::Local(LocalId::from_bytes([1; 16])),
        TrackIdentity::SoundCloud(soundcloud),
        TrackIdentity::Catalog(CatalogId::new("c001").unwrap()),
    ] {
        let mut listen = Listen::default();
        let mut clock = 0;
        play(&mut listen, &mut clock, &entry(1, identity), 0, 2_000);
        assert!(taken(&mut listen).is_empty());
    }
    let mut listen = Listen::default();
    let mut clock = 0;
    let apple = entry(
        1,
        TrackIdentity::Catalog(CatalogId::new("1440857781").unwrap()),
    );
    play(&mut listen, &mut clock, &apple, 0, 500);
    assert_eq!(taken(&mut listen).len(), 1);
}

fn local() -> TrackIdentity {
    TrackIdentity::Local(LocalId::from_bytes([7; 16]))
}

#[test]
fn a_tracker_for_accounts_hears_songs_from_the_pc_and_add_ons_do_not() {
    // Songs the listener uploaded to their Apple library are files from their PC too.
    let upload = TrackIdentity::LibraryUpload(LibraryId::new("i.MadeUp1").unwrap());
    for identity in [local(), upload] {
        let song = entry(1, identity.clone());
        let mut clock = 0;
        let mut add_ons = Listen::new(Sources::AddOns);
        play(&mut add_ons, &mut clock, &song, 0, 1_000);
        assert!(taken(&mut add_ons).is_empty(), "{identity:?}");
        let mut accounts = Listen::new(Sources::AllButDemo);
        play(&mut accounts, &mut clock, &song, 0, 1_000);
        let told = taken(&mut accounts);
        assert!(
            matches!(told.as_slice(), [ListenEvent::Start { song, .. }] if song.identity == identity),
            "{told:?}"
        );
    }
}

#[test]
fn demo_songs_are_heard_by_no_tracker() {
    let demo = entry(
        1,
        TrackIdentity::Catalog(CatalogId::new("demo-song").unwrap()),
    );
    for sources in [Sources::AddOns, Sources::AllButDemo] {
        let mut listen = Listen::new(sources);
        let mut clock = 0;
        play(&mut listen, &mut clock, &demo, 0, 1_000);
        assert!(taken(&mut listen).is_empty(), "{sources:?}");
        assert_eq!(listen.heard_now(), None);
    }
}

#[test]
fn heard_time_leaves_out_jumps_and_pauses() {
    let mut listen = Listen::new(Sources::AllButDemo);
    let mut clock = 0;
    let song = entry(1, local());
    play(&mut listen, &mut clock, &song, 0, 10_000);
    let (id, heard) = listen.heard_now().expect("started");
    assert_eq!((id, heard), (1, 10_000));
    // A jump to 60 s adds nothing.
    listen.step(clock, Some((&song, true, 60_000)), false);
    clock += 250;
    assert_eq!(listen.heard_now(), Some((1, 10_000)));
    // Paused for a minute: nothing either.
    for _ in 0..240 {
        listen.step(clock, Some((&song, false, 60_000)), false);
        clock += 250;
    }
    assert_eq!(listen.heard_now(), Some((1, 10_000)));
    play(&mut listen, &mut clock, &song, 60_000, 5_000);
    assert_eq!(listen.heard_now(), Some((1, 15_000)));
}

#[test]
fn a_new_time_through_starts_a_new_play_with_its_own_heard_time() {
    let mut listen = Listen::new(Sources::AllButDemo);
    let mut clock = 0;
    let song = entry(1, local());
    play(&mut listen, &mut clock, &song, 0, 5_000);
    listen.ends += 1;
    play(&mut listen, &mut clock, &song, 0, 2_000);
    assert_eq!(listen.heard_now(), Some((2, 2_000)));
}

#[test]
fn a_router_keeps_no_tracker_until_one_is_asked_for() {
    let mut router = Router::new(crate::HostMode::Local);
    assert!(router.listens.is_empty());
    router.tick(1_000);
    let id = router.listen_to_songs(Sources::AllButDemo);
    assert_eq!(router.listens.len(), 1);
    assert!(router.take_listen_events(id).is_empty());
    assert_eq!(router.listen_heard_now(id), None);
    assert!(router.take_listen_events(ListenId(7)).is_empty());
}

#[test]
fn a_stopped_tracker_is_dropped_and_its_place_is_taken_again() {
    let mut router = Router::new(crate::HostMode::Local);
    let first = router.listen_to_songs(Sources::AllButDemo);
    let second = router.listen_to_songs(Sources::AddOns);
    router.stop_listening(first);
    assert!(router.listens[first.0].is_none());
    assert_eq!(router.listen_heard_now(first), None);
    // A sign-in after a sign-out takes the free place, so trackers never pile up.
    let again = router.listen_to_songs(Sources::AllButDemo);
    assert_eq!(again, first);
    assert_eq!(router.listens.len(), 2);
    router.stop_listening(second);
    router.stop_listening(second);
    router.stop_listening(ListenId(9));
    assert_eq!(router.listens.iter().flatten().count(), 1);
}

#[test]
fn events_nobody_takes_are_capped_and_the_oldest_go() {
    let mut listen = Listen::new(Sources::AllButDemo);
    let mut clock = 0;
    let song = entry(1, local());
    play(&mut listen, &mut clock, &song, 0, 1_000);
    // Each pause and resume is two events; far more than the cap.
    for _ in 0..MAX_EVENTS {
        listen.step(clock, Some((&song, false, 1_000)), false);
        clock += 250;
        play(&mut listen, &mut clock, &song, 1_000, 500);
    }
    let told = taken(&mut listen);
    assert_eq!(told.len(), MAX_EVENTS);
    assert!(
        !matches!(told[0], ListenEvent::Start { .. }),
        "the oldest went first"
    );
    assert!(matches!(
        told.last(),
        Some(ListenEvent::Resume { .. } | ListenEvent::Seek { .. })
    ));
}

#[test]
fn unknown_album_is_left_out_of_listen_events() {
    let mut listen = Listen::new(Sources::AllButDemo);
    let mut clock = 0;
    let mut unknown = entry(1, local());
    unknown.track.album = Some(PlainText::sanitize("Unknown Album"));
    play(&mut listen, &mut clock, &unknown, 0, 500);
    let events = taken(&mut listen);
    assert!(
        matches!(
            events.as_slice(),
            [ListenEvent::Start { song, .. }] if song.album.is_none()
        ),
        "{events:?}"
    );

    let mut real = entry(2, local());
    real.track.album = Some(PlainText::sanitize("Real Album"));
    play(&mut listen, &mut clock, &real, 0, 500);
    let events = taken(&mut listen);
    assert!(
        matches!(
            events.as_slice(),
            [ListenEvent::End { .. }, ListenEvent::Start { song, .. }]
                if song.album.as_deref() == Some("Real Album")
        ),
        "{events:?}"
    );
}
