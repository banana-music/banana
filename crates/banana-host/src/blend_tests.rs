//! A blend between two players, as the router runs it: what each player is told, in which order, and what the queue shows.

use super::*;
use banana_core::ids::{CatalogId, EntryId, LocalId, SourceId};
use banana_core::sound::SoundSettings;
use banana_core::soundcloud::Permalink;
use banana_playback::{EngineError, EngineKind};
use std::sync::{Arc, Mutex};

const LENGTH: u32 = 200_000;

#[derive(Debug, PartialEq)]
enum Told {
    Command(Box<PlayerCommand>),
    Gain(u16),
}

#[derive(Default)]
struct Pc {
    told: Vec<Told>,
    reports: Vec<PlayerReport>,
}

struct Engine(Arc<Mutex<Pc>>);

impl PlaybackEngine for Engine {
    fn kind(&self) -> EngineKind {
        EngineKind::Native
    }

    fn apply(&mut self, command: &PlayerCommand) -> Result<(), EngineError> {
        self.0
            .lock()
            .unwrap()
            .told
            .push(Told::Command(Box::new(command.clone())));
        Ok(())
    }

    fn drain_reports(&mut self) -> Vec<PlayerReport> {
        std::mem::take(&mut self.0.lock().unwrap().reports)
    }

    fn set_gain(&mut self, gain: u16) {
        self.0.lock().unwrap().told.push(Told::Gain(gain));
    }

    fn shapes_sound(&self) -> bool {
        true
    }
}

fn song(name: &str) -> TrackMeta {
    let (kind, number) = name.split_at(2);
    let identity = match kind {
        "sc" => TrackIdentity::SoundCloud(
            Permalink::parse(&format!("https://soundcloud.com/artist/song-{number}")).unwrap(),
        ),
        "am" => TrackIdentity::Catalog(CatalogId::new(format!("10{number}")).unwrap()),
        _ => TrackIdentity::Local(LocalId::parse(&format!("l.{number:0>32}")).unwrap()),
    };
    TrackMeta {
        identity,
        library_id: None,
        title: PlainText::sanitize(name),
        artist: PlainText::sanitize("Artist"),
        album: None,
        duration_ms: Some(LENGTH),
    }
}

struct Test {
    router: Router,
    pc: Arc<Mutex<Pc>>,
    now: u64,
}

impl Test {
    /// The songs play as one list, with a crossfade of six seconds.
    fn new(songs: &[&str]) -> Self {
        let pc = Arc::new(Mutex::new(Pc::default()));
        let mut router = Router::with_local(Box::new(Engine(pc.clone())), LocalLibrary::default());
        router.enable_soundcloud();
        assert!(router.enable_apple());
        Self::with(router, pc, songs)
    }

    fn with(mut router: Router, pc: Arc<Mutex<Pc>>, songs: &[&str]) -> Self {
        router.set_preferences(Preferences {
            volume: 35,
            sound: SoundSettings {
                crossfade: true,
                ..SoundSettings::default()
            },
            ..Preferences::default()
        });
        let mut t = Self {
            router,
            pc,
            now: 1_000,
        };
        t.input(Command::StartCollection {
            source: SourceRef {
                kind: SourceKind::Playlist,
                id: SourceId::new("list").unwrap(),
                title: PlainText::sanitize("List"),
            },
            tracks: songs.iter().map(|name| song(name)).collect(),
            start_at: 0,
            picked: false,
        });
        t.clear();
        t
    }

    fn input(&mut self, command: Command) {
        let _ = self.router.apply(Input::Command(command));
        self.step();
    }

    fn step(&mut self) -> Vec<Outbound> {
        self.router.advance_stream_fade(self.now)
    }

    fn clear(&mut self) {
        self.pc.lock().unwrap().told.clear();
        let _ = self.router.take_apple_requests();
        let _ = self.router.take_soundcloud_lead();
        let _ = self.router.take_soundcloud_commands();
        let _ = self.router.take_soundcloud_fade();
    }

    fn current(&self) -> (EntryId, String, Option<u32>) {
        let QueueSnapshot::Open {
            current: Some(view),
            crossfade_ms,
            ..
        } = self.router.snapshot()
        else {
            panic!("a song");
        };
        let title = view.entry.track.title.as_str().to_owned();
        (view.entry.id, title, crossfade_ms)
    }

    /// The player of the current song says this.
    fn says(&mut self, report: impl Fn(EntryId) -> PlayerReport) {
        let (entry, title, _) = self.current();
        let report = report(entry);
        let _ = match &title[..2] {
            "sc" => self.router.report_soundcloud(report),
            "am" => self.router.apple_event(AppleEvent::Report(report)),
            _ => {
                self.pc.lock().unwrap().reports.push(report);
                self.router.tick(self.now)
            }
        };
    }

    fn plays_at(&mut self, position_ms: u32) {
        self.says(|entry| PlayerReport::Started { entry });
        self.step();
        for position_ms in [position_ms - 250, position_ms] {
            self.now += 250;
            self.says(|entry| PlayerReport::Position { entry, position_ms });
        }
    }

    /// The current song reached the place where the blend starts.
    fn blend(&mut self) -> Vec<Outbound> {
        self.plays_at(LENGTH - 6_400);
        self.clear();
        self.now += 100;
        self.step()
    }

    fn wait(&mut self, ms: u64) {
        for _ in 0..ms / 50 {
            self.now += 50;
            self.step();
        }
    }

    fn told_pc(&self) -> Vec<Told> {
        std::mem::take(&mut self.pc.lock().unwrap().told)
    }

    /// The titles of the songs a list of commands loads; an empty one for a window without a song.
    fn loads(commands: &[PlayerCommand]) -> Vec<String> {
        let loaded = commands.iter().filter_map(|command| match command {
            PlayerCommand::LoadWindow(window) => Some(
                window
                    .current
                    .as_ref()
                    .map_or(String::new(), |slot| slot.track.title.as_str().to_owned()),
            ),
            _ => None,
        });
        loaded.collect()
    }

    fn pc_loads(told: &[Told]) -> Vec<String> {
        let commands: Vec<_> = told
            .iter()
            .filter_map(|told| match told {
                Told::Command(command) => Some((**command).clone()),
                Told::Gain(_) => None,
            })
            .collect();
        Self::loads(&commands)
    }

    fn apple_loads(requests: &[AppleRequest]) -> Vec<String> {
        let commands: Vec<_> = requests
            .iter()
            .filter_map(|request| match request {
                AppleRequest::Player(command) => Some(command.clone()),
                _ => None,
            })
            .collect();
        Self::loads(&commands)
    }
}

/// Listen together needs a playhead for a SoundCloud song too, though the local engine is there and gives its own.
#[test]
fn a_soundcloud_song_is_heard_where_its_widget_last_put_it() {
    let mut t = Test::new(&["sc1", "sc2"]);
    let (entry, ..) = t.current();
    t.says(|entry| PlayerReport::Started { entry });
    // The widget says play up to a second or more before its sound moves: no place until it does.
    assert_eq!(t.router.playhead(), None, "no place before the sound moves");
    t.says(|entry| PlayerReport::Position {
        entry,
        position_ms: 2500,
    });
    let head = t
        .router
        .playhead()
        .expect("the widget's song has a playhead");
    assert_eq!(
        (head.entry, head.position_ms, head.playing),
        (entry, 2500, true)
    );
}

#[test]
fn a_soundcloud_song_keeps_its_player_as_the_tail_while_the_next_one_starts_silent() {
    let mut t = Test::new(&["sc1", "sc2", "sc3"]);
    let (first, ..) = t.current();
    let shown = t.blend();
    let (second, title, crossfade_ms) = t.current();
    assert_ne!(first, second);
    assert_eq!(
        (title.as_str(), crossfade_ms),
        ("sc2", Some(6_000)),
        "the covers follow this length"
    );
    assert!(!shown.is_empty(), "the page is told at once");
    // First the tail and the silence, then the song.
    assert_eq!(
        t.router.take_soundcloud_lead(),
        [SoundCloudFade::Tail, SoundCloudFade::Gain(0)]
    );
    assert_eq!(Test::loads(&t.router.take_soundcloud_commands()), ["sc2"]);

    // A word from the player of the song before changes nothing.
    let _ = t
        .router
        .report_soundcloud(PlayerReport::Ended { entry: first });
    assert_eq!(t.current().0, second);

    t.says(|entry| PlayerReport::Started { entry });
    let mut steps = Vec::new();
    for position_ms in (0..=7_000).step_by(50) {
        t.now += 50;
        t.says(|entry| PlayerReport::Position { entry, position_ms });
        t.step();
        steps.extend(t.router.take_soundcloud_fade());
    }
    let ends = |step: &SoundCloudFade| *step == SoundCloudFade::TailEnd;
    assert_eq!(steps.iter().filter(|step| ends(step)).count(), 1);
    let end = steps.iter().position(ends).unwrap();
    let is_tail = |step: &SoundCloudFade| matches!(step, SoundCloudFade::TailGain(_));
    assert!(steps[..end].iter().filter(|step| is_tail(step)).count() > 50);
    assert!(!steps[end..].iter().any(is_tail));
    assert!(steps.contains(&SoundCloudFade::Gain(FULL_GAIN)));
    assert_eq!(t.current().2, None, "the blend is over");
    assert!(!t.router.stream_fading());
    // Never the listener's own volume.
    assert_eq!(t.router.settings_snapshot().volume, 35);
    assert!(t.router.take_prefs_to_save().is_none());
}

#[test]
fn soundcloud_songs_blend_without_a_music_folder_and_without_apple_music() {
    let mut router = Router::new(HostMode::Demo);
    router.enable_soundcloud();
    let mut t = Test::with(router, Arc::default(), &["sc1", "sc2"]);
    t.blend();
    let (_, title, crossfade_ms) = t.current();
    assert_eq!((title.as_str(), crossfade_ms), ("sc2", Some(6_000)));
    assert_eq!(
        t.router.take_soundcloud_lead(),
        [SoundCloudFade::Tail, SoundCloudFade::Gain(0)]
    );

    // With crossfade off the second song waits for the end of the first, as before.
    let mut router = Router::new(HostMode::Demo);
    router.enable_soundcloud();
    let mut t = Test::with(router, Arc::default(), &["sc1", "sc2"]);
    let _ = t.router.relay(Inbound::SetSound(SoundChange {
        crossfade: Some(false),
        ..SoundChange::default()
    }));
    t.blend();
    assert_eq!(t.current().1, "sc1");
}

#[test]
fn a_song_from_the_pc_plays_on_behind_a_streaming_one_and_is_stopped_after_its_fade() {
    for next in ["sc2", "am2"] {
        let mut t = Test::new(&["pc1", next]);
        t.plays_at(LENGTH - 14_000);
        t.clear();
        t.step();
        let prepared = t.router.take_soundcloud_lead();
        assert_eq!(
            matches!(prepared[..], [SoundCloudFade::Prepare(Some(_))]),
            next == "sc2"
        );
        t.plays_at(LENGTH - 6_400);
        t.clear();
        t.now += 100;
        t.step();
        assert_eq!(t.current().1, next);
        let told = t.told_pc();
        assert!(Test::pc_loads(&told).is_empty(), "{next} {told:?}");
        t.wait(3_000);
        let told = t.told_pc();
        assert!(told.len() > 40 && told.iter().all(|told| matches!(told, Told::Gain(1..1_000))));
        t.wait(4_000);
        let told = t.told_pc();
        let stop = told
            .iter()
            .position(|told| matches!(told, Told::Command(_)));
        assert_eq!(Test::pc_loads(&told), [""], "stopped once");
        assert_eq!(told[stop.unwrap() + 1..], [Told::Gain(FULL_GAIN)]);
    }
}

#[test]
fn a_soundcloud_player_that_was_loaded_early_goes_with_the_queue_at_a_sign_out() {
    let mut t = Test::new(&["pc1", "sc2"]);
    t.plays_at(LENGTH - 14_000);
    t.clear();
    t.step();
    assert!(matches!(
        t.router.take_soundcloud_lead()[..],
        [SoundCloudFade::Prepare(Some(_))]
    ));
    let _ = t.router.apply(Input::Account(AccountEvent::SignedOut));
    t.step();
    assert_eq!(
        t.router.take_soundcloud_lead(),
        [SoundCloudFade::Prepare(None)]
    );
    t.step();
    assert!(t.router.take_soundcloud_lead().is_empty(), "once");
}

#[test]
fn an_apple_song_plays_on_behind_the_next_one_and_is_stopped_after_its_fade() {
    for next in ["pc2", "sc2"] {
        let mut t = Test::new(&["am1", next]);
        t.blend();
        assert_eq!(t.current().1, next);
        let requests = t.router.take_apple_requests();
        assert!(Test::apple_loads(&requests).is_empty(), "{requests:?}");
        if next == "pc2" {
            let told = t.told_pc();
            assert_eq!(told[0], Told::Gain(0), "silent before its first sound");
            assert_eq!(Test::pc_loads(&told), ["pc2"]);
        }
        t.wait(3_000);
        let steps = t.router.take_apple_requests();
        assert!(steps.len() > 40);
        assert!(
            steps
                .iter()
                .all(|step| matches!(step, AppleRequest::Gain(1..1_000))),
            "{steps:?}"
        );
        t.wait(4_500);
        let end = t.router.take_apple_requests();
        assert_eq!(Test::apple_loads(&end), [""]);
        assert_eq!(end.last(), Some(&AppleRequest::Gain(FULL_GAIN)));
    }
}

#[test]
fn a_song_that_was_passed_over_does_not_stop_the_next_blend() {
    let mut t = Test::new(&["pc1", "sc2", "sc3", "am4"]);
    t.blend();
    assert_eq!(t.current().1, "sc2");
    // It can't play. The next one takes its turn, and its row stays in front of Up next.
    t.says(|entry| PlayerReport::Failed {
        entry,
        reason: banana_core::player::UnavailableReason::SoundCloudUnavailable,
    });
    t.step();
    assert_eq!(t.current().1, "sc3");
    t.wait(8_000);
    let shown = t.blend();
    assert_eq!(t.current().1, "am4", "{shown:?}");
    t.wait(8_000);
    // The last song fades in from its first sound.
    t.plays_at(1_000);
    t.plays_at(10_000);
    t.step();
    assert_eq!(
        t.router.take_apple_requests().last(),
        Some(&AppleRequest::Gain(FULL_GAIN))
    );
    // Only the row of the song that failed is left: nothing follows, so this one plays to its end at full volume.
    t.plays_at(LENGTH - 2_000);
    t.clear();
    t.wait(1_000);
    assert_eq!(t.current().1, "am4");
    let requests = t.router.take_apple_requests();
    let quieter = |request: &AppleRequest| matches!(request, AppleRequest::Gain(0..FULL_GAIN));
    assert!(!requests.iter().any(quieter), "{requests:?}");
}

#[test]
fn two_apple_songs_and_repeat_one_only_fade() {
    let mut apple = Test::new(&["am1", "am2"]);
    apple.blend();
    apple.wait(2_000);
    assert_eq!(apple.current().1, "am1");
    let mut again = Test::new(&["sc1", "sc2"]);
    again.input(Command::SetRepeat {
        mode: RepeatMode::One,
    });
    again.blend();
    again.plays_at(LENGTH - 1_500);
    again.wait(1_000);
    assert_eq!(again.current().1, "sc1");
    let steps = again.router.take_soundcloud_fade();
    assert!(
        steps
            .iter()
            .any(|step| matches!(step, SoundCloudFade::Gain(1..500)))
    );
    // Repeat for the whole list blends the last song into the first.
    let mut all = Test::new(&["sc1"]);
    all.input(Command::SetRepeat {
        mode: RepeatMode::All,
    });
    let (first, ..) = all.current();
    all.blend();
    assert_ne!(all.current().0, first);
}

#[test]
fn next_previous_pause_and_seek_during_a_blend_leave_one_song() {
    // Back to a song from the PC while the one before still sounds: the window that waited must not stop the new one.
    let mut t = Test::new(&["pc1", "sc2", "pc3"]);
    t.blend();
    t.wait(1_000);
    t.clear();
    t.input(Command::Next);
    t.wait(8_000);
    assert_eq!(Test::pc_loads(&t.told_pc()), ["", "pc3"]);
    assert!(
        t.router
            .take_soundcloud_commands()
            .contains(&PlayerCommand::ResetSession)
    );

    // Previous goes back to the very song that is the tail. Its player still has it near its end, so it is stopped first and
    // then starts again.
    for first in ["am1", "pc1"] {
        let mut t = Test::new(&[first, "sc2", "am3"]);
        t.blend();
        t.wait(1_000);
        t.clear();
        t.input(Command::Previous);
        assert_eq!(t.current().1, first);
        t.wait(8_000);
        let told = t.told_pc();
        let requests = t.router.take_apple_requests();
        let (loads, starts_at) = if first == "am1" {
            let starts_at = requests.iter().find_map(|request| match request {
                AppleRequest::Player(PlayerCommand::LoadWindow(window)) => {
                    window.current.as_ref().map(|_| window.position_ms)
                }
                _ => None,
            });
            (Test::apple_loads(&requests), starts_at)
        } else {
            let starts_at = told.iter().find_map(|told| match told {
                Told::Command(command) => match &**command {
                    PlayerCommand::LoadWindow(window) => {
                        window.current.as_ref().map(|_| window.position_ms)
                    }
                    _ => None,
                },
                Told::Gain(_) => None,
            });
            (Test::pc_loads(&told), starts_at)
        };
        assert_eq!(loads, ["", first]);
        assert_eq!(starts_at, Some(0));
    }

    for command in [
        Command::TogglePlay,
        Command::SeekCommit { position_ms: 9_000 },
        Command::Next,
    ] {
        let mut t = Test::new(&["sc1", "sc2", "sc3"]);
        t.blend();
        t.says(|entry| PlayerReport::Started { entry });
        t.wait(500);
        t.clear();
        t.input(command.clone());
        let steps = t.router.take_soundcloud_fade();
        assert!(
            steps.contains(&SoundCloudFade::TailEnd),
            "{command:?} {steps:?}"
        );
        let mut t = Test::new(&["pc1", "sc2", "sc3"]);
        t.blend();
        t.says(|entry| PlayerReport::Started { entry });
        t.wait(500);
        t.clear();
        t.input(command.clone());
        assert_eq!(Test::pc_loads(&t.told_pc()), [""], "{command:?}");
    }
}

#[test]
fn a_pause_during_a_blend_ends_it_on_the_page_too() {
    for songs in [["sc1", "sc2"], ["pc1", "sc2"], ["sc1", "pc2"]] {
        let mut t = Test::new(&songs);
        t.blend();
        t.says(|entry| PlayerReport::Started { entry });
        t.wait(500);
        assert_eq!(t.current().2, Some(6_000), "{songs:?}");
        t.input(Command::TogglePlay);
        assert_eq!(t.current().1, songs[1]);
        assert_eq!(t.current().2, None, "{songs:?}");
        // Play goes on with the new song alone.
        t.input(Command::TogglePlay);
        t.wait(500);
        assert_eq!(t.current().2, None, "{songs:?}");
    }
}

#[test]
fn the_sleep_timer_and_a_change_of_the_queue_during_a_blend() {
    let mut t = Test::new(&["sc1", "sc2", "sc3"]);
    t.blend();
    t.says(|entry| PlayerReport::Started { entry });
    t.wait(500);
    t.clear();
    // Another next song changes nothing about the two that sound.
    t.input(Command::PlayNext { track: song("sc9") });
    t.wait(200);
    let steps = t.router.take_soundcloud_fade();
    assert!(!steps.contains(&SoundCloudFade::TailEnd), "{steps:?}");
    let _ = t.router.relay(Inbound::SleepAt { at: Some(1) });
    let _ = t.router.tick(t.now);
    t.step();
    let commands = t.router.take_soundcloud_commands();
    assert!(commands.contains(&PlayerCommand::Pause));
    let steps = t.router.take_soundcloud_fade();
    assert!(steps.contains(&SoundCloudFade::TailEnd), "{steps:?}");
}
