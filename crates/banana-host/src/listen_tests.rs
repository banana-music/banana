use super::*;
use banana_core::ids::{AddonTrackRef, CatalogId, LocalId};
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
