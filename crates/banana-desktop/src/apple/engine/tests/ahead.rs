//! The next Apple song handed over early. The real queue and the real engine run against a stand-in for MusicKit that, like
//! MusicKit, runs into the song behind the playing one by itself.

use super::*;
use banana_apple::protocol::{Queue, QueueItem};
use banana_core::queue::{Origin, RepeatMode};
use banana_core::session::{Command, QueueSnapshot};
use banana_core::undo::UndoScope;
use banana_host::{AppleRequest, HostMode, Router};
use banana_ipc::Inbound;
use std::collections::VecDeque;

const STEP: u64 = 50;
const SONG_MS: u32 = 40_000;
/// From a new queue to the first sound.
const LOAD_MS: u32 = 3_000;
/// From a command to its effect.
const LAG_MS: u64 = 40;
/// MusicKit asks Apple about a song before it goes into the queue.
const LOOKUP_MS: u64 = 300;

#[derive(Default)]
struct Kit {
    now: u64,
    inbox: VecDeque<(u64, HelperCommand)>,
    log: Vec<HelperCommand>,
    queue: Vec<String>,
    at: usize,
    position_ms: u32,
    loading_ms: u32,
    playing: bool,
    /// The song asked for, and when it gets into the queue.
    coming: Option<(u64, String)>,
    /// MusicKit says that the first song ended before it names the second one.
    says_ended: bool,
    out: Vec<Event>,
    /// Every stretch of sound: the song, where it started and how long it lasted. A silence has no name.
    heard: Vec<(String, u32, u32)>,
    last_id: u32,
}

impl HelperPort for Kit {
    fn send(&mut self, command: &HelperCommand) -> Result<u32, CommandError> {
        self.inbox.push_back((self.now + LAG_MS, command.clone()));
        self.log.push(command.clone());
        self.last_id += 1;
        Ok(self.last_id)
    }
    fn set_restore_target(&mut self, _: Option<RestoreTarget>) -> Result<(), CommandError> {
        Ok(())
    }
    fn retry(&mut self) {}
    fn rest_after(&mut self, _: Option<Duration>) {}
}

impl Kit {
    fn state(&mut self, playback: Playback) {
        let index = i32::try_from(self.at).unwrap();
        self.out.push(Event::State(PlayerState {
            playback,
            volume: 1.0,
            index,
        }));
    }

    fn names(&mut self) {
        let track = |id: &String| TrackInfo {
            id: id.clone(),
            title: PlainText::sanitize("t"),
            artist: PlainText::sanitize("a"),
            album: PlainText::sanitize("b"),
            duration_ms: SONG_MS,
            artwork: None,
        };
        let playing = track(&self.queue[self.at]);
        self.out.push(Event::NowPlaying(NowPlaying::Item(playing)));
        self.tells_queue();
    }

    fn tells_queue(&mut self) {
        let item = |id: &String| QueueItem {
            id: id.clone(),
            title: PlainText::sanitize("t"),
            artist: PlainText::sanitize("a"),
            duration_ms: SONG_MS,
        };
        self.out.push(Event::Queue(Queue {
            index: i32::try_from(self.at).unwrap(),
            items: self.queue.iter().map(item).collect(),
        }));
    }

    fn run(&mut self, command: HelperCommand) {
        match command {
            HelperCommand::SetQueue { ids, .. } => {
                self.queue = ids;
                (self.at, self.position_ms, self.loading_ms) = (0, 0, LOAD_MS);
                self.playing = false;
                self.coming = None;
                self.names();
            }
            HelperCommand::Play => {
                self.playing = true;
                if self.loading_ms == 0 {
                    self.state(Playback::Playing);
                }
            }
            HelperCommand::Pause => {
                self.playing = false;
                self.state(Playback::Paused);
            }
            HelperCommand::Seek { seconds } => self.position_ms = (seconds * 1_000.0) as u32,
            HelperCommand::PrepareNext { id } => {
                self.queue.truncate(self.at + 1);
                self.coming = id.map(|id| (self.now + LOOKUP_MS, id));
                self.tells_queue();
            }
            _ => {}
        }
    }

    fn hear(&mut self, song: &str, from: u32) {
        let step = STEP as u32;
        match self.heard.last_mut() {
            Some((last, start, length))
                if last == song && (song.is_empty() || *start + *length == from) =>
            {
                *length += step;
            }
            _ => self.heard.push((song.to_owned(), from, step)),
        }
    }

    fn step(&mut self) -> Vec<Event> {
        self.now += STEP;
        while self.inbox.front().is_some_and(|(due, _)| *due <= self.now) {
            let (_, command) = self.inbox.pop_front().unwrap();
            self.run(command);
        }
        if let Some((_, id)) = self.coming.take_if(|(due, _)| *due <= self.now) {
            self.queue.push(id);
            self.tells_queue();
        }
        if self.playing && self.loading_ms > 0 {
            self.loading_ms -= STEP as u32;
            if self.loading_ms == 0 {
                self.state(Playback::Playing);
            }
            self.hear("", 0);
        } else if self.playing {
            let (song, from) = (self.queue[self.at].clone(), self.position_ms);
            self.hear(&song, from);
            self.position_ms += STEP as u32;
            if self.position_ms >= SONG_MS {
                self.end();
            } else if self.now.is_multiple_of(250) {
                self.out.push(Event::Time(Time {
                    seconds: f64::from(self.position_ms) / 1_000.0,
                    duration_seconds: Some(f64::from(SONG_MS) / 1_000.0),
                }));
            }
        } else {
            self.hear("", 0);
        }
        std::mem::take(&mut self.out)
    }

    fn end(&mut self) {
        if self.at + 1 < self.queue.len() {
            if self.says_ended {
                self.state(Playback::Paused);
                self.state(Playback::Ended);
            }
            self.at += 1;
            self.position_ms = 0;
            self.names();
            if self.says_ended {
                self.state(Playback::Playing);
            }
        } else {
            self.playing = false;
            // In this order, as recorded from the real player.
            self.state(Playback::Paused);
            self.state(Playback::Ended);
            self.state(Playback::Stopped);
        }
    }
}

struct World {
    router: Router,
    engine: AppleEngine,
    kit: Kit,
}

fn song(id: u32) -> TrackMeta {
    TrackMeta {
        identity: TrackIdentity::Catalog(CatalogId::new(id.to_string()).unwrap()),
        library_id: None,
        title: PlainText::sanitize(&id.to_string()),
        artist: PlainText::sanitize("a"),
        album: None,
        duration_ms: Some(SONG_MS),
    }
}

impl World {
    /// Song 101 plays, and 102 and 103 follow it.
    fn new(says_ended: bool) -> Self {
        let mut router = Router::new(HostMode::Local);
        assert!(router.start_apple_route());
        router.apple_event(AppleEvent::Tracks((101..=109).map(song).collect()));
        let mut world = Self {
            router,
            engine: AppleEngine::default(),
            kit: Kit {
                says_ended,
                ..Kit::default()
            },
        };
        world.command(Command::PlayNow {
            track: song(101),
            origin: Origin::Pick,
        });
        for id in [102, 103] {
            world.command(Command::AddToEnd { track: song(id) });
        }
        world.run(5_000);
        assert_eq!(world.shows(), ("101".into(), true));
        world
    }

    fn now(&self) -> Duration {
        ms(self.kit.now)
    }

    fn command(&mut self, command: Command) {
        self.router.relay(Inbound::Command(command));
        self.pass_on();
    }

    fn take(&mut self, out: Vec<EngineOut>) {
        for out in out {
            if let EngineOut::Event(event) = out {
                self.router.apple_event(event);
            }
        }
    }

    /// The router's requests, as the worker hands them to the engine.
    fn pass_on(&mut self) {
        loop {
            self.router.advance_stream_fade(self.kit.now);
            let requests = self.router.take_apple_requests();
            if requests.is_empty() {
                return;
            }
            for request in requests {
                let now = self.now();
                match request {
                    AppleRequest::Player(command) => {
                        let out = self.engine.player(now, command, &mut self.kit);
                        self.take(out);
                    }
                    AppleRequest::PrepareNext(next) => {
                        let next = next.map(|(entry, id)| (entry, id.as_str().to_owned()));
                        self.engine.prepare_next(next, &mut self.kit);
                    }
                    _ => {}
                }
            }
        }
    }

    fn run(&mut self, time_ms: u64) {
        for _ in 0..time_ms / STEP {
            for happened in self.kit.step() {
                let now = self.now();
                let out = self.engine.notice(now, event(happened), &mut self.kit);
                self.take(out);
            }
            let now = self.now();
            let out = self.engine.tick(now, &mut self.kit);
            self.take(out);
            if self.kit.now % 250 == 100 {
                self.router.tick(self.kit.now);
            }
            self.pass_on();
        }
    }

    /// Until song 101 has this much left. Below zero that is after its end.
    fn until_left(&mut self, left_ms: i64) {
        while self.kit.at == 0 && self.kit.queue[0] == "101" && self.kit.playing {
            if i64::from(SONG_MS - self.kit.position_ms) <= left_ms {
                return;
            }
            self.run(STEP);
        }
        if left_ms < 0 {
            self.run(left_ms.unsigned_abs());
        }
    }

    /// The song Banana shows, and whether it says that it plays.
    fn shows(&self) -> (String, bool) {
        match self.router.snapshot() {
            QueueSnapshot::Open {
                current: Some(view),
                playing,
                ..
            } => (view.entry.track.title.as_str().to_owned(), playing),
            other => panic!("no song: {other:?}"),
        }
    }

    /// The songs that were heard, in order, without the silences.
    fn songs(&self) -> Vec<&(String, u32, u32)> {
        let heard = self.kit.heard.iter();
        heard.filter(|(song, ..)| !song.is_empty()).collect()
    }

    fn queues(&self) -> usize {
        let log = self.kit.log.iter();
        log.filter(|command| matches!(command, HelperCommand::SetQueue { .. }))
            .count()
    }

    fn handed_over(&self) -> Vec<Option<&str>> {
        let log = self.kit.log.iter();
        log.filter_map(|command| match command {
            HelperCommand::PrepareNext { id } => Some(id.as_deref()),
            _ => None,
        })
        .collect()
    }

    /// Whatever happened, the player plays what Banana shows, or nothing when Banana shows a pause.
    fn agrees(&self, what: &str) {
        let (song, playing) = self.shows();
        assert_eq!(self.kit.playing, playing, "{what}: {song}");
        if playing {
            assert_eq!(self.kit.queue[self.kit.at], song, "{what}");
        }
    }
}

#[test]
fn songs_follow_each_other_without_a_silence_and_without_a_second_load() {
    for says_ended in [false, true] {
        let mut world = World::new(says_ended);
        world.run(90_000);
        let songs = world.songs();
        assert_eq!(
            songs[..2],
            [
                &("101".to_owned(), 0, SONG_MS),
                &("102".to_owned(), 0, SONG_MS)
            ],
            "{says_ended}"
        );
        assert_eq!(world.queues(), 1, "{:?}", world.kit.log);
        assert_eq!(world.handed_over(), [Some("102"), Some("103")]);
        assert_eq!(world.shows(), ("103".into(), true));
        // The only silence is the first load.
        let silent = world.kit.heard.iter().filter(|(song, ..)| song.is_empty());
        assert_eq!(silent.count(), 1, "{:?}", world.kit.heard);
    }
}

#[test]
fn a_song_that_is_ready_is_not_shown_before_it_plays() {
    let mut world = World::new(false);
    world.until_left(1_000);
    assert_eq!(world.handed_over(), [Some("102")]);
    assert_eq!(world.kit.queue, ["101", "102"]);
    assert_eq!(world.shows(), ("101".into(), true));
    // It is paused before the end and stays that way: the next one never counts as played.
    world.command(Command::TogglePlay);
    world.run(60_000);
    assert_eq!(world.shows(), ("101".into(), false));
    assert!(world.songs().iter().all(|(song, ..)| song == "101"));
    // Going on ends it, and then the next one plays.
    world.command(Command::TogglePlay);
    world.run(6_000);
    assert_eq!(world.shows(), ("102".into(), true));
    world.agrees("after the pause");
}

#[test]
fn it_is_handed_over_only_near_the_end_and_again_when_up_next_changes() {
    let mut world = World::new(false);
    world.command(Command::SeekCommit { position_ms: 1_000 });
    world.until_left(30_500);
    assert!(world.handed_over().is_empty());
    world.until_left(20_000);
    assert_eq!(world.handed_over(), [Some("102")]);
    world.command(Command::PlayNext { track: song(109) });
    world.run(1_000);
    assert_eq!(world.handed_over(), [Some("102"), Some("109")]);
    assert_eq!(world.kit.queue, ["101", "109"]);
    // Undo brings the old order back, and Repeat one lets nothing follow.
    world.command(Command::Undo {
        scope: UndoScope::Global,
    });
    world.run(1_000);
    assert_eq!(world.kit.queue, ["101", "102"]);
    world.command(Command::SetRepeat {
        mode: RepeatMode::One,
    });
    world.run(1_000);
    assert_eq!(world.kit.queue, ["101"]);
    assert_eq!(world.handed_over().last(), Some(&None));
    world.run(22_000);
    assert_eq!(world.shows(), ("101".into(), true));
    world.agrees("repeat one");
    assert_eq!(world.queues(), 1, "Repeat one jumps back, as before");
}

/// The hard part: something happens in the very moment in which the player runs into the next song. Every time from two seconds
/// before the end to two seconds after it, in steps of 50 ms. `right` are the songs that may play in the end.
fn around_the_change(name: &str, action: &Command, right: &[&str]) {
    // Each time is a run of its own, so they share the work.
    std::thread::scope(|scope| {
        for part in 0..4 {
            scope.spawn(move || {
                for says_ended in [false, true] {
                    for left_ms in (-2_000..=2_000).step_by(50).skip(part).step_by(4) {
                        one_change(name, action, right, left_ms, says_ended);
                    }
                }
            });
        }
    });
}

fn one_change(name: &str, action: &Command, right: &[&str], left_ms: i64, says_ended: bool) {
    let what = format!("{name}, {left_ms} ms before the end, {says_ended}");
    let mut world = World::new(says_ended);
    world.command(Command::SeekCommit {
        position_ms: SONG_MS - 5_000,
    });
    world.until_left(left_ms);
    let before = world.kit.heard.len();
    let (shown, _) = world.shows();
    world.command(action.clone());
    world.run(10_000);
    world.agrees(&what);
    let (song, playing) = world.shows();
    assert!(right.contains(&song.as_str()), "{what}: {song}");
    assert_eq!(playing, name != "pause", "{what}");
    // A song that is neither the one from before nor the right one is not heard for longer than its stop takes.
    for (heard, _, length) in &world.kit.heard[before..] {
        let fine = heard.is_empty() || *heard == song || *heard == shown;
        assert!(fine || *length <= 250, "{what}: {heard} for {length} ms");
    }
    if name == "pause" {
        world.command(Command::TogglePlay);
        world.run(10_000);
        world.agrees(&what);
        // A pause in the moment between the two puts the first one back to its start, with or without the early song.
        let (song, playing) = world.shows();
        assert!(playing && right.contains(&song.as_str()), "{what}: {song}");
    }
}

#[test]
fn next_around_the_change() {
    around_the_change("next", &Command::Next, &["102", "103"]);
}

#[test]
fn previous_around_the_change() {
    around_the_change("previous", &Command::Previous, &["101", "102"]);
}

#[test]
fn a_pause_around_the_change() {
    around_the_change("pause", &Command::TogglePlay, &["101", "102"]);
}

#[test]
fn another_next_song_around_the_change() {
    let action = Command::PlayNext { track: song(109) };
    around_the_change("another song next", &action, &["109", "102"]);
}

#[test]
fn repeat_one_around_the_change() {
    let mode = RepeatMode::One;
    around_the_change("repeat one", &Command::SetRepeat { mode }, &["101", "102"]);
}

#[test]
fn repeat_all_around_the_change() {
    let mode = RepeatMode::All;
    around_the_change("repeat all", &Command::SetRepeat { mode }, &["102"]);
}

#[test]
fn a_jump_back_around_the_change() {
    let action = Command::SeekCommit { position_ms: 5_000 };
    around_the_change("a jump back", &action, &["101", "102"]);
}

#[test]
fn another_song_around_the_change() {
    let action = Command::PlayNow {
        track: song(108),
        origin: Origin::Pick,
    };
    around_the_change("play another", &action, &["108"]);
}

#[test]
fn a_song_that_does_not_come_is_loaded_after_all() {
    // The player says that the song is behind the playing one, and then stops there.
    let mut world = World::new(true);
    world.until_left(200);
    world.kit.queue.truncate(1);
    world.run(10_000);
    assert_eq!(world.queues(), 2);
    assert_eq!(world.shows(), ("102".into(), true));
    world.agrees("loaded after all");
}

#[test]
fn a_failure_of_the_song_that_gets_ready_leaves_the_playing_one_alone() {
    let mut world = World::new(false);
    world.until_left(15_000);
    let broken = || {
        Event::Error(HelperError {
            code: ErrorCode::PlaybackFailed,
            message: "NETWORK_ERROR: network".into(),
        })
    };
    world.kit.out.extend([broken(), broken()]);
    world.run(1_000);
    assert_eq!(world.shows(), ("101".into(), true));
    world.agrees("the playing song");
    assert_eq!(world.handed_over(), [Some("102"), None]);
    world.run(25_000);
    assert_eq!(world.shows(), ("102".into(), true));
    assert_eq!(world.queues(), 2, "it is loaded when its turn comes");
    // The same failure without a song that gets ready is about the playing one.
    world.kit.out.push(broken());
    world.run(STEP);
    assert!(!world.engine.current.as_ref().unwrap().started);
}

/// MusicKit does not say which song a failure is about. The playing one goes on from where it stopped.
#[test]
fn a_failure_of_the_playing_song_near_its_end_is_not_put_down_to_the_next_one() {
    for says_stopped in [true, false] {
        let mut world = World::new(false);
        world.until_left(15_000);
        assert_eq!(world.handed_over(), [Some("102")]);
        world.kit.playing = false;
        world.kit.out.push(Event::Error(HelperError {
            code: ErrorCode::PlaybackFailed,
            message: "NETWORK_ERROR: network".into(),
        }));
        if says_stopped {
            world.kit.state(Playback::Stopped);
        }
        world.run(10_000);
        assert_eq!(world.shows(), ("101".into(), true), "{says_stopped}");
        world.agrees("the song that failed");
        assert_eq!(world.queues(), 2, "{says_stopped}: loaded once more");
        let songs = world.songs();
        let (before, after) = (songs[0], songs[1]);
        assert_eq!(after.0, "101");
        assert!(after.1.abs_diff(before.1 + before.2) <= 500, "{songs:?}");
    }
}

#[test]
fn the_same_song_twice_in_a_row_is_loaded_as_before() {
    let mut world = World::new(false);
    world.command(Command::PlayNext { track: song(101) });
    world.run(50_000);
    assert!(world.handed_over().iter().all(|id| *id != Some("101")));
    assert_eq!(world.queues(), 2);
    assert_eq!(world.shows(), ("101".into(), true));
}
