//! Lyrics for the song playing. The router does no I/O: it queues a local song for the shell to read, and, when online
//! lyrics are on and a song has none of its own, asks the shell to look it up. Two askers want them: the page, while a
//! view shows lyrics, and the Discord card with live lyrics on. An answer reaches the page only if the page asked, and
//! only while that queue entry is still the current one.

use super::{HostMode, Router};
use banana_core::ids::{EntryId, LocalId, TrackIdentity};
use banana_core::lyrics::{Lyrics, LyricsSource, LyricsText, SongNames};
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
    Asked(OnlineRequest),
}

/// What the router knows about who wants lyrics, and the ones found for the song playing.
#[derive(Debug, Default)]
pub(super) struct Wanted {
    /// The entry the page last asked about.
    page: Option<EntryId>,
    /// The entry the Discord card has already asked for.
    card: Option<EntryId>,
    /// The lookup due or under way was started for the card, not by a view on screen.
    for_card: bool,
    found: Option<(EntryId, Lyrics)>,
}

impl Online {
    fn entry(&self) -> Option<EntryId> {
        match self {
            Self::Idle => None,
            Self::Waiting { request, .. } | Self::Due(request) | Self::Asked(request) => {
                Some(request.entry)
            }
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
        self.wanted.page = Some(entry);
        // The card may already have looked this song up; nothing is asked twice.
        if let Some((found, lyrics)) = &self.wanted.found
            && *found == entry
            && lyrics.source == LyricsSource::Lrclib
            && self.prefs.online_lyrics
        {
            return vec![answer(entry, Some(lyrics.clone()), None)];
        }
        if self.online.entry() == Some(entry) {
            if let Online::Waiting {
                request,
                started: true,
                ..
            } = &self.online
            {
                self.online = Online::Due(request.clone());
                self.wanted.for_card = false;
            }
            return vec![searching(entry)];
        }
        self.start_lyrics(entry, track).into_iter().collect()
    }

    /// Starts reading or looking up the lyrics of the current song. The message is what the page would be told now.
    fn start_lyrics(&mut self, entry: EntryId, track: TrackMeta) -> Option<Outbound> {
        match track.identity {
            TrackIdentity::Local(song) if self.mode == HostMode::Local => {
                self.lyrics_request = Some(LyricsRequest { entry, song });
                None
            }
            // A local song outside the library has nothing to read and no tags to name it.
            TrackIdentity::Local(_) => Some(answer(entry, None, None)),
            // A SoundCloud set is one entry that moves between songs, and its name is the set's.
            TrackIdentity::SoundCloud(link) if link.is_playlist() => {
                Some(answer(entry, None, None))
            }
            _ => {
                let names = SongNames {
                    title: track.title.as_str().to_owned(),
                    artist: track.artist.as_str().to_owned(),
                    album: track.album.as_ref().map(|album| album.as_str().to_owned()),
                };
                Some(self.look_up(entry, names, track.duration_ms))
            }
        }
    }

    /// True while the Discord card shows lyrics: Discord status, Live lyrics and a build that can reach Discord.
    pub fn card_wants_lyrics(&self) -> bool {
        self.discord_available
            && self.prefs.discord
            && self.prefs.discord_card.live_lyrics
            && self.mode != HostMode::Demo
    }

    /// The timed lyrics the Discord card may show for the current song.
    pub fn card_lyrics(&self) -> Option<&Lyrics> {
        if !self.card_wants_lyrics() {
            return None;
        }
        let (current, _) = self.current_song()?;
        self.wanted
            .found
            .as_ref()
            .filter(|(entry, lyrics)| {
                // With online lyrics off, the lines LRCLIB gave are not shown either.
                *entry == current
                    && (lyrics.source != LyricsSource::Lrclib || self.prefs.online_lyrics)
            })
            .map(|(_, lyrics)| lyrics)
    }

    /// True while a lookup only the card asked for is due or under way, so the shell may still send it.
    pub fn lookup_is_for_card(&self) -> bool {
        self.wanted.for_card
    }

    /// Ask for the card's lyrics again, after a setting that changes what can be found.
    pub(super) fn ask_card_lyrics_again(&mut self) {
        self.wanted.card = None;
    }

    /// Called on every tick: asks for the lyrics of a new song while the card shows them, and takes back a lookup the
    /// card started once it does not.
    pub(super) fn tick_card_lyrics(&mut self) {
        if !self.card_wants_lyrics() {
            self.wanted.card = None;
            if std::mem::take(&mut self.wanted.for_card) {
                self.online = match std::mem::take(&mut self.online) {
                    // A view asked about this song too: it goes on waiting for that view's next ask.
                    Online::Due(request) if self.wanted.page == Some(request.entry) => {
                        Online::Waiting {
                            request,
                            since: None,
                            started: false,
                        }
                    }
                    Online::Asked(request) if self.wanted.page == Some(request.entry) => {
                        Online::Asked(request)
                    }
                    Online::Waiting {
                        request,
                        since,
                        started,
                    } => Online::Waiting {
                        request,
                        since,
                        started,
                    },
                    _ => Online::Idle,
                };
            }
            return;
        }
        let Some((entry, track)) = self.current_song() else {
            return;
        };
        if self.wanted.card == Some(entry) {
            return;
        }
        self.wanted.card = Some(entry);
        let known = self
            .wanted
            .found
            .as_ref()
            .is_some_and(|(id, _)| *id == entry);
        if !known && self.online.entry() != Some(entry) {
            let _ = self.start_lyrics(entry, track);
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
        let message = match (lyrics, names) {
            (None, Some(names)) => self.look_up(entry, names, track.duration_ms),
            (lyrics, _) => {
                self.keep_lyrics(entry, lyrics.as_ref());
                answer(entry, lyrics, None)
            }
        };
        self.for_page(entry, message)
    }

    fn keep_lyrics(&mut self, entry: EntryId, lyrics: Option<&Lyrics>) {
        self.wanted.found = lyrics.map(|lyrics| (entry, lyrics.clone()));
    }

    /// An answer only the card asked for stays here.
    fn for_page(&self, entry: EntryId, message: Outbound) -> Vec<Outbound> {
        if self.wanted.card == Some(entry) && self.wanted.page != Some(entry) {
            Vec::new()
        } else {
            vec![message]
        }
    }

    /// The song to look up now, once.
    pub fn take_online_lyrics_request(&mut self) -> Option<OnlineRequest> {
        match std::mem::take(&mut self.online) {
            Online::Due(request) => {
                self.online = Online::Asked(request.clone());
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
        if !matches!(&self.online, Online::Asked(asked) if asked.entry == entry) {
            return Vec::new();
        }
        self.online = Online::Idle;
        self.wanted.for_card = false;
        if self
            .current_song()
            .is_none_or(|(current, _)| current != entry)
        {
            return Vec::new();
        }
        let message = match found {
            Ok(lyrics) => {
                self.keep_lyrics(entry, lyrics.as_ref());
                answer(entry, lyrics, None)
            }
            Err(()) => answer(entry, None, Some(LyricsOnline::Unreachable)),
        };
        self.for_page(entry, message)
    }

    /// The shell did not send the lookup of `entry`, because only the card wanted it and the card had stopped. A view
    /// that has asked about the song since then waits for it again, and is due like any other view's lookup.
    pub fn skip_online_lyrics(&mut self, entry: EntryId) {
        match std::mem::take(&mut self.online) {
            Online::Asked(request) if request.entry == entry => {
                self.wanted.for_card = false;
                // The card may be back on by now: it asks again.
                self.wanted.card = None;
                if self.wanted.page == Some(entry) {
                    self.online = Online::Waiting {
                        request,
                        since: None,
                        started: false,
                    };
                }
            }
            other => self.online = other,
        }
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
                self.wanted.for_card = false;
                return;
            }
        };
        let card = self.card_wants_lyrics();
        if let Online::Waiting {
            request,
            since,
            started,
        } = &mut self.online
        {
            *since = playing.then(|| since.unwrap_or(now_ms));
            *started = since.is_some_and(|since| now_ms.saturating_sub(since) >= STARTED_MS);
            // The card needs no view on screen: it is due as soon as the song has really started.
            if card && *started {
                self.online = Online::Due(request.clone());
                self.wanted.for_card = true;
            }
        }
    }

    /// Online lyrics were turned off: a lookup not yet sent is forgotten.
    pub(super) fn drop_online_lyrics(&mut self) -> Vec<Outbound> {
        let entry = self.online.entry();
        self.online = Online::Idle;
        self.wanted.for_card = false;
        entry
            .map(|entry| self.for_page(entry, answer(entry, None, None)))
            .unwrap_or_default()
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
