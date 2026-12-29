//! The equalizer and loudness choices: what the router accepts, remembers, passes to the
//! engine, and refuses while a streaming source plays or the demo is on.

use super::*;
use banana_core::ids::EntryId;
use banana_core::player::PlayerReport;
use banana_core::sound::{AppleEqualizer, EqPreset, LoudnessSource, Normalization, SoundSettings};
use banana_playback::{EngineError, EngineKind};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Shared {
    sound: Vec<SoundSettings>,
    loudness: Loudness,
    levels: Option<AudioLevels>,
}

/// An engine that shapes its own sound, like the native one, and records what it is told.
struct ShapingEngine(Arc<Mutex<Shared>>);

impl PlaybackEngine for ShapingEngine {
    fn kind(&self) -> EngineKind {
        EngineKind::Native
    }

    fn apply(&mut self, _command: &PlayerCommand) -> Result<(), EngineError> {
        Ok(())
    }

    fn drain_reports(&mut self) -> Vec<PlayerReport> {
        Vec::new()
    }

    fn set_sound(&mut self, sound: &SoundSettings) {
        self.0.lock().unwrap().sound.push(*sound);
    }

    fn shapes_sound(&self) -> bool {
        true
    }

    fn loudness(&self) -> Loudness {
        self.0.lock().unwrap().loudness
    }

    fn levels(&self) -> Option<AudioLevels> {
        self.0.lock().unwrap().levels
    }
}

fn router() -> (Router, Arc<Mutex<Shared>>) {
    let shared = Arc::new(Mutex::new(Shared::default()));
    let router = Router::with_local(
        Box::new(ShapingEngine(shared.clone())),
        LocalLibrary::default(),
    );
    (router, shared)
}

fn set(router: &mut Router, change: SoundChange) -> Vec<Outbound> {
    router.relay(Inbound::SetSound(change))
}

fn sound_of(messages: &[Outbound]) -> SoundSnapshot {
    messages
        .iter()
        .find_map(|message| match message {
            Outbound::Settings(snapshot) => Some(snapshot.sound.clone()),
            _ => None,
        })
        .expect("a settings answer")
}

fn rock() -> SoundChange {
    SoundChange {
        eq_on: Some(true),
        preset: Some(EqPreset::Rock),
        ..SoundChange::default()
    }
}

#[test]
fn the_engine_that_plays_local_files_is_offered_the_sound_choices() {
    let (mut router, _) = router();
    let sound = router.settings_snapshot().sound;
    assert!(sound.available);
    assert_eq!(sound.lock, None);
    assert!(!sound.eq_on);
    assert_eq!(sound.preset, EqPreset::Flat);
    assert_eq!(sound.normalization, Normalization::Off);
    assert_eq!(sound.bands, banana_core::sound::BAND_HZ);
    // The same answer goes to a page that asks.
    let answer = router.relay(Inbound::RequestSettings);
    assert_eq!(sound_of(&answer), sound);
}

#[test]
fn a_change_is_saved_passed_to_the_engine_and_answered_with_the_new_state() {
    let (mut router, shared) = router();
    let answer = set(&mut router, rock());
    let sound = sound_of(&answer);
    assert!(sound.eq_on);
    assert_eq!(sound.preset, EqPreset::Rock);
    assert_eq!(sound.steps, EqPreset::Rock.steps().unwrap());

    let saved = router.take_prefs_to_save().expect("the change is saved");
    assert!(saved.sound.eq_on);
    assert_eq!(saved.sound.preset, EqPreset::Rock);
    assert_eq!(
        shared.lock().unwrap().sound.last().copied(),
        Some(saved.sound)
    );

    // Saying the same thing again changes nothing, saves nothing and calls the engine no more.
    let calls = shared.lock().unwrap().sound.len();
    let _ = set(&mut router, rock());
    assert!(router.take_prefs_to_save().is_none());
    assert_eq!(shared.lock().unwrap().sound.len(), calls);
}

#[test]
fn fields_that_are_not_sent_stay_as_they_were_and_custom_is_kept_beside_a_named_preset() {
    let (mut router, shared) = router();
    let _ = set(
        &mut router,
        SoundChange {
            custom: Some([3, 0, 0, 0, 0, 0, 0, 0, 0, -3]),
            ..SoundChange::default()
        },
    );
    let _ = set(&mut router, rock());
    let _ = set(
        &mut router,
        SoundChange {
            normalization: Some(Normalization::Album),
            ..SoundChange::default()
        },
    );
    let sound = sound_of(&[Outbound::Settings(router.settings_snapshot())]);
    assert!(sound.eq_on);
    assert_eq!(sound.preset, EqPreset::Rock);
    assert_eq!(sound.custom, [3, 0, 0, 0, 0, 0, 0, 0, 0, -3]);
    assert_eq!(sound.normalization, Normalization::Album);
    // The engine got the curve of the preset, not the saved custom one.
    let last = shared.lock().unwrap().sound.last().copied().unwrap();
    assert_eq!(last.applied(), EqPreset::Rock.steps().unwrap());
}

#[test]
fn a_custom_curve_is_clamped_by_the_host_too() {
    let (mut router, shared) = router();
    let _ = set(
        &mut router,
        SoundChange {
            eq_on: Some(true),
            preset: Some(EqPreset::Custom),
            custom: Some([127, -128, 30, -30, 0, 0, 0, 0, 0, 24]),
            ..SoundChange::default()
        },
    );
    let last = shared.lock().unwrap().sound.last().copied().unwrap();
    assert_eq!(last.applied(), [24, -24, 24, -24, 0, 0, 0, 0, 0, 24]);
}

#[test]
fn saved_choices_reach_the_engine_at_startup_without_being_saved_again() {
    let (mut router, shared) = router();
    let chosen = SoundSettings {
        eq_on: true,
        preset: EqPreset::Custom,
        custom: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10],
        apple_eq: AppleEqualizer::On,
        normalization: Normalization::Track,
        crossfade: true,
        crossfade_secs: 9,
    };
    router.set_preferences(banana_store::Preferences {
        sound: chosen,
        ..banana_store::Preferences::default()
    });
    assert_eq!(shared.lock().unwrap().sound.last().copied(), Some(chosen));
    assert!(router.take_prefs_to_save().is_none());
    let sound = router.settings_snapshot().sound;
    assert_eq!(sound.custom, chosen.custom);
    assert_eq!(sound.normalization, Normalization::Track);
    assert!(sound.crossfade);
    assert_eq!(sound.crossfade_secs, 9);
}

#[test]
fn an_out_of_range_saved_curve_is_clamped_before_it_reaches_the_engine() {
    let (mut router, shared) = router();
    router.set_preferences(banana_store::Preferences {
        sound: SoundSettings {
            eq_on: true,
            preset: EqPreset::Custom,
            custom: [99; 10],
            ..SoundSettings::default()
        },
        ..banana_store::Preferences::default()
    });
    let last = shared.lock().unwrap().sound.last().copied().unwrap();
    assert_eq!(last.custom, [24; 10]);
}

#[test]
fn the_choices_are_refused_while_soundcloud_plays_and_the_page_is_told_why() {
    let (mut router, shared) = router();
    router.soundcloud.active = Some(EntryId::from_raw(1));
    let answer = set(&mut router, rock());
    assert!(matches!(
        answer[0],
        Outbound::Error {
            code: IpcError::NotAllowed
        }
    ));
    let sound = sound_of(&answer);
    assert_eq!(sound.lock, Some(SoundLock::SoundCloud));
    assert!(!sound.eq_on, "nothing was stored");
    assert!(router.take_prefs_to_save().is_none());
    assert!(shared.lock().unwrap().sound.is_empty());
}

#[test]
fn the_choices_are_refused_while_apple_music_plays_and_the_listener_said_no() {
    let (mut router, shared) = router();
    router.set_preferences(Preferences {
        sound: SoundSettings {
            apple_eq: AppleEqualizer::Off,
            ..SoundSettings::default()
        },
        ..Preferences::default()
    });
    let before = shared.lock().unwrap().sound.len();
    router.apple.active = Some(EntryId::from_raw(2));
    let answer = set(&mut router, rock());
    assert!(matches!(
        answer[0],
        Outbound::Error {
            code: IpcError::NotAllowed
        }
    ));
    assert_eq!(sound_of(&answer).lock, Some(SoundLock::Apple));
    assert!(router.take_prefs_to_save().is_none());
    assert_eq!(shared.lock().unwrap().sound.len(), before);
}

#[test]
fn saved_choices_stay_and_apply_again_when_local_playback_returns() {
    let (mut router, shared) = router();
    let _ = set(&mut router, rock());
    router.soundcloud.active = Some(EntryId::from_raw(1));
    let locked = router.settings_snapshot().sound;
    assert_eq!(locked.lock, Some(SoundLock::SoundCloud));
    assert!(
        locked.eq_on,
        "the saved choice is shown as it is, not erased"
    );
    router.soundcloud.active = None;
    assert_eq!(router.settings_snapshot().sound.lock, None);
    let change = SoundChange {
        normalization: Some(Normalization::Track),
        ..SoundChange::default()
    };
    assert!(matches!(
        set(&mut router, change)[..],
        [Outbound::Settings(_)]
    ));
    assert_eq!(
        shared.lock().unwrap().sound.last().unwrap().normalization,
        Normalization::Track
    );
}

#[test]
fn nothing_is_offered_in_the_demo_or_with_an_engine_that_does_not_shape_sound() {
    for mut router in [
        Router::new(HostMode::Demo),
        Router::with_local(
            Box::new(FakePlaybackEngine::new(FakeScript::default())),
            LocalLibrary::default(),
        ),
    ] {
        let sound = router.settings_snapshot().sound;
        assert!(!sound.available);
        let answer = set(&mut router, rock());
        assert!(matches!(
            answer[0],
            Outbound::Error {
                code: IpcError::NotAllowed
            }
        ));
        assert!(router.take_prefs_to_save().is_none());
        assert!(!router.settings_snapshot().sound.eq_on);
    }
}

#[test]
fn with_soundcloud_alone_only_crossfade_and_its_length_can_be_changed() {
    let mut router = Router::new(HostMode::Demo);
    let fade = SoundChange {
        crossfade: Some(true),
        crossfade_secs: Some(9),
        ..SoundChange::default()
    };
    assert!(!router.settings_snapshot().sound.fades);
    assert_eq!(set(&mut router, fade).len(), 2, "refused without a player");

    router.enable_soundcloud();
    let sound = router.settings_snapshot().sound;
    assert!(sound.fades && !sound.available);
    let answer = set(&mut router, fade);
    assert_eq!(answer.len(), 1);
    let sound = sound_of(&answer);
    assert!(sound.crossfade);
    assert_eq!(sound.crossfade_secs, 9);
    assert!(router.take_prefs_to_save().is_some());

    let level = SoundChange {
        normalization: Some(Normalization::Track),
        ..fade
    };
    let apple = SoundChange {
        apple_eq: Some(true),
        ..SoundChange::default()
    };
    for change in [rock(), level, apple] {
        let answer = set(&mut router, change);
        assert!(matches!(
            answer[0],
            Outbound::Error {
                code: IpcError::NotAllowed
            }
        ));
        assert!(router.take_prefs_to_save().is_none());
    }
}

#[test]
fn a_tick_tells_the_page_once_when_the_loudness_source_or_the_lock_changes() {
    let (mut router, shared) = router();
    let settings = |messages: &[Outbound]| {
        messages
            .iter()
            .filter(|m| matches!(m, Outbound::Settings(_)))
            .count()
    };
    assert_eq!(settings(&router.tick(10)), 0);
    shared.lock().unwrap().loudness = Loudness {
        source: LoudnessSource::Tags,
        album_fallback: true,
    };
    let first = router.tick(20);
    assert_eq!(settings(&first), 1);
    let sound = sound_of(&first);
    assert_eq!(sound.loudness.source, LoudnessSource::Tags);
    assert!(sound.loudness.album_fallback);
    assert_eq!(settings(&router.tick(30)), 0, "told once");

    router.soundcloud.active = Some(EntryId::from_raw(1));
    let locked = router.tick(40);
    assert_eq!(settings(&locked), 1);
    assert_eq!(sound_of(&locked).lock, Some(SoundLock::SoundCloud));
    assert_eq!(settings(&router.tick(50)), 0);
}

#[test]
fn a_tick_sends_the_audio_levels_only_while_the_full_screen_player_is_open_and_only_on_a_change() {
    let (mut router, shared) = router();
    let levels_in = |messages: &[Outbound]| {
        messages
            .iter()
            .filter_map(|m| match m {
                Outbound::AudioLevels(levels) => Some(*levels),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let watch = |router: &mut Router, on| levels_in(&router.relay(Inbound::WatchLevels { on }));
    let loud = AudioLevels {
        rms: 200,
        bands: [180, 160, 120, 90, 40],
    };
    shared.lock().unwrap().levels = Some(loud);
    assert!(
        levels_in(&router.tick(10)).is_empty(),
        "nothing while the view is closed"
    );
    assert!(watch(&mut router, true).is_empty());
    assert_eq!(
        levels_in(&router.tick(20)),
        vec![Some(loud)],
        "sent once open"
    );
    assert!(levels_in(&router.tick(30)).is_empty(), "sent once");
    shared.lock().unwrap().levels = None;
    assert_eq!(levels_in(&router.tick(40)), vec![None]);
    assert!(levels_in(&router.tick(50)).is_empty());
    shared.lock().unwrap().levels = Some(loud);
    assert_eq!(levels_in(&router.tick(60)), vec![Some(loud)]);
    // Closing tells the page that none follow, and the ticks after it send nothing.
    assert_eq!(watch(&mut router, false), vec![None]);
    assert!(levels_in(&router.tick(70)).is_empty());
    assert!(watch(&mut router, true).is_empty());
    assert_eq!(
        levels_in(&router.tick(80)),
        vec![Some(loud)],
        "a new opening gets the levels again"
    );
    assert_eq!(
        serde_json::to_value(Outbound::AudioLevels(Some(loud))).unwrap(),
        serde_json::json!({"op": "audioLevels", "payload": {"rms": 200, "bands": [180, 160, 120, 90, 40]}})
    );
}

#[test]
fn crossfade_is_off_until_chosen_and_the_engine_hears_each_change() {
    let (mut router, shared) = router();
    let sound = router.settings_snapshot().sound;
    assert!(!sound.crossfade, "off by default");
    assert_eq!(sound.crossfade_secs, 6);

    let answer = set(
        &mut router,
        SoundChange {
            crossfade: Some(true),
            ..SoundChange::default()
        },
    );
    let sound = sound_of(&answer);
    assert!(sound.crossfade);
    assert_eq!(sound.crossfade_secs, 6, "the length did not move");
    assert_eq!(
        shared.lock().unwrap().sound.last().unwrap().crossfade_ms(),
        6_000
    );
    assert_eq!(
        router
            .take_prefs_to_save()
            .map(|prefs| prefs.sound.crossfade),
        Some(true)
    );

    set(
        &mut router,
        SoundChange {
            crossfade_secs: Some(10),
            ..SoundChange::default()
        },
    );
    assert_eq!(
        shared.lock().unwrap().sound.last().unwrap().crossfade_ms(),
        10_000
    );
    // A length that got past the page is held inside its range.
    set(
        &mut router,
        SoundChange {
            crossfade_secs: Some(200),
            ..SoundChange::default()
        },
    );
    assert_eq!(router.settings_snapshot().sound.crossfade_secs, 12);
    set(
        &mut router,
        SoundChange {
            crossfade: Some(false),
            ..SoundChange::default()
        },
    );
    let last = shared.lock().unwrap().sound.last().copied().unwrap();
    assert_eq!(last.crossfade_ms(), 0, "off means no fade at any length");
    assert_eq!(
        last.crossfade_secs, 12,
        "and the length is kept for next time"
    );
}

#[test]
fn a_crossfade_chosen_while_a_streaming_song_plays_is_saved_and_waits_for_the_next_local_song() {
    let (mut router, shared) = router();
    router.apple.active = Some(EntryId::from_raw(1));
    let answer = set(
        &mut router,
        SoundChange {
            crossfade: Some(true),
            crossfade_secs: Some(4),
            normalization: Some(Normalization::Track),
            ..SoundChange::default()
        },
    );
    assert!(matches!(answer[0], Outbound::Settings(_)));
    assert!(sound_of(&answer).crossfade);
    let saved = router.take_prefs_to_save().expect("saved at once").sound;
    assert_eq!(saved.crossfade_ms(), 4_000);
    assert_eq!(saved.normalization, Normalization::Track);

    // The Apple song ends; the engine already holds the choice for the local songs that follow.
    router.apple.active = None;
    let heard = shared.lock().unwrap().sound.last().copied();
    assert_eq!(heard, Some(saved));
}

#[test]
fn a_change_that_touches_the_equalizer_is_refused_whole_while_a_streaming_song_plays() {
    let (mut router, shared) = router();
    router.soundcloud.active = Some(EntryId::from_raw(1));
    let answer = set(
        &mut router,
        SoundChange {
            eq_on: Some(true),
            crossfade: Some(true),
            ..SoundChange::default()
        },
    );
    assert!(matches!(
        answer[0],
        Outbound::Error {
            code: IpcError::NotAllowed
        }
    ));
    assert!(!sound_of(&answer).crossfade);
    assert!(router.take_prefs_to_save().is_none());
    assert!(shared.lock().unwrap().sound.is_empty());
}

fn curves(router: &mut Router) -> Vec<banana_core::sound::Steps> {
    let curve = |request| match request {
        AppleRequest::Equalizer(steps) => Some(steps),
        _ => None,
    };
    let requests = router.take_apple_requests();
    requests.into_iter().filter_map(curve).collect()
}

#[test]
fn apple_music_gets_the_equalizer_only_after_the_listener_said_yes_and_the_answer_is_saved() {
    let bass = EqPreset::BassBoost.steps().unwrap();
    let (mut router, _) = router();
    assert!(router.enable_apple());
    router.apple.active = Some(EntryId::from_raw(1));
    let change = SoundChange {
        eq_on: Some(true),
        preset: Some(EqPreset::BassBoost),
        ..SoundChange::default()
    };
    let answer = set(&mut router, change);
    assert!(
        sound_of(&answer).eq_on,
        "not asked yet, so nothing is locked"
    );
    assert_eq!(sound_of(&answer).apple_eq, AppleEqualizer::Ask);
    assert!(curves(&mut router).is_empty());

    let say = |router: &mut Router, yes| {
        let apple_eq = Some(yes);
        set(
            router,
            SoundChange {
                apple_eq,
                ..SoundChange::default()
            },
        )
    };
    assert_eq!(
        sound_of(&say(&mut router, true)).apple_eq,
        AppleEqualizer::On
    );
    assert_eq!(curves(&mut router), [bass]);
    let saved = router.take_prefs_to_save().expect("saved");
    assert_eq!(saved.sound.apple_eq, AppleEqualizer::On);

    say(&mut router, false);
    assert_eq!(curves(&mut router), [[0; 10]], "and taken back at once");
    let refused = set(&mut router, change);
    assert!(matches!(
        refused[0],
        Outbound::Error {
            code: IpcError::NotAllowed
        }
    ));
    say(&mut router, true);
    assert_eq!(
        curves(&mut router),
        [bass],
        "the answer can be changed while the song plays"
    );

    // The next start: the saved answer reaches the player without a question.
    let (mut next, _) = self::router();
    next.set_preferences(saved);
    assert!(curves(&mut next).is_empty(), "no Apple route yet");
    assert!(next.enable_apple());
    assert_eq!(curves(&mut next), [bass]);
}

#[test]
fn the_quality_of_streamed_songs_is_saved_once_and_apple_hears_only_what_changes_for_it() {
    use banana_core::sound::{AppleQuality, SpotifyQuality};
    use banana_ipc::settings::StreamQualityChange;
    let told = |router: &mut Router| -> Vec<u16> {
        let requests = router.take_apple_requests();
        let kbps = |request| match request {
            AppleRequest::Quality(kbps) => Some(kbps),
            _ => None,
        };
        requests.into_iter().filter_map(kbps).collect()
    };
    let (mut router, _) = router();
    assert!(router.enable_apple());
    assert_eq!(told(&mut router), [256], "the highest, from the start");

    // Chosen while High quality streaming is on: kept, and nothing changes yet.
    let choices = StreamQualityChange {
        spotify: Some(SpotifyQuality::Kbps96),
        apple: Some(AppleQuality::Kbps64),
        ..StreamQualityChange::default()
    };
    router.relay(Inbound::SetStreamQuality(choices));
    assert_eq!(told(&mut router), [0_u16; 0]);
    let saved = router.take_prefs_to_save().expect("saved");
    assert_eq!(saved.stream_quality.spotify_kbps(), 320);

    let manual = StreamQualityChange {
        highest: Some(false),
        ..StreamQualityChange::default()
    };
    router.relay(Inbound::SetStreamQuality(manual));
    assert_eq!(told(&mut router), [64]);
    let saved = router.take_prefs_to_save().expect("saved");
    assert_eq!(saved.stream_quality.spotify_kbps(), 96);
    router.relay(Inbound::SetStreamQuality(manual));
    assert_eq!(told(&mut router), [0_u16; 0]);
    assert!(router.take_prefs_to_save().is_none(), "the same again");
}
