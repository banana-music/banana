//! What an add-on with `listen` hears of playback: when an Apple Music or Spotify song starts, pauses, resumes, jumps
//! and ends. Nothing is ever said about any other song, not even that one played. What counts as a listen is the
//! add-on's business; the shell decides which add-on may hear it at all.

use crate::Router;
use banana_core::ids::{EntryId, TrackIdentity};
use banana_core::queue::Entry;

/// The most the position may move in one step and still be playing on. A bigger move is a jump.
const MAX_STEP_MS: u64 = 5_000;
/// How far the position may run ahead of the clock between two looks without it being a jump.
const STEP_SLACK_MS: u64 = 1_500;
/// A song whose position stands still this long while it should play is told as paused.
const STALL_MS: u64 = 10_000;

/// A song as the add-on is told about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListenSong {
    pub artist: String,
    pub title: String,
    pub album: Option<String>,
    pub duration_ms: Option<u32>,
}

/// One thing that happened to a play. `id` names the play: the same song played again has another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListenEvent {
    /// The song is heard from `position_ms`, and has been for `ago_ms`.
    Start {
        id: u32,
        song: ListenSong,
        position_ms: u32,
        ago_ms: u64,
        /// The listener also wants it shown as what they are playing now.
        now_playing: bool,
    },
    Pause {
        id: u32,
        position_ms: u32,
    },
    Resume {
        id: u32,
        position_ms: u32,
    },
    /// The position moved from `from_ms` to `position_ms` without the part between being heard.
    Seek {
        id: u32,
        from_ms: u32,
        position_ms: u32,
    },
    End {
        id: u32,
        position_ms: u32,
    },
}

/// The play being followed.
#[derive(Debug)]
struct Play {
    entry: EntryId,
    /// How often a song had ended when this play began: a new end means Repeat one plays it again.
    ends: u64,
    /// Set once the song has really been heard.
    id: Option<u32>,
    /// Told to the add-on as paused.
    paused: bool,
    /// The last position seen while it should play, and when it last moved.
    at: Option<(u32, u64)>,
    position_ms: u32,
}

#[derive(Debug, Default)]
pub(crate) struct Listen {
    play: Option<Play>,
    events: Vec<ListenEvent>,
    plays: u32,
    /// Songs that have played to their end in this run.
    pub(crate) ends: u64,
}

/// Apple Music and the Spotify add-on only. Apple's own song ids are all digits, which leaves out the demo songs.
fn heard_by_add_ons(identity: &TrackIdentity) -> bool {
    match identity {
        TrackIdentity::Catalog(id) => id.as_str().bytes().all(|byte| byte.is_ascii_digit()),
        TrackIdentity::LibraryUpload(_) => true,
        TrackIdentity::Addon(track) => track.source() == "spotify",
        TrackIdentity::Local(_) | TrackIdentity::SoundCloud(_) => false,
    }
}

impl Listen {
    fn end(&mut self) {
        if let Some(play) = self.play.take()
            && let Some(id) = play.id
        {
            self.events.push(ListenEvent::End {
                id,
                position_ms: play.position_ms,
            });
        }
    }

    /// Looks at the current song once. `playing` is true only while its player says it plays.
    fn step(&mut self, now_ms: u64, current: Option<(&Entry, bool, u32)>, now_playing: bool) {
        let current = current.filter(|(entry, ..)| {
            let track = &entry.track;
            heard_by_add_ons(&track.identity)
                && !track.title.as_str().is_empty()
                && !track.artist.as_str().is_empty()
        });
        let Some((entry, playing, position_ms)) = current else {
            self.end();
            return;
        };
        let same = (self.play.as_ref())
            .is_some_and(|play| play.entry == entry.id && play.ends == self.ends);
        if !same {
            self.end();
            self.play = Some(Play {
                entry: entry.id,
                ends: self.ends,
                id: None,
                paused: false,
                at: None,
                position_ms,
            });
        }
        let Some(play) = self.play.as_mut() else {
            return;
        };
        if !playing {
            if let Some(id) = play.id
                && !play.paused
            {
                play.paused = true;
                self.events.push(ListenEvent::Pause {
                    id,
                    position_ms: play.position_ms,
                });
            }
            play.at = None;
            return;
        }
        let Some((last, moved_at)) = play.at else {
            play.at = Some((position_ms, now_ms));
            return;
        };
        if position_ms == last {
            if let Some(id) = play.id
                && !play.paused
                && now_ms.saturating_sub(moved_at) >= STALL_MS
            {
                play.paused = true;
                self.events.push(ListenEvent::Pause {
                    id,
                    position_ms: last,
                });
            }
            return;
        }
        play.at = Some((position_ms, now_ms));
        play.position_ms = position_ms;
        let passed = now_ms.saturating_sub(moved_at).min(MAX_STEP_MS);
        let jumped = position_ms < last || u64::from(position_ms - last) > passed + STEP_SLACK_MS;
        let Some(id) = play.id else {
            // The first real movement: the song is heard from here.
            if !jumped {
                self.plays = self.plays.wrapping_add(1);
                play.id = Some(self.plays);
                let track = &entry.track;
                self.events.push(ListenEvent::Start {
                    id: self.plays,
                    song: ListenSong {
                        artist: track.artist.as_str().to_owned(),
                        title: track.title.as_str().to_owned(),
                        album: (track.album.as_ref())
                            .map(|album| album.as_str().to_owned())
                            .filter(|album| !album.is_empty()),
                        duration_ms: track.duration_ms,
                    },
                    position_ms: last,
                    ago_ms: u64::from(position_ms - last),
                    now_playing,
                });
            }
            return;
        };
        if std::mem::take(&mut play.paused) {
            self.events.push(ListenEvent::Resume {
                id,
                position_ms: last,
            });
        }
        if jumped {
            self.events.push(ListenEvent::Seek {
                id,
                from_ms: last,
                position_ms,
            });
        }
    }
}

impl Router {
    /// What happened since the last call, in order.
    pub fn take_listen_events(&mut self) -> Vec<ListenEvent> {
        std::mem::take(&mut self.listen.events)
    }

    pub(crate) fn tick_listen(&mut self, now_ms: u64) {
        let now_playing = self.prefs.lastfm_now_playing;
        self.listen.step(now_ms, self.session.heard(), now_playing);
    }
}

#[cfg(test)]
#[path = "listen_tests.rs"]
mod tests;
