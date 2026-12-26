//! Song events: when a song starts, pauses, resumes, jumps and ends, as it is really heard. A caller asks for a tracker
//! with [`Router::listen_to_songs`] and says which songs it may hear of ([`Sources`]); nothing is said about any other
//! song, not even that one played. Without a caller there is no tracker and nothing is collected. What counts as a
//! listen is the caller's business.

use crate::Router;
use banana_core::ids::{EntryId, TrackIdentity};
use banana_core::queue::Entry;

/// The most the position may move in one step and still be playing on. A bigger move is a jump.
const MAX_STEP_MS: u64 = 5_000;
/// How far the position may run ahead of the clock between two looks without it being a jump.
const STEP_SLACK_MS: u64 = 1_500;
/// A song whose position stands still this long while it should play is told as paused.
const STALL_MS: u64 = 10_000;
/// The most events a tracker keeps for its caller. A caller that stops taking them loses the oldest, never memory.
pub const MAX_EVENTS: usize = 256;

/// A song as a caller is told about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListenSong {
    /// Which song this is and where it plays from, for a caller that must tell sources apart.
    pub identity: TrackIdentity,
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
    /// Told to the caller as paused.
    paused: bool,
    /// The last position seen while it should play, and when it last moved.
    at: Option<(u32, u64)>,
    position_ms: u32,
    /// How much of the song was heard: forward movement at normal speed, without jumps.
    heard_ms: u64,
}

/// Which songs a tracker may hear of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sources {
    /// Apple Music and the Spotify add-on, for listening add-ons.
    AddOns,
    /// Every song except the demo songs, for a Banana account.
    AllButDemo,
}

/// One tracker, from [`Router::listen_to_songs`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListenId(usize);

#[derive(Debug)]
pub(crate) struct Listen {
    sources: Sources,
    /// Passed on in [`ListenEvent::Start`].
    now_playing: bool,
    play: Option<Play>,
    events: Vec<ListenEvent>,
    plays: u32,
    /// Songs that have played to their end in this run.
    pub(crate) ends: u64,
}

impl Default for Listen {
    fn default() -> Self {
        Self::new(Sources::AddOns)
    }
}

/// Apple's own song ids are all digits, which leaves out the demo songs (their ids are words).
fn is_apple_song(id: &str) -> bool {
    id.bytes().all(|byte| byte.is_ascii_digit())
}

impl Sources {
    fn hears(self, identity: &TrackIdentity) -> bool {
        match (self, identity) {
            (_, TrackIdentity::Catalog(id)) => is_apple_song(id.as_str()),
            (Self::AddOns, TrackIdentity::Addon(track)) => track.source() == "spotify",
            // Songs the listener uploaded to their Apple library are their own files, so they stay on this PC.
            (
                Self::AddOns,
                TrackIdentity::LibraryUpload(_)
                | TrackIdentity::Local(_)
                | TrackIdentity::SoundCloud(_),
            ) => false,
            (
                Self::AllButDemo,
                TrackIdentity::LibraryUpload(_)
                | TrackIdentity::Addon(_)
                | TrackIdentity::SoundCloud(_),
            ) => true,
            // Local songs of the demo library are made up; the demo never reaches a real Router's library.
            (Self::AllButDemo, TrackIdentity::Local(_)) => true,
        }
    }
}

/// Adds an event, letting the oldest go past [`MAX_EVENTS`].
fn push(events: &mut Vec<ListenEvent>, event: ListenEvent) {
    if events.len() == MAX_EVENTS {
        events.remove(0);
    }
    events.push(event);
}

impl Listen {
    pub(crate) fn new(sources: Sources) -> Self {
        Self {
            sources,
            now_playing: false,
            play: None,
            events: Vec::new(),
            plays: 0,
            ends: 0,
        }
    }

    /// The play being heard now and how much of it was heard, once it has started.
    pub(crate) fn heard_now(&self) -> Option<(u32, u64)> {
        let play = self.play.as_ref()?;
        Some((play.id?, play.heard_ms))
    }

    fn end(&mut self) {
        if let Some(play) = self.play.take()
            && let Some(id) = play.id
        {
            push(
                &mut self.events,
                ListenEvent::End {
                    id,
                    position_ms: play.position_ms,
                },
            );
        }
    }

    /// Looks at the current song once. `playing` is true only while its player says it plays.
    fn step(&mut self, now_ms: u64, current: Option<(&Entry, bool, u32)>, now_playing: bool) {
        let current = current.filter(|(entry, ..)| {
            let track = &entry.track;
            self.sources.hears(&track.identity)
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
                heard_ms: 0,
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
                push(
                    &mut self.events,
                    ListenEvent::Pause {
                        id,
                        position_ms: play.position_ms,
                    },
                );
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
                push(
                    &mut self.events,
                    ListenEvent::Pause {
                        id,
                        position_ms: last,
                    },
                );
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
                play.heard_ms = u64::from(position_ms - last);
                let track = &entry.track;
                push(
                    &mut self.events,
                    ListenEvent::Start {
                        id: self.plays,
                        song: ListenSong {
                            identity: track.identity.clone(),
                            artist: track.artist.as_str().to_owned(),
                            title: track.title.as_str().to_owned(),
                            album: (track.album.as_ref())
                                .map(|album| album.as_str().to_owned())
                                .filter(|album| !album.is_empty() && album != "Unknown Album"),
                            duration_ms: track.duration_ms,
                        },
                        position_ms: last,
                        ago_ms: u64::from(position_ms - last),
                        now_playing,
                    },
                );
            }
            return;
        };
        if !jumped {
            play.heard_ms = play.heard_ms.saturating_add(u64::from(position_ms - last));
        }
        if std::mem::take(&mut play.paused) {
            push(
                &mut self.events,
                ListenEvent::Resume {
                    id,
                    position_ms: last,
                },
            );
        }
        if jumped {
            push(
                &mut self.events,
                ListenEvent::Seek {
                    id,
                    from_ms: last,
                    position_ms,
                },
            );
        }
    }
}

impl Router {
    /// Starts a tracker for the songs `sources` names, in a stopped tracker's place when there is one. Its events wait
    /// until [`Router::take_listen_events`], at most [`MAX_EVENTS`] of them: past that the oldest go.
    pub fn listen_to_songs(&mut self, sources: Sources) -> ListenId {
        let listen = Some(Listen::new(sources));
        if let Some(free) = self.listens.iter().position(Option::is_none) {
            self.listens[free] = listen;
            return ListenId(free);
        }
        self.listens.push(listen);
        ListenId(self.listens.len() - 1)
    }

    /// Ends a tracker and drops what it still held. Its id means nothing afterwards.
    pub fn stop_listening(&mut self, id: ListenId) {
        if let Some(slot) = self.listens.get_mut(id.0) {
            *slot = None;
        }
    }

    /// What happened since the last call, in order.
    pub fn take_listen_events(&mut self, id: ListenId) -> Vec<ListenEvent> {
        self.listen(id)
            .map(|listen| std::mem::take(&mut listen.events))
            .unwrap_or_default()
    }

    fn listen(&mut self, id: ListenId) -> Option<&mut Listen> {
        self.listens.get_mut(id.0)?.as_mut()
    }

    /// The play being heard now on this tracker, and how much of it was heard: forward movement at normal speed,
    /// without jumps or pauses. `None` before the song has really started.
    pub fn listen_heard_now(&self, id: ListenId) -> Option<(u32, u64)> {
        self.listens.get(id.0)?.as_ref()?.heard_now()
    }

    /// Whether the listener wants the playing song shown as what they are playing now, for [`ListenEvent::Start`].
    pub fn set_listen_now_playing(&mut self, id: ListenId, on: bool) {
        if let Some(listen) = self.listen(id) {
            listen.now_playing = on;
        }
    }

    pub(crate) fn tick_listen(&mut self, now_ms: u64) {
        let heard = self.session.heard();
        for listen in self.listens.iter_mut().flatten() {
            let now_playing = listen.now_playing;
            listen.step(now_ms, heard, now_playing);
        }
    }

    /// A song played to its end: the next time through is a new play, also with Repeat one.
    pub(crate) fn listen_song_ended(&mut self) {
        for listen in self.listens.iter_mut().flatten() {
            listen.ends += 1;
        }
    }
}

#[cfg(test)]
#[path = "listen_tests.rs"]
mod tests;
