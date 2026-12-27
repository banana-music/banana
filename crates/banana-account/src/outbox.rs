//! What waits on the PC to be sent: plays and like changes, oldest first. A PC offline for months keeps the newest
//! plays it has room for and counts the ones it let go, so the loss is visible and the disk never fills.

use crate::likes::LikeChange;
use crate::play::PlayRecord;
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};

/// About 2 MB of plays.
pub const MAX_PLAYS_WAITING: usize = 10_000;
/// Only the last change per song waits, so this is a number of songs. "Add them" puts every like here at once.
pub const MAX_LIKES_WAITING: usize = 20_000;
/// The most items in one request.
pub const BATCH: usize = 200;
/// The site refuses a request over 256 KB. An item is sent a few bytes longer than it is counted here.
const BATCH_BYTES: usize = 240 * 1024;

/// The oldest items that fit one request: up to [`BATCH`], and fewer when their texts are long.
fn batch<T: Serialize + Clone>(items: &VecDeque<T>) -> Vec<T> {
    let mut bytes = 0;
    let mut out = Vec::new();
    for item in items.iter().take(BATCH) {
        let len = serde_json::to_string(item).map_or(0, |text| text.len() + 1);
        if !out.is_empty() && bytes + len > BATCH_BYTES {
            break;
        }
        bytes += len;
        out.push(item.clone());
    }
    out
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Outbox {
    plays: VecDeque<PlayRecord>,
    likes: VecDeque<LikeChange>,
    /// The songs whose change waits, so a new change finds an older one without looking through all of them.
    #[serde(skip)]
    queued: HashSet<String>,
    /// Plays let go because too many waited, since the listener last saw the number.
    dropped_plays: u64,
}

impl Outbox {
    pub fn push_play(&mut self, play: PlayRecord) {
        if self.plays.iter().any(|p| p.id == play.id) {
            return;
        }
        if self.plays.len() == MAX_PLAYS_WAITING {
            self.plays.pop_front();
            self.dropped_plays = self.dropped_plays.saturating_add(1);
        }
        self.plays.push_back(play);
    }

    /// A newer change for the same song replaces the one still waiting: only where the song ends up matters.
    pub fn push_like(&mut self, change: LikeChange) {
        let key = change.song.key();
        if !self.queued.insert(key.clone())
            && let Some(i) = self.likes.iter().position(|c| c.song.key() == key)
        {
            self.likes.remove(i);
        }
        if self.likes.len() == MAX_LIKES_WAITING {
            if let Some(oldest) = self.likes.pop_front() {
                self.queued.remove(&oldest.song.key());
            }
        }
        self.likes.push_back(change);
    }

    /// The oldest plays that fit one request, without taking them out: they leave only when the site confirmed them.
    pub fn plays_batch(&self) -> Vec<PlayRecord> {
        batch(&self.plays)
    }

    pub fn likes_batch(&self) -> Vec<LikeChange> {
        batch(&self.likes)
    }

    /// The site has these, or refused them for good. Ids that aren't waiting are ignored.
    pub fn confirm_plays(&mut self, ids: &[String]) {
        self.plays.retain(|p| !ids.contains(&p.id));
    }

    pub fn confirm_likes(&mut self, op_ids: &[String]) {
        let queued = &mut self.queued;
        self.likes.retain(|c| {
            let waits = !op_ids.contains(&c.op_id);
            if !waits {
                queued.remove(&c.song.key());
            }
            waits
        });
    }

    /// Sync turned off or "Pause history": nothing that waits may go later.
    pub fn clear_plays(&mut self) {
        self.plays.clear();
    }

    /// Sign-out: what waited belonged to that account.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn waiting_plays(&self) -> usize {
        self.plays.len()
    }

    pub fn waiting_likes(&self) -> usize {
        self.likes.len()
    }

    pub fn dropped_plays(&self) -> u64 {
        self.dropped_plays
    }

    /// The file as Banana saves it.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// A damaged or foreign file gives an empty outbox and the plays in it are lost, never a failure to start. Limits
    /// hold for a file edited by hand too.
    pub fn from_json(text: &str) -> Self {
        let read: Self = serde_json::from_str(text).unwrap_or_default();
        let mut outbox = Self {
            dropped_plays: read.dropped_plays,
            ..Self::default()
        };
        for play in read.plays {
            if let Some(song) = play.song.checked() {
                outbox.push_play(PlayRecord { song, ..play });
            }
        }
        for like in read.likes {
            if let Some(song) = like.song.checked() {
                outbox.push_like(LikeChange { song, ..like });
            }
        }
        outbox
    }
}
