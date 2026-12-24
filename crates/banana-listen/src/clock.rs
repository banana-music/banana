//! Time: how the guest reads the host's clock, and what it does to stay with the host.
//!
//! No player in Banana can play a little faster or slower (none has a rate control), so the only correction is a seek.
//! Local songs seek to the sample and report the position actually heard, so one seek usually lands within a few
//! milliseconds; the guest learns how long its own seeks take ([`Follower::lead_ms`]) and aims that far ahead.

use std::collections::VecDeque;

/// The guest acts when it is further than this from the host, measured twice in a row.
pub const THRESHOLD_MS: i64 = 30;
/// Further than this, it acts at the first measurement.
pub const FAR_MS: i64 = 400;
/// After a load, play, pause or seek, the guest waits this long before it measures again.
pub const SETTLE_US: u64 = 1_200_000;
/// A playing position older than this means the player is waiting for something; nothing is decided on it.
pub const STALE_US: u64 = 450_000;
/// A load that did not start is tried again after this long.
pub const LOAD_RETRY_US: u64 = 4_000_000;
/// A seek that missed by more than this landed somewhere odd (a long file without a seek table can do that): it is
/// corrected, but it teaches nothing about how long seeks take.
pub const OUTLIER_MS: i64 = 250;
/// The first guess of how long a seek takes until it is heard.
pub const FIRST_LEAD_MS: i64 = 80;
const SAMPLES: usize = 16;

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
    /// The position at `now_us`, or `None` while a playing position has not moved for [`STALE_US`].
    fn now_ms(&self, now_us: u64) -> Option<i64> {
        let pos = i64::from(self.pos_ms);
        if !self.playing {
            return Some(pos);
        }
        let since = now_us.saturating_sub(self.at_us);
        (since <= STALE_US).then(|| pos + i64::try_from(since / 1000).unwrap_or(0))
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
    lead_ms: i64,
    last: Option<(Last, u64)>,
    over_once: bool,
}

impl Default for Follower {
    fn default() -> Self {
        Self {
            lead_ms: FIRST_LEAD_MS,
            last: None,
            over_once: false,
        }
    }
}

/// What one look decided, and how far apart the two players were when that could be measured (positive: guest ahead).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decision {
    pub action: Option<Action>,
    pub error_ms: Option<i64>,
}

impl Follower {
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
        Decision {
            action: Some(action),
            error_ms,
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
        let idle = Decision {
            action: None,
            error_ms: None,
        };
        if !have {
            // The guest's song from before keeps nobody company: it stops.
            if local.on_song && local.playing && self.since_last(now_us) > SETTLE_US {
                return self.act(Last::Toggle, now_us, Action::Toggle, None);
            }
            return idle;
        }
        if !local.on_song {
            let retry = !matches!(self.last, Some((Last::Load, at)) if now_us.saturating_sub(at) < LOAD_RETRY_US);
            return if retry {
                self.act(Last::Load, now_us, Action::Load, None)
            } else {
                idle
            };
        }
        if local.playing != host.playing {
            return if self.since_last(now_us) > SETTLE_US / 2 {
                self.act(Last::Toggle, now_us, Action::Toggle, None)
            } else {
                idle
            };
        }
        let Some(mine) = local.now_ms(now_us) else {
            return idle;
        };
        let expected = host.expected_ms(now_us, offset_us);
        let error = mine - expected;
        let measured = Decision {
            action: None,
            error_ms: Some(error),
        };
        if self.since_last(now_us) < SETTLE_US {
            return idle;
        }
        if let Some((Last::PlayingSeek, at)) = self.last {
            // The first measurement after a seek says how long the seek really took: aim better next time.
            if error.abs() <= OUTLIER_MS {
                self.lead_ms = (self.lead_ms - error).clamp(0, 1_000);
            }
            self.last = Some((Last::Seek, at));
        }
        if error.abs() <= THRESHOLD_MS {
            self.over_once = false;
            return measured;
        }
        if error.abs() < FAR_MS && !self.over_once {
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
                error_ms: Some(20)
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
        assert_eq!(
            second.action,
            Some(Action::Seek(5_250 + FIRST_LEAD_MS as u32))
        );

        let mut follower = Follower::default();
        let far = follower.decide(10 * S, &h, 0, &local(true, true, 9_000, 10 * S), true);
        assert_eq!(far.action, Some(Action::Seek(5_000 + FIRST_LEAD_MS as u32)));
    }

    #[test]
    fn the_lead_learns_from_the_first_measurement_after_a_seek() {
        let mut follower = Follower::default();
        let h = host(true, 0, 0);
        let d = follower.decide(10 * S, &h, 0, &local(true, true, 0, 10 * S), true);
        assert_eq!(d.action, Some(Action::Seek(10_000 + FIRST_LEAD_MS as u32)));
        // Heard 120 ms behind: the seek took 200 ms, not 80.
        let now = 12 * S;
        let d = follower.decide(now, &h, 0, &local(true, true, 11_880, now), true);
        assert_eq!(follower.lead_ms(), FIRST_LEAD_MS + 120);
        assert_eq!(d.action, None);
    }

    #[test]
    fn a_seek_that_landed_far_off_is_corrected_but_teaches_nothing() {
        let mut follower = Follower::default();
        let h = host(true, 0, 0);
        let d = follower.decide(10 * S, &h, 0, &local(true, true, 0, 10 * S), true);
        assert_eq!(d.action, Some(Action::Seek(10_000 + FIRST_LEAD_MS as u32)));
        let now = 12 * S;
        let d = follower.decide(now, &h, 0, &local(true, true, 12_528, now), true);
        assert_eq!(follower.lead_ms(), FIRST_LEAD_MS);
        assert_eq!(d.action, Some(Action::Seek(12_000 + FIRST_LEAD_MS as u32)));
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
                error_ms: None
            }
        );
    }
}
