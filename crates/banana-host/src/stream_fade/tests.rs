use super::*;
use banana_core::{
    player::{UnavailableReason, WindowRev, WindowSlot},
    soundcloud::Permalink,
    track::{PlainText, TrackMeta},
};

const LENGTH: u32 = 6_000;
const DURATION: u32 = 200_000;

fn slot(entry: u64, service: Option<Service>) -> WindowSlot {
    let identity = match service {
        Some(Service::Apple) => {
            TrackIdentity::Catalog(banana_core::ids::CatalogId::new(entry.to_string()).unwrap())
        }
        Some(Service::SoundCloud) => TrackIdentity::SoundCloud(
            Permalink::parse(&format!("https://soundcloud.com/artist/track-{entry}")).unwrap(),
        ),
        Some(Service::Pc) | None => TrackIdentity::Local(
            banana_core::ids::LocalId::parse(&format!("l.{entry:032x}")).unwrap(),
        ),
    };
    WindowSlot {
        entry: EntryId::from_raw(entry),
        track: TrackMeta {
            identity,
            library_id: None,
            title: PlainText::sanitize("Song"),
            artist: PlainText::sanitize("Artist"),
            album: None,
            duration_ms: Some(DURATION),
        },
    }
}

/// A fade with a clock and one player that reports its position four times a second, like the real ones.
struct Test {
    fade: StreamFade,
    now: u64,
    length: u32,
    continues: bool,
    /// Apple Music, SoundCloud.
    gains: [u16; 2],
    pc: u16,
    /// The SoundCloud song before.
    tail: u16,
    stopped: Option<Service>,
}

impl Test {
    fn new() -> Self {
        Self {
            fade: StreamFade::default(),
            now: 1_000,
            length: LENGTH,
            continues: true,
            gains: [FULL_GAIN; 2],
            pc: FULL_GAIN,
            tail: FULL_GAIN,
            stopped: None,
        }
    }

    fn advance(&mut self) {
        let step = self.fade.advance(self.now, self.length, self.continues);
        self.gains[0] = step.gains[Service::Apple as usize].unwrap_or(self.gains[0]);
        self.gains[1] = step.gains[Service::SoundCloud as usize].unwrap_or(self.gains[1]);
        self.pc = step.gains[Service::Pc as usize].unwrap_or(self.pc);
        self.tail = step.soundcloud_tail.unwrap_or(self.tail);
        self.stopped = step.stop.or(self.stopped);
    }

    fn gain(&self, service: Service) -> u16 {
        match service {
            Service::Pc => self.pc,
            Service::Apple => self.gains[0],
            Service::SoundCloud => self.gains[1],
        }
    }

    /// The song before, while it plays on.
    fn tail(&self, service: Service) -> u16 {
        if service == Service::SoundCloud {
            self.tail
        } else {
            self.gain(service)
        }
    }

    /// Starts the blend into `entry` when it is time, as the router does.
    fn begin(&mut self, entry: u64, service: Service) -> Option<Blend> {
        let slot = slot(entry, Some(service));
        let next = Next {
            entry: slot.entry,
            track: &slot.track.identity,
            duration_ms: slot.track.duration_ms,
        };
        let blend = self.fade.begin(self.now, self.length, Some(&next));
        if blend.is_some() {
            if service == Service::Pc {
                self.pc = 0;
            } else {
                self.gains[service as usize - 1] = 0;
            }
            self.load(entry, Some(service), 0);
        }
        blend
    }

    fn command(&mut self, command: PlayerCommand) {
        self.fade.command(&command);
        self.advance();
    }

    fn report(&mut self, report: PlayerReport) {
        self.fade.report(&report, true, self.continues);
        self.advance();
    }

    fn load(&mut self, entry: u64, service: Option<Service>, position_ms: u32) {
        self.command(PlayerCommand::LoadWindow(PlayerWindow {
            rev: WindowRev(1),
            current: Some(slot(entry, service)),
            next: [Some(slot(entry + 1, Some(Service::Apple))), None],
            playing: true,
            position_ms,
        }));
    }

    fn started(&mut self, entry: u64) {
        self.report(PlayerReport::Started {
            entry: EntryId::from_raw(entry),
        });
    }

    fn ended(&mut self, entry: u64) {
        self.report(PlayerReport::Ended {
            entry: EntryId::from_raw(entry),
        });
    }

    /// Plays from `from` to `to`, and gives every gain `service` had on the way.
    fn play(&mut self, entry: u64, service: Service, from: u32, to: u32) -> Vec<u16> {
        let mut heard = Vec::new();
        for position_ms in (from..=to).step_by(50) {
            if (position_ms - from) % 250 == 0 {
                self.fade.report(
                    &PlayerReport::Position {
                        entry: EntryId::from_raw(entry),
                        position_ms,
                    },
                    true,
                    self.continues,
                );
            }
            self.advance();
            heard.push(self.gain(service));
            self.now += 50;
        }
        heard
    }
}

fn rises(gains: &[u16]) -> bool {
    gains.windows(2).all(|pair| pair[0] <= pair[1])
}
fn falls(gains: &[u16]) -> bool {
    gains.windows(2).all(|pair| pair[0] >= pair[1])
}
/// The largest change from one step to the next.
fn jump(gains: &[u16]) -> u16 {
    gains
        .windows(2)
        .map(|pair| pair[0].abs_diff(pair[1]))
        .max()
        .unwrap_or(0)
}

#[test]
fn one_song_fades_out_and_the_next_one_in_with_half_of_the_length_each() {
    for (first, second) in [
        (Service::Apple, Service::Apple),
        (Service::SoundCloud, Service::SoundCloud),
        (Service::SoundCloud, Service::Apple),
        (Service::Apple, Service::SoundCloud),
    ] {
        let mut t = Test::new();
        t.load(1, Some(first), 0);
        t.started(1);
        let start = t.play(1, first, 0, 10_000);
        assert!(
            start.iter().all(|gain| *gain == FULL_GAIN),
            "a song the listener picked starts at the full volume"
        );
        let before = t.play(1, first, 190_000, 196_800);
        assert!(before.iter().all(|gain| *gain == FULL_GAIN));
        let out = t.play(1, first, 196_850, 199_900);
        assert!(falls(&out), "{out:?}");
        assert!(jump(&out) <= 60, "{out:?}");
        assert_eq!(out.last(), Some(&0));

        t.ended(1);
        assert_eq!(
            t.gains,
            [0, 0],
            "nothing plays, and the next song has to start silent"
        );
        t.now += 250;
        t.load(2, Some(second), 0);
        // The song takes its time to load.
        t.now += 9_000;
        t.advance();
        assert_eq!(t.gain(second), 0);
        t.started(2);
        let rise = t.play(2, second, 0, 3_400);
        assert!(rises(&rise), "{rise:?}");
        assert!(jump(&rise) <= 60, "{rise:?}");
        assert_eq!(rise[0], 0);
        assert!(
            rise[rise.len() / 2] > 700,
            "the start of the song is not lost"
        );
        assert_eq!(t.gains, [FULL_GAIN; 2]);
        assert!(!t.fade.moving());
    }
}

#[test]
fn nothing_fades_when_crossfade_is_off() {
    let mut t = Test::new();
    t.length = 0;
    t.load(1, Some(Service::Apple), 0);
    t.started(1);
    let gains = t.play(1, Service::Apple, 190_000, 200_000);
    assert!(gains.iter().all(|gain| *gain == FULL_GAIN));
    t.ended(1);
    t.load(2, Some(Service::Apple), 0);
    assert_eq!(t.gains, [FULL_GAIN; 2]);
}

#[test]
fn switching_crossfade_off_in_the_middle_of_a_fade_gives_the_whole_volume_back() {
    let mut t = Test::new();
    t.load(1, Some(Service::SoundCloud), 0);
    t.started(1);
    t.play(1, Service::SoundCloud, 196_000, 198_500);
    assert!(t.gains[1] < 500);
    t.length = 0;
    t.advance();
    assert_eq!(t.gains, [FULL_GAIN; 2]);

    // Also between two songs, when nothing plays.
    t.length = LENGTH;
    t.ended(1);
    assert_eq!(t.gains, [0, 0]);
    t.length = 0;
    t.advance();
    assert_eq!(t.gains, [FULL_GAIN; 2]);
}

#[test]
fn the_last_song_plays_to_its_end_and_a_song_added_late_still_gets_a_smooth_fade() {
    let mut t = Test::new();
    t.continues = false;
    t.load(1, Some(Service::Apple), 0);
    t.started(1);
    let gains = t.play(1, Service::Apple, 190_000, 198_000);
    assert!(gains.iter().all(|gain| *gain == FULL_GAIN));
    t.continues = true;
    let out = t.play(1, Service::Apple, 198_050, 199_900);
    assert_eq!(out[0], FULL_GAIN);
    assert!(falls(&out) && jump(&out) <= 110, "{out:?}");
    assert_eq!(out.last(), Some(&0));
    // Taken out again: the song is the last one after all.
    t.continues = false;
    t.advance();
    assert_eq!(t.gains, [FULL_GAIN; 2]);
    t.ended(1);
    assert_eq!(t.gains, [FULL_GAIN; 2], "Play from the start is heard");
}

#[test]
fn a_pause_holds_the_fade_and_play_goes_on_with_it() {
    let mut t = Test::new();
    t.load(1, Some(Service::Apple), 0);
    t.started(1);
    t.play(1, Service::Apple, 196_000, 198_500);
    t.command(PlayerCommand::Pause);
    let held = t.gains[0];
    assert!(held > 0 && held < FULL_GAIN);
    assert!(!t.fade.moving(), "nothing to do while it stands still");
    t.now += 60_000;
    t.advance();
    assert_eq!(t.gains[0], held);
    t.command(PlayerCommand::Play);
    t.now += 400;
    t.advance();
    assert_eq!(t.gains[0], held, "not before the player says that it plays");
    t.started(1);
    let out = t.play(1, Service::Apple, 198_550, 199_900);
    assert!(
        falls(&out) && out[0] <= held && out[0] + 80 > held,
        "{held} {out:?}"
    );
}

#[test]
fn a_seek_ends_a_fade_and_one_into_the_last_seconds_fades_from_the_full_volume() {
    let mut t = Test::new();
    t.load(1, Some(Service::SoundCloud), 0);
    t.started(1);
    t.play(1, Service::SoundCloud, 196_000, 199_000);
    assert!(t.gains[1] < 300);
    t.command(PlayerCommand::Seek {
        position_ms: 50_000,
    });
    assert_eq!(t.gains[1], FULL_GAIN);
    let gains = t.play(1, Service::SoundCloud, 50_000, 52_000);
    assert!(gains.iter().all(|gain| *gain == FULL_GAIN));

    t.command(PlayerCommand::Seek {
        position_ms: 199_000,
    });
    assert_eq!(t.gains[1], FULL_GAIN);
    let out = t.play(1, Service::SoundCloud, 199_000, 199_900);
    assert!(falls(&out), "{out:?}");
    assert_eq!(out.last(), Some(&0));

    // A seek during the fade in: the listener wants to hear that place.
    t.ended(1);
    t.load(2, Some(Service::SoundCloud), 0);
    t.started(2);
    t.play(2, Service::SoundCloud, 0, 500);
    assert!(t.gains[1] < FULL_GAIN);
    t.command(PlayerCommand::Seek {
        position_ms: 90_000,
    });
    assert_eq!(t.gains[1], FULL_GAIN);
}

#[test]
fn a_skip_in_the_middle_of_a_fade_starts_the_next_song_at_the_full_volume() {
    let mut t = Test::new();
    t.load(1, Some(Service::Apple), 0);
    t.started(1);
    t.play(1, Service::Apple, 196_000, 198_500);
    t.load(2, Some(Service::Apple), 0);
    assert_eq!(t.gains, [FULL_GAIN; 2]);
    t.started(2);
    let gains = t.play(2, Service::Apple, 0, 4_000);
    assert!(gains.iter().all(|gain| *gain == FULL_GAIN));
}

#[test]
fn repeat_one_fades_the_same_song_out_and_in() {
    let mut t = Test::new();
    t.load(1, Some(Service::SoundCloud), 0);
    t.started(1);
    t.play(1, Service::SoundCloud, 196_000, 199_900);
    // The session loads the same entry, seeks to the start and plays.
    t.ended(1);
    t.load(1, Some(Service::SoundCloud), 0);
    t.command(PlayerCommand::Seek { position_ms: 0 });
    t.command(PlayerCommand::Play);
    assert_eq!(t.gains[1], 0);
    t.started(1);
    let rise = t.play(1, Service::SoundCloud, 0, 3_400);
    assert!(rises(&rise) && jump(&rise) <= 60, "{rise:?}");
    assert_eq!(rise.last(), Some(&FULL_GAIN));
    let out = t.play(1, Service::SoundCloud, 196_000, 199_900);
    assert_eq!(out.last(), Some(&0), "and out again");
}

#[test]
fn a_song_that_fails_hands_its_fade_in_to_the_next_one_and_leaves_no_song_silent() {
    let mut t = Test::new();
    t.load(1, Some(Service::SoundCloud), 0);
    t.started(1);
    t.play(1, Service::SoundCloud, 196_000, 199_900);
    t.ended(1);
    t.load(2, Some(Service::SoundCloud), 0);
    t.report(PlayerReport::Failed {
        entry: EntryId::from_raw(2),
        reason: UnavailableReason::SoundCloudUnavailable,
    });
    t.load(3, Some(Service::SoundCloud), 0);
    assert_eq!(t.gains[1], 0);
    t.started(3);
    t.play(3, Service::SoundCloud, 0, 3_400);
    assert_eq!(t.gains, [FULL_GAIN; 2]);

    // One that fails in the middle of its own fade out: whatever is picked next is heard.
    t.play(3, Service::SoundCloud, 196_000, 198_500);
    t.report(PlayerReport::Failed {
        entry: EntryId::from_raw(3),
        reason: UnavailableReason::SoundCloudUnavailable,
    });
    assert_eq!(t.gains, [FULL_GAIN; 2]);
}

#[test]
fn a_player_that_waits_for_the_network_or_gives_no_position_is_not_left_silent() {
    let mut t = Test::new();
    t.load(1, None, 0);
    t.ended(1);
    assert_eq!(t.gains, [0, 0]);
    t.load(2, Some(Service::Apple), 0);
    t.started(2);
    t.play(2, Service::Apple, 0, 1_000);
    let before = t.gains[0];
    // The song stands still: the fade waits, and does not run through it in silence.
    t.now += 20_000;
    t.advance();
    let after = t.gains[0];
    assert!(after >= before && after < FULL_GAIN);
    t.play(2, Service::Apple, 1_050, 3_400);
    assert_eq!(t.gains[0], FULL_GAIN);

    t.ended(2);
    t.load(3, Some(Service::Apple), 0);
    t.started(3);
    t.now += NO_POSITION_MS + 1;
    t.advance();
    assert_eq!(t.gains[0], FULL_GAIN, "a song without any position");
}

/// SoundCloud's widget says that it plays, and gives position zero, about a second before the first sound.
#[test]
fn a_fade_in_waits_for_the_song_to_move_and_not_only_for_the_player_to_say_that_it_plays() {
    let mut t = Test::new();
    t.load(1, Some(Service::SoundCloud), 0);
    t.started(1);
    t.play(1, Service::SoundCloud, 196_000, 199_900);
    t.ended(1);
    t.load(2, Some(Service::SoundCloud), 0);
    t.started(2);
    for _ in 0..40 {
        t.report(PlayerReport::Position {
            entry: EntryId::from_raw(2),
            position_ms: 0,
        });
        assert_eq!(t.gains[1], 0);
        t.now += 50;
    }
    let rise = t.play(2, Service::SoundCloud, 250, 3_400);
    assert!(rise[0] == 0 && rises(&rise), "{rise:?}");
    assert!(jump(&rise) <= 60, "{rise:?}");
    assert_eq!(t.gains, [FULL_GAIN; 2]);
}

#[test]
fn a_first_position_from_the_end_of_the_song_before_does_not_keep_the_song_silent() {
    for stale in 1..=3 {
        let mut test = Test::new();
        test.play(1, Service::Apple, DURATION - 5_000, DURATION - 100);
        test.ended(1);
        test.load(2, Some(Service::Apple), 0);
        test.started(2);
        let mut gains = Vec::new();
        for step in 0..100_u32 {
            if step % 5 == 0 {
                let late = step / 5 < stale;
                test.report(PlayerReport::Position {
                    entry: EntryId::from_raw(2),
                    position_ms: if late { DURATION - 100 } else { step * 50 },
                });
            }
            test.advance();
            gains.push(test.gain(Service::Apple));
            test.now += FADE_STEP_MS;
        }
        assert!(rises(&gains), "{stale}: {gains:?}");
        assert_eq!(gains.last(), Some(&FULL_GAIN), "{stale}: {gains:?}");
    }
}

#[test]
fn a_song_from_the_pc_is_left_alone_and_a_streaming_one_after_it_fades_in() {
    let mut t = Test::new();
    t.load(1, Some(Service::Apple), 0);
    t.started(1);
    t.play(1, Service::Apple, 196_000, 199_900);
    t.ended(1);
    t.load(2, None, 0);
    assert_eq!(
        t.gains, [FULL_GAIN; 2],
        "the players are ready for the next pick"
    );
    t.ended(2);
    assert_eq!(t.gains, [0, 0]);
    t.load(3, Some(Service::Apple), 0);
    t.started(3);
    let rise = t.play(3, Service::Apple, 0, 3_400);
    assert!(rises(&rise));
    assert_eq!(t.gains, [FULL_GAIN; 2]);
}

#[test]
fn a_restart_of_the_player_or_a_sign_out_gives_the_whole_volume_back() {
    for stop in [true, false] {
        let mut t = Test::new();
        t.load(1, Some(Service::Apple), 0);
        t.started(1);
        t.play(1, Service::Apple, 196_000, 198_500);
        assert!(t.gains[0] < FULL_GAIN);
        if stop {
            t.report(PlayerReport::EngineRestarted);
        } else {
            t.command(PlayerCommand::ResetSession);
        }
        assert_eq!(t.gains, [FULL_GAIN; 2]);
    }
}

#[test]
fn a_short_song_keeps_most_of_itself_and_only_the_playing_service_gets_the_steps() {
    let mut t = Test::new();
    t.length = 12_000;
    let mut short = slot(1, Some(Service::SoundCloud));
    short.track.duration_ms = Some(8_000);
    t.command(PlayerCommand::LoadWindow(PlayerWindow {
        rev: WindowRev(1),
        current: Some(short),
        next: [Some(slot(2, Some(Service::Apple))), None],
        playing: true,
        position_ms: 0,
    }));
    t.started(1);
    let gains = t.play(1, Service::SoundCloud, 0, 5_800);
    assert!(gains.iter().all(|gain| *gain == FULL_GAIN));
    let mut apple = Vec::new();
    for _ in 0..40 {
        t.now += 50;
        let gains = t.fade.advance(t.now, t.length, true);
        apple.extend(gains.gains[Service::Apple as usize]);
    }
    assert!(apple.iter().all(|gain| *gain == 0), "{apple:?}");
}

const PAIRS: [(Service, Service); 8] = [
    (Service::SoundCloud, Service::SoundCloud),
    (Service::SoundCloud, Service::Pc),
    (Service::SoundCloud, Service::Apple),
    (Service::Pc, Service::SoundCloud),
    (Service::Pc, Service::Apple),
    (Service::Apple, Service::SoundCloud),
    (Service::Apple, Service::Pc),
    (Service::Apple, Service::Apple),
];

/// `first` plays and the blend into `second` has just begun.
fn blending(first: Service, second: Service) -> Test {
    let mut t = Test::new();
    t.load(1, Some(first), 0);
    t.started(1);
    let last = DURATION - END_MARGIN_MS - LENGTH - second.start_ms();
    t.play(1, first, 100_000, 110_000);
    assert_eq!(t.begin(2, second), None, "too early");
    t.play(1, first, last - 2_000, last);
    let blend = t.begin(2, second).expect("its time has come");
    assert_eq!((blend.from, blend.to), (first, second));
    assert_eq!(blend.length_ms, LENGTH);
    t
}

#[test]
fn two_songs_with_a_player_each_sound_together_at_the_same_loudness_and_the_first_one_stops() {
    for (first, second) in PAIRS {
        if first == second && first == Service::Apple {
            continue;
        }
        let mut t = blending(first, second);
        assert_eq!(t.gain(second), 0);
        assert_eq!(t.tail(first), FULL_GAIN);
        assert!(t.fade.moving());
        // The next song needs a moment for its first sound. The first one does not get quieter in that time.
        t.now += u64::from(second.start_ms());
        t.started(2);
        let mut before = Vec::new();
        let mut loudness = Vec::new();
        for position_ms in (0..=LENGTH + 500).step_by(50) {
            t.report(PlayerReport::Position {
                entry: EntryId::from_raw(2),
                position_ms,
            });
            if t.stopped.is_none() {
                before.push(t.tail(first));
                let level = |gain: u16| (f32::from(gain) / 1_000.0).powi(2);
                loudness.push(level(t.tail(first)) + level(t.gain(second)));
            }
            t.now += 50;
        }
        assert!(before[0] > 990 && falls(&before), "{before:?}");
        assert!(jump(&before) <= 20, "{before:?}");
        assert!(
            loudness.iter().all(|sum| (0.9..1.1).contains(sum)),
            "{first:?} {second:?} {loudness:?}"
        );
        assert_eq!(t.stopped, Some(first), "never two songs left playing");
        assert_eq!(t.gain(second), FULL_GAIN);
        assert_eq!(t.gain(first), FULL_GAIN, "ready for its next song");
        assert!(!t.fade.moving());
    }
}

#[test]
fn songs_that_cannot_sound_together_do_not_blend() {
    let end = DURATION - 3_000;
    let late = |t: &mut Test, service| {
        t.started(1);
        t.play(1, service, end - 1_000, end);
    };
    for (service, next) in [
        (Service::Apple, Service::Apple),
        // The engine mixes these itself.
        (Service::Pc, Service::Pc),
    ] {
        let mut t = Test::new();
        t.load(1, Some(service), 0);
        late(&mut t, service);
        assert_eq!(t.begin(2, next), None);
    }
    let mut off = Test::new();
    off.length = 0;
    off.load(1, Some(Service::SoundCloud), 0);
    late(&mut off, Service::SoundCloud);
    assert_eq!(off.begin(2, Service::SoundCloud), None);
    // The length its player gives is the one of a single song in the playlist.
    let mut set = Test::new();
    let mut playlist = slot(1, Some(Service::SoundCloud));
    playlist.track.identity = TrackIdentity::SoundCloud(
        Permalink::parse("https://soundcloud.com/artist/sets/playlist").unwrap(),
    );
    set.command(PlayerCommand::LoadWindow(PlayerWindow {
        rev: WindowRev(1),
        current: Some(playlist),
        next: [None, None],
        playing: true,
        position_ms: 0,
    }));
    late(&mut set, Service::SoundCloud);
    assert_eq!(set.begin(2, Service::SoundCloud), None);
    assert_eq!(set.gains, [FULL_GAIN; 2]);
}

#[test]
fn whatever_interrupts_a_blend_ends_the_song_before_at_once() {
    type Interrupt = fn(&mut Test);
    let interrupts: [Interrupt; 7] = [
        |t| t.command(PlayerCommand::Pause),
        |t| t.command(PlayerCommand::Seek { position_ms: 9_000 }),
        |t| t.command(PlayerCommand::ResetSession),
        |t| t.report(PlayerReport::EngineRestarted),
        // Next, and Previous back to the song that fades out.
        |t| t.load(3, Some(Service::SoundCloud), 0),
        |t| t.load(1, Some(Service::SoundCloud), 0),
        |t| {
            t.length = 0;
            t.advance();
        },
    ];
    for (index, interrupt) in interrupts.into_iter().enumerate() {
        let mut t = blending(Service::SoundCloud, Service::SoundCloud);
        t.started(2);
        t.play(2, Service::SoundCloud, 0, 1_500);
        assert_eq!(t.stopped, None);
        interrupt(&mut t);
        assert_eq!(t.stopped, Some(Service::SoundCloud), "{index}");
        assert!(t.fade.tail().is_none());
        if index > 0 {
            assert_eq!(t.gains[1], FULL_GAIN, "{index}");
        }
    }
    // After a pause the fade in goes on where it was, alone.
    let mut t = blending(Service::Pc, Service::SoundCloud);
    t.started(2);
    t.play(2, Service::SoundCloud, 0, 1_500);
    t.command(PlayerCommand::Pause);
    let held = t.gains[1];
    assert!(held > 0 && held < FULL_GAIN);
    t.command(PlayerCommand::Play);
    t.started(2);
    let rise = t.play(2, Service::SoundCloud, 1_550, 7_000);
    assert!(rise[0] >= held && rises(&rise), "{rise:?}");
}

#[test]
fn a_jump_into_the_last_seconds_blends_what_is_left_and_the_very_end_does_not() {
    let mut t = Test::new();
    t.load(1, Some(Service::Pc), 0);
    t.started(1);
    t.play(1, Service::Pc, 0, 5_000);
    t.command(PlayerCommand::Seek {
        position_ms: DURATION - 3_000,
    });
    assert_eq!(
        t.begin(2, Service::SoundCloud),
        None,
        "not before it plays there"
    );
    t.play(1, Service::Pc, DURATION - 2_950, DURATION - 2_650);
    let blend = t.begin(2, Service::SoundCloud).expect("a short one");
    assert!((2_000..3_000).contains(&blend.length_ms), "{blend:?}");

    let mut t = Test::new();
    t.load(1, Some(Service::Pc), 0);
    t.started(1);
    t.play(1, Service::Pc, DURATION - 1_050, DURATION - 800);
    assert_eq!(t.begin(2, Service::SoundCloud), None);
}

#[test]
fn a_next_song_that_loads_late_or_fails_lets_the_first_one_fade_to_its_end() {
    let mut t = blending(Service::SoundCloud, Service::SoundCloud);
    t.report(PlayerReport::Failed {
        entry: EntryId::from_raw(2),
        reason: UnavailableReason::SoundCloudUnavailable,
    });
    assert_eq!(t.stopped, None);
    t.load(3, Some(Service::SoundCloud), 0);
    assert_eq!(t.stopped, None, "the one after it takes its place");
    let mut heard = Vec::new();
    for _ in 0..200 {
        t.now += 50;
        t.advance();
        assert_eq!(t.gains[1], 0, "still loading");
        heard.push(t.tail);
    }
    assert!(falls(&heard));
    assert_eq!(t.stopped, Some(Service::SoundCloud));
    t.started(3);
    let rise = t.play(3, Service::SoundCloud, 0, 7_000);
    assert!(rises(&rise));
    assert_eq!(rise.last(), Some(&FULL_GAIN));
}

#[test]
fn a_soundcloud_player_is_loaded_ahead_behind_a_song_of_another_player_once() {
    let mut t = Test::new();
    let next = slot(2, Some(Service::SoundCloud));
    let ask = |t: &mut Test| {
        let next = Next {
            entry: next.entry,
            track: &next.track.identity,
            duration_ms: None,
        };
        t.fade.prepare(t.now, t.length, Some(&next))
    };
    t.load(1, Some(Service::Pc), 0);
    t.started(1);
    t.play(1, Service::Pc, 180_000, 184_500);
    assert_eq!(ask(&mut t), None);
    t.play(1, Service::Pc, 184_550, 185_100);
    assert!(matches!(ask(&mut t), Some(Some(_))));
    assert_eq!(ask(&mut t), None);
    // Something else follows now: the player goes, once.
    assert_eq!(t.fade.prepare(t.now, t.length, None), Some(None));
    assert_eq!(t.fade.prepare(t.now, t.length, None), None);
    // A long fade needs it earlier.
    assert_eq!(prepare_ahead_ms(LENGTH), 15_000);
    assert_eq!(prepare_ahead_ms(12_000), 20_000);
}

#[test]
fn during_listen_together_songs_of_two_services_never_sound_together() {
    for (first, second) in PAIRS {
        if first == second {
            continue;
        }
        let mut t = Test::new();
        t.fade.set_one_service(true);
        t.load(1, Some(first), 0);
        t.started(1);
        let last = DURATION - END_MARGIN_MS - LENGTH - second.start_ms();
        t.play(1, first, last - 2_000, last);
        assert_eq!(t.begin(2, second), None, "{first:?} into {second:?}");
    }
    // Two SoundCloud songs still blend: one service.
    let mut t = Test::new();
    t.fade.set_one_service(true);
    t.load(1, Some(Service::SoundCloud), 0);
    t.started(1);
    let last = DURATION - END_MARGIN_MS - LENGTH - Service::SoundCloud.start_ms();
    t.play(1, Service::SoundCloud, last - 2_000, last);
    assert!(t.begin(2, Service::SoundCloud).is_some());
}
