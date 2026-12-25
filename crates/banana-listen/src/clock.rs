//! Time: how the guest reads the host's clock, and what it does to stay with the host.
//!
//! No player in Banana can play a little faster or slower (none has a rate control), so the only correction is a seek.
//! Local songs seek to the sample and report the position actually heard, so one seek usually lands within a few
//! milliseconds; the guest learns how long its own seeks take ([`Follower::lead_ms`]) and aims that far ahead. Other
//! players start and seek differently: every limit of the step-keeping is in one [`Tuning`] per kind of player.

use std::collections::VecDeque;

const SAMPLES: usize = 16;
/// The guest presses Play again this long after a Play that did not make its copy play, and twice as long after each
/// further one, up to [`PLAY_AGAIN_MAX_US`]. Its copy failed then (the service refused the song, its player went away, or
/// the network dropped for a moment), and each press asks the service for the song anew. The first press again comes at
/// once, as it may well work: a player that went away can be back by then.
const PLAY_AGAIN_US: u64 = 5_000_000;
/// The longest wait between two such presses.
const PLAY_AGAIN_MAX_US: u64 = 300_000_000;

/// How the guest keeps step with one kind of player. All the limits are here, so that measurements with real players
/// change them in one place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tuning {
    /// The guest acts when it is further than this from the host, measured twice in a row.
    pub threshold_ms: i64,
    /// Further than this, it acts at the first measurement.
    pub far_ms: i64,
    /// After a load, play, pause or seek, the guest waits this long before it measures again.
    pub settle_us: u64,
    /// A playing position older than this means the player is waiting for something; nothing is decided on it.
    pub stale_us: u64,
    /// A load that did not start is tried again after this long.
    pub load_retry_us: u64,
    /// A seek that missed by more than this landed somewhere odd (a long file without a seek table can do that): it is
    /// corrected, but it teaches nothing about how long seeks take.
    pub outlier_ms: i64,
    /// The first guess of how long a seek takes until it is heard.
    pub first_lead_ms: i64,
    /// The longest a seek is taken to last.
    pub max_lead_ms: i64,
}

impl Tuning {
    /// Banana's own player: it seeks to the sample and reports the position actually heard.
    pub const LOCAL: Self = Self {
        threshold_ms: 30,
        far_ms: 400,
        settle_us: 1_200_000,
        stale_us: 450_000,
        load_retry_us: 4_000_000,
        outlier_ms: 250,
        first_lead_ms: 80,
        max_lead_ms: 1_000,
    };

    /// Apple Music's player, as measured on 25 Dec with a signed-in Apple Music guest: the first sound 0.4 to 1.2 s after the
    /// load, a seek heard after 0.3 to 0.5 s (about 0.45 s most often), and the time to the millisecond about every 0.27 s.
    /// Where a seek lands varies by a few hundred milliseconds, so a smaller gap is left alone: with 100 ms the guest sought
    /// every 2 s. A seek in the first seconds of a song waits in the Apple engine until the song has played for 4 s, so a
    /// load is not tried again before 10 s.
    pub const APPLE: Self = Self {
        threshold_ms: 250,
        far_ms: 1_500,
        settle_us: 3_000_000,
        stale_us: 1_000_000,
        load_retry_us: 10_000_000,
        outlier_ms: 1_000,
        first_lead_ms: 450,
        max_lead_ms: 1_500,
    };

    /// Banana's own SoundCloud player, as measured on 25 Dec with public songs: the first sound 2.8 to 4.1 s after the load, a
    /// seek heard after about 75 ms (55 to 190 ms), and the time about every 0.2 s. Its heard time jumps by up to about 100 ms
    /// now and then, so the local 30 ms would seek again and again.
    pub const SOUNDCLOUD: Self = Self {
        threshold_ms: 100,
        far_ms: 600,
        settle_us: 1_500_000,
        stale_us: 600_000,
        load_retry_us: 8_000_000,
        outlier_ms: 400,
        first_lead_ms: 80,
        max_lead_ms: 1_000,
    };
}

/// The host's clock as the guest reads it: host time = guest time + offset. Each ping gives one sample; the one with the
/// shortest round trip of the last [`SAMPLES`] is used, since a quick answer had the least time to be delayed one way.
#[derive(Debug, Default)]
pub struct Offset {
    samples: VecDeque<(u64, i64)>,
}

impl Offset {
    /// `sent` and `back` on the guest's clock, `host_at` on the host's, all in microseconds.
    pub fn add(&mut self, sent: u64, host_at: u64, back: u64) {
        if back < sent {
            return;
        }
        let rtt = back - sent;
        let middle = sent + rtt / 2;
        let offset =
            i64::try_from(host_at).unwrap_or(i64::MAX) - i64::try_from(middle).unwrap_or(i64::MAX);
        if self.samples.len() == SAMPLES {
            self.samples.pop_front();
        }
        self.samples.push_back((rtt, offset));
    }

    fn best(&self) -> Option<(u64, i64)> {
        self.samples.iter().copied().min_by_key(|(rtt, _)| *rtt)
    }

    pub fn offset_us(&self) -> Option<i64> {
        self.best().map(|(_, offset)| offset)
    }

    pub fn rtt_us(&self) -> Option<u64> {
        self.best().map(|(rtt, _)| rtt)
    }
}

/// Where the host is: `pos_ms` at host time `at_us`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostState {
    pub n: u32,
    pub playing: bool,
    pub pos_ms: u32,
    pub at_us: u64,
}

impl HostState {
    /// The host's position at guest time `now_us`.
    pub fn expected_ms(&self, now_us: u64, offset_us: i64) -> i64 {
        let pos = i64::from(self.pos_ms);
        if !self.playing {
            return pos;
        }
        let host_now = i64::try_from(now_us)
            .unwrap_or(i64::MAX)
            .saturating_add(offset_us);
        let since = host_now.saturating_sub(i64::try_from(self.at_us).unwrap_or(i64::MAX));
        (pos + since / 1000).max(0)
    }
}

/// The guest's own player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalState {
    /// The guest plays its match for the host's song.
    pub on_song: bool,
    pub playing: bool,
    /// `pos_ms` heard at guest time `at_us`.
    pub pos_ms: u32,
    pub at_us: u64,
}

impl LocalState {
    /// The position at `now_us`, or `None` while a playing position has not moved for `stale_us`.
    fn now_ms(&self, now_us: u64, stale_us: u64) -> Option<i64> {
        let pos = i64::from(self.pos_ms);
        if !self.playing {
            return Some(pos);
        }
        let since = now_us.saturating_sub(self.at_us);
        (since <= stale_us).then(|| pos + i64::try_from(since / 1000).unwrap_or(0))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Start the matching song.
    Load,
    /// Play when paused, pause when playing.
    Toggle,
    Seek(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Last {
    Load,
    Toggle,
    /// A seek made while playing, with the lead it used: the next measurement says how good the lead was.
    PlayingSeek,
    Seek,
}

/// The guest's decisions, one call per look at both players.
#[derive(Debug)]
pub struct Follower {
    tuning: Tuning,
    lead_ms: i64,
    last: Option<(Last, u64)>,
    over_once: bool,
    /// When the guest last loaded the song, until it was heard.
    loaded_at: Option<u64>,
    learned: Option<Learned>,
    /// Plays pressed since the guest's copy was last heard playing, or loaded.
    unheard_plays: u32,
}

impl Default for Follower {
    fn default() -> Self {
        Self::new(Tuning::LOCAL)
    }
}

/// What a look learned about how the guest's player starts and seeks. Times only, for the copy's log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Learned {
    /// The song was first heard this long after the guest loaded it.
    Started { ms: i64 },
    /// A seek made while playing was aimed `lead_ms` ahead and was heard `missed_ms` off (positive: ahead). It took about
    /// `lead_ms - missed_ms`.
    Seeked { lead_ms: i64, missed_ms: i64 },
}

/// What one look decided, how far apart the two players were when that could be measured (positive: guest ahead), and
/// what it learned about the guest's player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decision {
    pub action: Option<Action>,
    pub error_ms: Option<i64>,
    pub learned: Option<Learned>,
}

impl Follower {
    pub fn new(tuning: Tuning) -> Self {
        Self {
            tuning,
            lead_ms: tuning.first_lead_ms,
            last: None,
            over_once: false,
            loaded_at: None,
            learned: None,
            unheard_plays: 0,
        }
    }

    pub fn tuning(&self) -> Tuning {
        self.tuning
    }

    /// The guest's match now plays in another kind of player: its limits apply, and its first guess of the lead.
    pub fn set_tuning(&mut self, tuning: Tuning) {
        if tuning != self.tuning {
            self.tuning = tuning;
            self.lead_ms = tuning.first_lead_ms;
        }
    }

    /// How far ahead the guest aims a seek made while playing.
    pub fn lead_ms(&self) -> i64 {
        self.lead_ms
    }

    fn since_last(&self, now_us: u64) -> u64 {
        self.last
            .map_or(u64::MAX, |(_, at)| now_us.saturating_sub(at))
    }

    fn act(&mut self, last: Last, now_us: u64, action: Action, error_ms: Option<i64>) -> Decision {
        self.last = Some((last, now_us));
        self.over_once = false;
        if action == Action::Load {
            self.loaded_at = Some(now_us);
            self.unheard_plays = 0;
        }
        Decision {
            action: Some(action),
            error_ms,
            learned: None,
        }
    }

    /// `have`: the guest found the host's song. `offset_us`: see [`Offset`].
    pub fn decide(
        &mut self,
        now_us: u64,
        host: &HostState,
        offset_us: i64,
        local: &LocalState,
        have: bool,
    ) -> Decision {
        let mut decision = self.look(now_us, host, offset_us, local, have);
        decision.learned = self.learned.take();
        decision
    }

    fn look(
        &mut self,
        now_us: u64,
        host: &HostState,
        offset_us: i64,
        local: &LocalState,
        have: bool,
    ) -> Decision {
        let tuning = self.tuning;
        let idle = Decision {
            action: None,
            error_ms: None,
            learned: None,
        };
        if !have {
            self.loaded_at = None;
            // The guest's song from before keeps nobody company: it stops.
            if local.on_song && local.playing && self.since_last(now_us) > tuning.settle_us {
                return self.act(Last::Toggle, now_us, Action::Toggle, None);
            }
            return idle;
        }
        if !local.on_song {
            let retry = !matches!(self.last, Some((Last::Load, at)) if now_us.saturating_sub(at) < tuning.load_retry_us);
            return if retry {
                self.act(Last::Load, now_us, Action::Load, None)
            } else {
                idle
            };
        }
        if let Some(loaded) = self.loaded_at {
            if local.playing && local.now_ms(now_us, tuning.stale_us).is_some() {
                // Heard at `pos_ms` at `at_us`: the first sound came that much earlier.
                let heard_us = local.at_us.saturating_sub(u64::from(local.pos_ms) * 1000);
                let ms = i64::try_from(heard_us.saturating_sub(loaded) / 1000).unwrap_or(i64::MAX);
                self.learned = Some(Learned::Started { ms });
                self.loaded_at = None;
            } else if !host.playing {
                // Loaded while the host pauses: it doesn't start by itself, so there is no start to time.
                self.loaded_at = None;
            }
        }
        if local.playing {
            self.unheard_plays = 0;
        }
        if local.playing != host.playing {
            // A Play that did not make the copy play is pressed again at once, and then only now and then.
            let wait = if host.playing && self.unheard_plays > 0 {
                PLAY_AGAIN_US
                    .saturating_mul(1u64 << (self.unheard_plays - 1).min(8))
                    .min(PLAY_AGAIN_MAX_US)
            } else {
                tuning.settle_us / 2
            };
            if self.since_last(now_us) <= wait {
                return idle;
            }
            if host.playing {
                self.unheard_plays = self.unheard_plays.saturating_add(1);
            }
            return self.act(Last::Toggle, now_us, Action::Toggle, None);
        }
        let Some(mine) = local.now_ms(now_us, tuning.stale_us) else {
            return idle;
        };
        let expected = host.expected_ms(now_us, offset_us);
        let error = mine - expected;
        let measured = Decision {
            action: None,
            error_ms: Some(error),
            learned: None,
        };
        if self.since_last(now_us) < tuning.settle_us {
            return idle;
        }
        if let Some((Last::PlayingSeek, at)) = self.last {
            // The first measurement after a seek says how long the seek really took: aim better next time.
            self.learned = Some(Learned::Seeked {
                lead_ms: self.lead_ms,
                missed_ms: error,
            });
            if error.abs() <= tuning.outlier_ms {
                self.lead_ms = (self.lead_ms - error).clamp(0, tuning.max_lead_ms);
            }
            self.last = Some((Last::Seek, at));
        }
        if error.abs() <= tuning.threshold_ms {
            self.over_once = false;
            return measured;
        }
        if error.abs() < tuning.far_ms && !self.over_once {
            self.over_once = true;
            return measured;
        }
        let (last, target) = if host.playing {
            (Last::PlayingSeek, expected + self.lead_ms)
        } else {
            (Last::Seek, expected)
        };
        let target = u32::try_from(target.max(0)).unwrap_or(u32::MAX);
        self.act(last, now_us, Action::Seek(target), Some(error))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: u64 = 1_000_000;
    const LEAD: i64 = Tuning::LOCAL.first_lead_ms;

    #[test]
    fn the_quickest_round_trip_gives_the_offset() {
        let mut offset = Offset::default();
        // Host clock is 5 s ahead. A slow answer that waited 80 ms on the way back, then a quick one.
        offset.add(1_000_000, 6_010_000, 1_100_000);
        offset.add(2_000_000, 7_002_000, 2_004_000);
        assert_eq!(offset.rtt_us(), Some(4_000));
        assert_eq!(offset.offset_us(), Some(5_000_000));
        offset.add(10, 5, 5);
        assert_eq!(offset.rtt_us(), Some(4_000));
    }

    #[test]
    fn old_samples_leave_the_window() {
        let mut offset = Offset::default();
        offset.add(0, 100, 2);
        for i in 1..=SAMPLES as u64 {
            offset.add(i * S, i * S + 500, i * S + 10);
        }
        assert_eq!(offset.rtt_us(), Some(10));
        assert_eq!(offset.offset_us(), Some(495));
    }

    fn host(playing: bool, pos_ms: u32, at_us: u64) -> HostState {
        HostState {
            n: 1,
            playing,
            pos_ms,
            at_us,
        }
    }

    fn local(on_song: bool, playing: bool, pos_ms: u32, at_us: u64) -> LocalState {
        LocalState {
            on_song,
            playing,
            pos_ms,
            at_us,
        }
    }

    #[test]
    fn the_host_position_moves_on_only_while_it_plays() {
        assert_eq!(
            host(true, 10_000, 5 * S).expected_ms(2 * S, 4 * S as i64),
            11_000
        );
        assert_eq!(
            host(false, 10_000, 5 * S).expected_ms(2 * S, 4 * S as i64),
            10_000
        );
    }

    #[test]
    fn a_missing_song_loads_once_then_waits_before_trying_again() {
        let mut follower = Follower::default();
        let h = host(true, 0, 0);
        let l = local(false, false, 0, 0);
        assert_eq!(
            follower.decide(S, &h, 0, &l, true).action,
            Some(Action::Load)
        );
        assert_eq!(follower.decide(2 * S, &h, 0, &l, true).action, None);
        assert_eq!(
            follower.decide(6 * S, &h, 0, &l, true).action,
            Some(Action::Load)
        );
    }

    #[test]
    fn a_song_the_guest_lacks_stops_its_own_song_and_loads_nothing() {
        let mut follower = Follower::default();
        let h = host(true, 0, 0);
        assert_eq!(
            follower
                .decide(10 * S, &h, 0, &local(true, true, 0, 10 * S), false)
                .action,
            Some(Action::Toggle)
        );
        assert_eq!(
            follower
                .decide(20 * S, &h, 0, &local(false, false, 0, 0), false)
                .action,
            None
        );
    }

    #[test]
    fn play_and_pause_follow_the_host() {
        let mut follower = Follower::default();
        let paused_host = host(false, 5_000, 10 * S);
        let d = follower.decide(
            10 * S,
            &paused_host,
            0,
            &local(true, true, 5_000, 10 * S),
            true,
        );
        assert_eq!(d.action, Some(Action::Toggle));
        // Not again while the first toggle settles.
        let d = follower.decide(
            10 * S + 100_000,
            &paused_host,
            0,
            &local(true, true, 5_100, 10 * S + 100_000),
            true,
        );
        assert_eq!(d.action, None);
    }

    #[test]
    fn a_play_that_does_not_take_is_pressed_again_at_once_then_only_now_and_then() {
        let mut follower = Follower::default();
        let playing_host = host(true, 0, 0);
        // The guest's copy failed: it is on the song and does not play. Each press is one more ask to its service.
        let failed = |at_us| local(true, false, 0, at_us);
        let mut presses = Vec::new();
        let mut now = 10 * S;
        while now < 200 * S {
            if follower
                .decide(now, &playing_host, 0, &failed(now), true)
                .action
                == Some(Action::Toggle)
            {
                presses.push(now / S);
            }
            now += S / 10;
        }
        // At once, then after 5, 10, 20, 40 and 80 s, where the old way pressed every 0.6 s.
        assert_eq!(
            presses,
            [10, 15, 25, 45, 85, 165],
            "presses at {presses:?} s"
        );
        // Once it plays, the next Play that does not take is pressed again at once.
        let mut follower = Follower::default();
        assert_eq!(
            follower
                .decide(10 * S, &playing_host, 0, &failed(10 * S), true)
                .action,
            Some(Action::Toggle)
        );
        let heard = local(true, true, 0, 11 * S);
        follower.decide(11 * S, &playing_host, 0, &heard, true);
        assert_eq!(
            follower
                .decide(20 * S, &playing_host, 0, &failed(20 * S), true)
                .action,
            Some(Action::Toggle)
        );
    }

    #[test]
    fn a_small_error_is_measured_and_left_alone() {
        let mut follower = Follower::default();
        let d = follower.decide(
            10 * S,
            &host(true, 5_000, 10 * S),
            0,
            &local(true, true, 5_020, 10 * S),
            true,
        );
        assert_eq!(
            d,
            Decision {
                action: None,
                error_ms: Some(20),
                learned: None,
            }
        );
    }

    #[test]
    fn a_middle_error_needs_two_looks_and_a_far_one_only_one() {
        let mut follower = Follower::default();
        let h = host(true, 5_000, 10 * S);
        let first = follower.decide(10 * S, &h, 0, &local(true, true, 5_100, 10 * S), true);
        assert_eq!(first.action, None);
        assert_eq!(first.error_ms, Some(100));
        let now = 10 * S + 250_000;
        let second = follower.decide(now, &h, 0, &local(true, true, 5_350, now), true);
        assert_eq!(second.action, Some(Action::Seek(5_250 + LEAD as u32)));

        let mut follower = Follower::default();
        let far = follower.decide(10 * S, &h, 0, &local(true, true, 9_000, 10 * S), true);
        assert_eq!(far.action, Some(Action::Seek(5_000 + LEAD as u32)));
    }

    #[test]
    fn the_lead_learns_from_the_first_measurement_after_a_seek() {
        let mut follower = Follower::default();
        let h = host(true, 0, 0);
        let d = follower.decide(10 * S, &h, 0, &local(true, true, 0, 10 * S), true);
        assert_eq!(d.action, Some(Action::Seek(10_000 + LEAD as u32)));
        // Heard 120 ms behind: the seek took 200 ms, not 80.
        let now = 12 * S;
        let d = follower.decide(now, &h, 0, &local(true, true, 11_880, now), true);
        assert_eq!(follower.lead_ms(), LEAD + 120);
        assert_eq!(d.action, None);
    }

    #[test]
    fn a_seek_that_landed_far_off_is_corrected_but_teaches_nothing() {
        let mut follower = Follower::default();
        let h = host(true, 0, 0);
        let d = follower.decide(10 * S, &h, 0, &local(true, true, 0, 10 * S), true);
        assert_eq!(d.action, Some(Action::Seek(10_000 + LEAD as u32)));
        let now = 12 * S;
        let d = follower.decide(now, &h, 0, &local(true, true, 12_528, now), true);
        assert_eq!(follower.lead_ms(), LEAD);
        assert_eq!(d.action, Some(Action::Seek(12_000 + LEAD as u32)));
    }

    #[test]
    fn a_paused_guest_seeks_to_the_host_without_a_lead() {
        let mut follower = Follower::default();
        let h = host(false, 30_000, 0);
        let d = follower.decide(10 * S, &h, 0, &local(true, false, 10_000, 0), true);
        assert_eq!(d.action, Some(Action::Seek(30_000)));
    }

    #[test]
    fn a_stalled_player_decides_nothing() {
        let mut follower = Follower::default();
        let h = host(true, 0, 0);
        let d = follower.decide(10 * S, &h, 0, &local(true, true, 1_000, 9 * S), true);
        assert_eq!(
            d,
            Decision {
                action: None,
                error_ms: None,
                learned: None,
            }
        );
    }

    /// A stand-in for a player that starts and seeks late and tells its time coarsely, as Apple Music's does: its position
    /// moves on only every `tick_ms` and reaches Banana as if it were now.
    struct StandIn {
        start_ms: u64,
        seek_ms: u64,
        tick_ms: u64,
        loaded_at: Option<u64>,
        /// Playing from `from_ms` since `since_us`.
        playing: Option<(u64, u32)>,
        /// A seek heard from `at_us` on, at the position it was given.
        seek: Option<(u64, u32)>,
        seeks: u32,
    }

    impl StandIn {
        fn new(start_ms: u64, seek_ms: u64, tick_ms: u64) -> Self {
            Self {
                start_ms,
                seek_ms,
                tick_ms,
                loaded_at: None,
                playing: None,
                seek: None,
                seeks: 0,
            }
        }

        fn act(&mut self, now_us: u64, action: Action) {
            match action {
                Action::Load => self.loaded_at = Some(now_us),
                Action::Seek(ms) => {
                    self.seek = Some((now_us + self.seek_ms * 1000, ms));
                    self.seeks += 1;
                }
                Action::Toggle => panic!("the host plays all along"),
            }
        }

        fn advance(&mut self, now_us: u64) {
            if let Some(at) = self.loaded_at
                && now_us >= at + self.start_ms * 1000
            {
                self.playing = Some((at + self.start_ms * 1000, 0));
                self.loaded_at = None;
            }
            if let Some((at, ms)) = self.seek
                && now_us >= at
            {
                self.playing = Some((at, ms));
                self.seek = None;
            }
        }

        /// What Banana reads of it; `None` while it loads, as the engine reports nothing then.
        fn local(&self, now_us: u64) -> Option<LocalState> {
            match self.playing {
                None if self.loaded_at.is_some() => None,
                None => Some(local(false, false, 0, now_us)),
                Some((since, from)) => {
                    let played = now_us - since;
                    let told = played - played % (self.tick_ms * 1000);
                    let pos = from + u32::try_from(told / 1000).unwrap();
                    Some(local(true, true, pos, now_us))
                }
            }
        }
    }

    /// The guest follows a host that plays from 0 at time 0 for `seconds`, looking every 100 ms.
    fn follow_for(tuning: Tuning, player: &mut StandIn, seconds: u64) -> Vec<(u64, Decision)> {
        let mut follower = Follower::new(tuning);
        let h = host(true, 0, 0);
        let mut seen = Vec::new();
        let mut now = 0;
        while now < seconds * S {
            player.advance(now);
            if let Some(l) = player.local(now) {
                let decision = follower.decide(now, &h, 0, &l, true);
                if let Some(action) = decision.action {
                    player.act(now, action);
                }
                seen.push((now, decision));
            }
            now += 100_000;
        }
        seen
    }

    #[test]
    fn apple_values_keep_step_with_apple_s_player_and_learn_its_delays() {
        // As measured: first sound after about 1 s, a seek heard after 0.45 s, the time to the millisecond.
        let mut player = StandIn::new(1_000, 450, 1);
        let seen = follow_for(Tuning::APPLE, &mut player, 90);
        let learned: Vec<Learned> = seen.iter().filter_map(|(_, d)| d.learned).collect();
        let Some(Learned::Started { ms }) = learned.first().copied() else {
            panic!("the start is timed first: {learned:?}");
        };
        assert!((1_000..1_100).contains(&ms), "started after {ms} ms");
        let took: Vec<i64> = learned
            .iter()
            .filter_map(|learned| match learned {
                Learned::Seeked { lead_ms, missed_ms } => Some(lead_ms - missed_ms),
                Learned::Started { .. } => None,
            })
            .collect();
        assert!(!took.is_empty(), "a seek is timed");
        for ms in &took {
            assert!((450..=600).contains(ms), "a seek took {ms} ms: {took:?}");
        }
        assert!(player.seeks <= 3, "{} seeks", player.seeks);
        // After the first half minute it stays with the host and leaves the player alone.
        let late: Vec<&(u64, Decision)> = seen.iter().filter(|(at, _)| *at >= 30 * S).collect();
        assert!(late.iter().all(|(_, d)| d.action.is_none()), "{late:?}");
        assert!(
            late.iter()
                .filter_map(|(_, d)| d.error_ms)
                .all(|error| error.abs() <= Tuning::APPLE.threshold_ms),
            "{late:?}"
        );
    }

    #[test]
    fn local_values_would_chase_that_players_slow_seeks() {
        let mut careful = StandIn::new(1_000, 450, 1);
        follow_for(Tuning::APPLE, &mut careful, 90);
        let mut eager = StandIn::new(1_000, 450, 1);
        follow_for(Tuning::LOCAL, &mut eager, 90);
        assert!(
            eager.seeks > 5 * careful.seeks,
            "{} seeks with local values, {} with careful ones",
            eager.seeks,
            careful.seeks
        );
    }

    #[test]
    fn soundcloud_values_keep_step_with_its_player() {
        // As measured: first sound after about 3.5 s, a seek heard after 75 ms. Each reading is the heard time, which Banana
        // moves on until the next one.
        let mut player = StandIn::new(3_500, 75, 1);
        let seen = follow_for(Tuning::SOUNDCLOUD, &mut player, 60);
        assert!(player.seeks <= 3, "{} seeks", player.seeks);
        let late: Vec<&(u64, Decision)> = seen.iter().filter(|(at, _)| *at >= 20 * S).collect();
        assert!(late.iter().all(|(_, d)| d.action.is_none()), "{late:?}");
        assert!(
            late.iter()
                .filter_map(|(_, d)| d.error_ms)
                .all(|error| error.abs() <= Tuning::SOUNDCLOUD.threshold_ms),
            "{late:?}"
        );
    }

    #[test]
    fn a_change_of_player_brings_its_own_first_lead() {
        let mut follower = Follower::default();
        assert_eq!(follower.tuning(), Tuning::LOCAL);
        follower.set_tuning(Tuning::APPLE);
        assert_eq!(follower.lead_ms(), Tuning::APPLE.first_lead_ms);
        // The same player again keeps what was learned.
        follower.lead_ms = 900;
        follower.set_tuning(Tuning::APPLE);
        assert_eq!(follower.lead_ms(), 900);
    }

    #[test]
    fn a_song_loaded_while_the_host_pauses_has_no_start_to_time() {
        let mut follower = Follower::default();
        let paused = host(false, 0, 0);
        let d = follower.decide(S, &paused, 0, &local(false, false, 0, S), true);
        assert_eq!(d.action, Some(Action::Load));
        let d = follower.decide(3 * S, &paused, 0, &local(true, false, 0, 3 * S), true);
        assert_eq!(d.learned, None);
        // Played later by hand: still no start time, since nothing waits for one.
        let playing = host(true, 0, 4 * S);
        let d = follower.decide(9 * S, &playing, 0, &local(true, true, 5_000, 9 * S), true);
        assert_eq!(d.learned, None);
    }
}
