//! When a song counts as played, the same for every source: 30 seconds heard, and half the song or 4 minutes, whichever
//! comes first. Songs of 30 seconds or less never count, and a song of unknown length counts after 4 minutes. It is
//! Last.fm's rule, so plays imported from Last.fm and Banana's own plays mean the same on one profile.
//!
//! "Heard" is told by the caller: time in which the song moved forward at normal speed while playing. Pauses, jumps and
//! loading are not heard. A part heard again after going back is heard again.

use crate::song::Song;
use serde::{Deserialize, Serialize};

/// Songs this long or shorter never count.
pub const SHORT_SONG_MS: u32 = 30_000;
/// Never less than this, however short half the song is.
pub const MIN_HEARD_MS: u64 = 30_000;
/// Enough for any song, however long.
pub const ENOUGH_HEARD_MS: u64 = 240_000;
/// What a song of unknown length needs.
pub const NO_LENGTH_HEARD_MS: u64 = 240_000;

/// Whether `heard_ms` of a song of `length_ms` makes a play.
pub fn counts(heard_ms: u64, length_ms: Option<u32>) -> bool {
    match length_ms {
        Some(length) if length <= SHORT_SONG_MS => false,
        Some(length) => heard_ms >= (u64::from(length) / 2).clamp(MIN_HEARD_MS, ENOUGH_HEARD_MS),
        None => heard_ms >= NO_LENGTH_HEARD_MS,
    }
}

/// A play as it is sent: `id` is random and names only this play, so a batch sent twice counts once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayRecord {
    pub id: String,
    /// When the song started, in milliseconds since 1970 (UTC).
    pub at_ms: u64,
    /// The PC's offset from UTC in minutes at that moment, for the owner's own days and hours.
    pub tz_minutes: i16,
    pub heard_ms: u64,
    pub song: Song,
}

/// One time through a song, from its first heard moment.
#[derive(Debug)]
pub struct Play {
    record: PlayRecord,
    told: bool,
}

impl Play {
    pub fn new(id: String, song: Song, at_ms: u64, tz_minutes: i16) -> Self {
        Self {
            record: PlayRecord {
                id,
                at_ms,
                tz_minutes,
                heard_ms: 0,
                song,
            },
            told: false,
        }
    }

    /// Adds heard time. Returns the play exactly once, at the moment it starts to count, so quitting or skipping later
    /// keeps it.
    pub fn hear(&mut self, ms: u64) -> Option<PlayRecord> {
        self.record.heard_ms = self.record.heard_ms.saturating_add(ms);
        if self.told || !counts(self.record.heard_ms, self.record.song.length_ms) {
            return None;
        }
        self.told = true;
        Some(self.record.clone())
    }

    pub fn counted(&self) -> bool {
        self.told
    }
}
