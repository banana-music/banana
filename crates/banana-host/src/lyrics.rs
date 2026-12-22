//! Lyrics for the song playing. The router does no I/O: it queues a local song for the shell to read, and, when online
//! lyrics are on and a song has none of its own, asks the shell to look it up. An answer reaches the page only while
//! that queue entry is still the current one.

use super::{HostMode, Router};
use banana_core::ids::{EntryId, LocalId, TrackIdentity};
use banana_core::lyrics::{Lyrics, LyricsText, SongNames};
use banana_core::session::QueueSnapshot;
use banana_core::track::TrackMeta;
use banana_ipc::{LyricsOnline, MAX_FRAME_BYTES, Outbound};
use serde::Serialize;

/// Room the message around the lines takes, generously.
const ENVELOPE_BYTES: usize = 256;
/// How long a song has to have played before it is looked up, so skipping through songs sends nothing.
pub const STARTED_MS: u64 = 2_000;
/// The longest song LRCLIB accepts.
const MAX_LOOKUP_SECS: u32 = 3_600;

/// Lyrics the shell has to read for a queue entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LyricsRequest {
    pub entry: EntryId,
    pub song: LocalId,
}

/// A song the shell has to look up online for a queue entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OnlineRequest {
    pub entry: EntryId,
    pub names: SongNames,
    pub duration_secs: u32,
}

/// The lookup the page is waiting for.
#[derive(Debug, Default)]
pub(super) enum Online {
    #[default]
    Idle,
    /// Waiting for the song to have really started, and then for the page to ask again: it does so only while lyrics
    /// are on screen, so nothing is sent once they are closed.
    Waiting {
        request: OnlineRequest,
        since: Option<u64>,
        started: bool,
    },
    /// Due, and not yet taken by the shell.
    Due(OnlineRequest),
    /// With the shell.
    Asked(EntryId),
}

impl Online {
    fn entry(&self) -> Option<EntryId> {
        match self {
            Self::Idle => None,
            Self::Waiting { request, .. } | Self::Due(request) => Some(request.entry),
            Self::Asked(entry) => Some(*entry),
        }
    }
}

impl Router {
    /// The page asked for the lyrics of `entry`. A request for an entry that is no longer current is dropped: the page
    /// asks again for the new one.
    pub(super) fn request_lyrics(&mut self, entry: EntryId) -> Vec<Outbound> {
        let Some((current, track)) = self.current_song() else {
            return Vec::new();
        };
        if current != entry {
            return Vec::new();
        }
        if self.online.entry() == Some(entry) {
            if let Online::Waiting {
                request,
                started: true,
                ..
            } = &self.online
            {
                self.online = Online::Due(request.clone());
            }
            return vec![searching(entry)];
        }
        match track.identity {
            TrackIdentity::Local(song) if self.mode == HostMode::Local => {
                self.lyrics_request = Some(LyricsRequest { entry, song });
                Vec::new()
            }
            // A local song outside the library has nothing to read and no tags to name it.
            TrackIdentity::Local(_) => vec![answer(entry, None, None)],
            // A SoundCloud set is one entry that moves between songs, and its name is the set's.
            TrackIdentity::SoundCloud(link) if link.is_playlist() => {
                vec![answer(entry, None, None)]
            }
            _ => {
                let names = SongNames {
                    title: track.title.as_str().to_owned(),
                    artist: track.artist.as_str().to_owned(),
                    album: track.album.as_ref().map(|album| album.as_str().to_owned()),
                };
                vec![self.look_up(entry, names, track.duration_ms)]
            }
        }
    }

    /// The newest local song whose lyrics the page asked for, once.
    pub fn take_lyrics_request(&mut self) -> Option<LyricsRequest> {
        self.lyrics_request.take()
    }

    /// The shell read the lyrics of `entry`, or found none. `names` is what the song's tags call it, when they name both
    /// its title and its artist.
    pub fn finish_lyrics(
        &mut self,
        entry: EntryId,
        lyrics: Option<Lyrics>,
        names: Option<SongNames>,
    ) -> Vec<Outbound> {
        let Some((_, track)) = self.current_song().filter(|(current, _)| *current == entry) else {
            return Vec::new();
        };
        match (lyrics, names) {
            (None, Some(names)) => vec![self.look_up(entry, names, track.duration_ms)],
            (lyrics, _) => vec![answer(entry, lyrics, None)],
        }
    }

    /// The song to look up now, once.
    pub fn take_online_lyrics_request(&mut self) -> Option<OnlineRequest> {
        match std::mem::take(&mut self.online) {
            Online::Due(request) => {
                self.online = Online::Asked(request.entry);
                Some(request)
            }
            other => {
                self.online = other;
                None
            }
        }
    }

    /// The shell's lookup of `entry` ended: lyrics, none, or (`Err`) LRCLIB could not be asked. It reaches the page only
    /// while that entry still waits for it.
    pub fn finish_online_lyrics(
        &mut self,
        entry: EntryId,
        found: Result<Option<Lyrics>, ()>,
    ) -> Vec<Outbound> {
        if !matches!(self.online, Online::Asked(asked) if asked == entry) {
            return Vec::new();
        }
        self.online = Online::Idle;
        if self
            .current_song()
            .is_none_or(|(current, _)| current != entry)
        {
            return Vec::new();
        }
        vec![match found {
            Ok(lyrics) => answer(entry, lyrics, None),
            Err(()) => answer(entry, None, Some(LyricsOnline::Unreachable)),
        }]
    }

    /// Called on every tick: marks a waiting lookup once its song has played long enough.
    pub(super) fn tick_online_lyrics(&mut self, now_ms: u64) {
        let Some(entry) = self.online.entry() else {
            return;
        };
        let playing = match self.session.snapshot() {
            QueueSnapshot::Open {
                current: Some(view),
                playing,
                ..
            } if view.entry.id == entry => playing,
            // The song changed: nothing is sent for the one that was skipped.
            _ => {
                self.online = Online::Idle;
                return;
            }
        };
        if let Online::Waiting { since, started, .. } = &mut self.online {
            *since = playing.then(|| since.unwrap_or(now_ms));
            *started = since.is_some_and(|since| now_ms.saturating_sub(since) >= STARTED_MS);
        }
    }

    /// Online lyrics were turned off: a lookup not yet sent is forgotten.
    pub(super) fn drop_online_lyrics(&mut self) -> Vec<Outbound> {
        let entry = self.online.entry();
        self.online = Online::Idle;
        entry
            .map(|entry| answer(entry, None, None))
            .into_iter()
            .collect()
    }

    /// Queues a lookup when the listener asked for online lyrics and the song is named well enough, and says so.
    fn look_up(&mut self, entry: EntryId, names: SongNames, duration_ms: Option<u32>) -> Outbound {
        let duration_secs = duration_ms.map_or(0, |ms| ms.saturating_add(500) / 1_000);
        let known = |text: &str, stand_in: &str| !text.trim().is_empty() && text != stand_in;
        if !self.prefs.online_lyrics
            || self.mode == HostMode::Demo
            || !(1..=MAX_LOOKUP_SECS).contains(&duration_secs)
            || !known(&names.title, "Unknown Title")
            || !known(&names.artist, "Unknown Artist")
        {
            return answer(entry, None, None);
        }
        let album = names.album.filter(|album| known(album, "Unknown Album"));
        self.online = Online::Waiting {
            request: OnlineRequest {
                entry,
                names: SongNames { album, ..names },
                duration_secs,
            },
            since: None,
            started: false,
        };
        searching(entry)
    }

    fn current_song(&self) -> Option<(EntryId, TrackMeta)> {
        match self.session.snapshot() {
            QueueSnapshot::Open {
                current: Some(view),
                ..
            } => Some((view.entry.id, view.entry.track)),
            _ => None,
        }
    }
}

fn searching(entry: EntryId) -> Outbound {
    answer(entry, None, Some(LyricsOnline::Searching))
}

fn answer(entry: EntryId, lyrics: Option<Lyrics>, online: Option<LyricsOnline>) -> Outbound {
    Outbound::Lyrics {
        entry,
        lyrics: lyrics.map(fit),
        online,
    }
}

/// A very long file is cut after the last line that still fits in one message to the page.
fn fit(mut lyrics: Lyrics) -> Lyrics {
    match &mut lyrics.text {
        LyricsText::Synced(lines) => cut(lines),
        LyricsText::Plain(lines) => cut(lines),
    }
    lyrics
}

fn cut<T: Serialize>(lines: &mut Vec<T>) {
    let mut left = MAX_FRAME_BYTES - ENVELOPE_BYTES;
    let fitting = lines
        .iter()
        .take_while(|line| {
            // The comma after the line counts too.
            let size = serde_json::to_vec(line).map_or(usize::MAX, |json| json.len() + 1);
            left.checked_sub(size).map(|rest| left = rest).is_some()
        })
        .count();
    lines.truncate(fitting);
}
