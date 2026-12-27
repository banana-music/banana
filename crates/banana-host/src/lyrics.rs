//! Lyrics for the song playing and, when online lyrics are on, the one after it. The router does no I/O: it queues a
//! local song for the shell to read, and a song with no lyrics of its own for the shell to look up. The song that starts
//! is looked up at once, with lyrics open or closed, and the next one as soon as that has its answer. The page gets an
//! answer only for the current entry, and only once it has asked. The Discord card with live lyrics on reads the same
//! answers, except Apple Music's, and has the song's own lyrics read while online lyrics are off. An Apple Music song LRCLIB
//! has nothing for is asked about at Apple, while the listener is signed in there.

use super::{AppleRequest, HostMode, Router};
use banana_core::ids::{CatalogId, EntryId, LocalId, TrackIdentity};
use banana_core::lyrics::{Lyrics, LyricsSource, LyricsText, SongNames};
use banana_core::queue::RepeatMode;
use banana_core::session::QueueSnapshot;
use banana_core::track::TrackMeta;
use banana_ipc::{LyricsOnline, MAX_FRAME_BYTES, Outbound};
use serde::Serialize;

/// Room the message around the lines takes, generously.
const ENVELOPE_BYTES: usize = 256;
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

/// Where the lyrics of one entry stand.
#[derive(Debug)]
enum Stage {
    /// The shell is reading the song's own lyrics and names.
    Reading,
    /// A lookup not yet taken by the shell.
    Due(OnlineRequest),
    /// With the shell.
    Asked,
    /// LRCLIB has none, so the Apple worker is asked about its song.
    AskedApple,
    /// A song whose length its player tells only once it plays, such as a SoundCloud link. LRCLIB needs the length, so the
    /// lookup waits for it. The page is told nothing until then.
    NoLength,
    Ready(Option<Lyrics>),
    /// Nothing was found, and the shell is reading the local song once more. The page is told what is known meanwhile.
    Rereading,
    /// LRCLIB could not be asked. Tried again when the page asks, or when the next song becomes the current one.
    Failed,
}

/// The lyrics of the current entry and the next one, never more.
#[derive(Debug, Default)]
pub(super) struct Lookups {
    songs: Vec<(EntryId, Stage)>,
    current: Option<EntryId>,
    /// The entry whose answer the page is waiting for.
    asked: Option<EntryId>,
}

impl Lookups {
    fn stage(&self, entry: EntryId) -> Option<&Stage> {
        self.songs
            .iter()
            .find(|(id, _)| *id == entry)
            .map(|(_, stage)| stage)
    }

    fn set(&mut self, entry: EntryId, stage: Stage) {
        self.songs.retain(|(id, _)| *id != entry);
        self.songs.push((entry, stage));
    }
}

/// The current entry, whether it is playing or about to, and the entry that follows it.
struct Around {
    current: (EntryId, TrackMeta),
    playing: bool,
    next: Option<(EntryId, TrackMeta)>,
}

impl Router {
    /// The page asked for the lyrics of `entry`. A request for an entry that is no longer current is dropped: the page
    /// asks again for the new one.
    pub(super) fn request_lyrics(&mut self, entry: EntryId) -> Vec<Outbound> {
        let Some(around) = self.around() else {
            return Vec::new();
        };
        if around.current.0 != entry {
            return Vec::new();
        }
        self.keep_around(&around);
        self.lookups.asked = Some(entry);
        if self.had_nothing(entry, &around.current.1) {
            self.start(entry, &around.current.1);
            self.lookups.set(entry, Stage::Rereading);
        } else if matches!(self.lookups.stage(entry), None | Some(Stage::Failed))
            || self.length_arrived(entry, &around.current.1)
        {
            self.start(entry, &around.current.1);
        }
        self.reply(entry)
    }

    /// True while the Discord card shows lyrics: Discord status, Live lyrics and a build that can reach Discord.
    pub fn card_wants_lyrics(&self) -> bool {
        self.discord_available
            && self.prefs.discord
            && self.prefs.discord_card.live_lyrics
            && self.mode != HostMode::Demo
    }

    /// The lyrics the Discord card may show for the current song.
    pub fn card_lyrics(&self) -> Option<&Lyrics> {
        if !self.card_wants_lyrics() {
            return None;
        }
        match self.lookups.stage(self.around()?.current.0) {
            // Apple's lyrics are for the listener, not for everybody who sees the card.
            Some(Stage::Ready(lyrics)) => lyrics
                .as_ref()
                .filter(|lyrics| lyrics.source != LyricsSource::AppleMusic),
            _ => None,
        }
    }

    /// The newest search of local lyrics, once.
    pub fn take_lyrics_search(&mut self) -> Option<(u32, String)> {
        self.lyrics_search.take()
    }

    /// The newest local song whose lyrics are to be read, once.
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
        let Some(around) = self.around() else {
            return Vec::new();
        };
        self.keep_around(&around);
        let again = matches!(self.lookups.stage(entry), Some(Stage::Rereading));
        if !again && !matches!(self.lookups.stage(entry), Some(Stage::Reading)) {
            return Vec::new();
        }
        let track = if around.current.0 == entry {
            Some(&around.current.1)
        } else {
            around.next.as_ref().map(|(_, track)| track)
        };
        match (lyrics, names, track) {
            // A song read again was looked up the first time, so only its own lyrics can be new.
            (None, Some(names), Some(track)) if !again => {
                self.look_up(entry, names, track.duration_ms);
            }
            (lyrics, _, _) => self.lookups.set(entry, Stage::Ready(lyrics)),
        }
        self.answer_and_go_on(entry)
    }

    /// The song to look up now, once.
    pub fn take_online_lyrics_request(&mut self) -> Option<OnlineRequest> {
        let stage = self
            .lookups
            .songs
            .iter_mut()
            .map(|(_, stage)| stage)
            .find(|stage| matches!(stage, Stage::Due(_)))?;
        match std::mem::replace(stage, Stage::Asked) {
            Stage::Due(request) => Some(request),
            _ => None,
        }
    }

    /// The entries a lookup may still be sent for. The shell drops any other one that is still waiting to go.
    pub fn online_lyrics_wanted(&mut self) -> Vec<EntryId> {
        // The queue may have moved since the last tick.
        if let Some(around) = self.around() {
            self.keep_around(&around);
        }
        self.lookups
            .songs
            .iter()
            .filter(|(_, stage)| matches!(stage, Stage::Due(_) | Stage::Asked))
            .map(|(entry, _)| *entry)
            .collect()
    }

    /// The shell's lookup of `entry` ended: lyrics, none, or (`Err`) LRCLIB could not be asked.
    pub fn finish_online_lyrics(
        &mut self,
        entry: EntryId,
        found: Result<Option<Lyrics>, ()>,
    ) -> Vec<Outbound> {
        let Some(around) = self.around() else {
            return Vec::new();
        };
        self.keep_around(&around);
        if !matches!(self.lookups.stage(entry), Some(Stage::Asked)) {
            return Vec::new();
        }
        let stage = match found {
            Ok(None) => {
                if let Some(song) = self.apple_song(&around, entry) {
                    // The worker keeps only the newest question, so a song that waited there is looked up again later.
                    self.lookups
                        .songs
                        .retain(|(_, stage)| !matches!(stage, Stage::AskedApple));
                    self.apple
                        .requests
                        .push(AppleRequest::Lyrics { entry, song });
                    self.apple.lyrics_asked = true;
                    // The page already knows that Banana is looking.
                    self.lookups.set(entry, Stage::AskedApple);
                    return Vec::new();
                }
                Stage::Ready(None)
            }
            Ok(lyrics) => Stage::Ready(lyrics),
            Err(()) => Stage::Failed,
        };
        self.lookups.set(entry, stage);
        self.answer_and_go_on(entry)
    }

    /// The Apple Music song of `entry`, while the listener is signed in there.
    fn apple_song(&self, around: &Around, entry: EntryId) -> Option<CatalogId> {
        let track = around
            .next
            .iter()
            .chain([&around.current])
            .find(|(id, _)| *id == entry)
            .map(|(_, track)| track)?;
        match &track.identity {
            TrackIdentity::Catalog(song) if self.apple.connected() => Some(song.clone()),
            _ => None,
        }
    }

    /// The Apple worker's answer for `entry`. That Apple could not be asked is not told apart from a song without lyrics:
    /// LRCLIB has said that already.
    pub(super) fn finish_apple_lyrics(
        &mut self,
        entry: EntryId,
        lyrics: Option<LyricsText>,
    ) -> Vec<Outbound> {
        let Some(around) = self.around() else {
            return Vec::new();
        };
        self.keep_around(&around);
        if !matches!(self.lookups.stage(entry), Some(Stage::AskedApple)) {
            return Vec::new();
        }
        self.apple.lyrics_asked = false;
        let lyrics = lyrics.map(|text| Lyrics {
            source: LyricsSource::AppleMusic,
            text,
        });
        self.lookups.set(entry, Stage::Ready(lyrics));
        self.answer_and_go_on(entry)
    }

    /// Takes the question at Apple back once its song was skipped or online lyrics were turned off. It can wait there for
    /// the store's country or for room, and must not go out after that.
    pub(super) fn withdraw_apple_lyrics(&mut self) {
        if !self.apple.lyrics_asked {
            return;
        }
        if let Some(around) = self.around() {
            self.keep_around(&around);
            if self
                .lookups
                .songs
                .iter()
                .any(|(_, stage)| matches!(stage, Stage::AskedApple))
            {
                return;
            }
        }
        self.apple.lyrics_asked = false;
        self.apple
            .requests
            .retain(|request| !matches!(request, AppleRequest::Lyrics { .. }));
        self.apple.requests.push(AppleRequest::CancelLyrics);
    }

    /// Looks up the current song, and after it the next one. Called on every tick and after every answer.
    pub(super) fn tick_online_lyrics(&mut self) {
        let card = self.card_wants_lyrics();
        if !self.prefs.online_lyrics && !card && self.lookups.songs.is_empty() {
            return;
        }
        let Some(around) = self.around() else {
            self.lookups = Lookups::default();
            self.lyrics_request = None;
            return;
        };
        self.keep_around(&around);
        // A paused queue, such as one restored at start, sends nothing until it plays or the page asks.
        let current = around.current.0;
        if !self.prefs.online_lyrics || self.mode == HostMode::Demo || !around.playing {
            // With online lyrics off nothing can be sent, so the card's song has its own lyrics read all the same.
            if card && !self.prefs.online_lyrics && self.lookups.stage(current).is_none() {
                self.start(current, &around.current.1);
            }
            return;
        }
        if self.length_arrived(current, &around.current.1) {
            self.start(current, &around.current.1);
            return;
        }
        match self.lookups.stage(current) {
            None => self.start(current, &around.current.1),
            Some(Stage::Ready(_) | Stage::Failed) => {
                if let Some((next, track)) = &around.next
                    && self.lookups.stage(*next).is_none()
                {
                    self.start(*next, track);
                }
            }
            Some(_) => {}
        }
    }

    /// The online switch changed: everything learned or waiting online is forgotten, the songs' own lyrics stay.
    pub(super) fn online_lyrics_switched(&mut self) -> Vec<Outbound> {
        let waiting = self.lookups.asked.filter(|entry| {
            !self.prefs.online_lyrics
                && matches!(
                    self.lookups.stage(*entry),
                    Some(Stage::Due(_) | Stage::Asked | Stage::AskedApple)
                )
        });
        self.lookups.songs.retain(|(_, stage)| match stage {
            Stage::Reading | Stage::Rereading => true,
            Stage::Ready(Some(lyrics)) => {
                matches!(lyrics.source, LyricsSource::File | LyricsSource::Tags)
            }
            _ => false,
        });
        if waiting.is_some() {
            self.lookups.asked = None;
        }
        waiting
            .map(|entry| answer(entry, None, None))
            .into_iter()
            .collect()
    }

    /// Forgets the entries that are neither current nor next.
    fn keep_around(&mut self, around: &Around) {
        let current = around.current.0;
        let next = around.next.as_ref().map(|(entry, _)| *entry);
        if self.lookups.current != Some(current) {
            self.lookups.current = Some(current);
            self.lookups
                .songs
                .retain(|(id, stage)| *id != current || !matches!(stage, Stage::Failed));
            if self.lookups.asked != Some(current) {
                self.lookups.asked = None;
            }
        }
        self.lookups
            .songs
            .retain(|(id, _)| *id == current || Some(*id) == next);
        if self
            .lyrics_request
            .as_ref()
            .is_some_and(|request| self.lookups.stage(request.entry).is_none())
        {
            self.lyrics_request = None;
        }
    }

    /// A local song found to have no lyrics. Its `.lrc` file may have been added since, so it is read again when the
    /// page asks. It is not looked up online again.
    fn had_nothing(&self, entry: EntryId, track: &TrackMeta) -> bool {
        matches!(self.lookups.stage(entry), Some(Stage::Ready(None)))
            && matches!(track.identity, TrackIdentity::Local(_))
    }

    /// The lookup of `entry` waited for the song's length, and now it is known.
    fn length_arrived(&self, entry: EntryId, track: &TrackMeta) -> bool {
        matches!(self.lookups.stage(entry), Some(Stage::NoLength)) && track.duration_ms.is_some()
    }

    /// Finds where the lyrics of `entry` come from and queues that work.
    fn start(&mut self, entry: EntryId, track: &TrackMeta) {
        // The shell works on one song at a time and the current one goes first, so a next song still on its way is
        // forgotten and asked for again after it.
        if self.lookups.current == Some(entry) {
            self.lookups
                .songs
                .retain(|(_, stage)| matches!(stage, Stage::Ready(_) | Stage::Failed));
        }
        match &track.identity {
            TrackIdentity::Local(song) if self.mode == HostMode::Local => {
                self.lyrics_request = Some(LyricsRequest {
                    entry,
                    song: song.clone(),
                });
                self.lookups.set(entry, Stage::Reading);
            }
            // A local song outside the library has nothing to read and no tags to name it.
            TrackIdentity::Local(_) => self.lookups.set(entry, Stage::Ready(None)),
            // A SoundCloud set is one entry that moves between songs, and its name is the set's.
            TrackIdentity::SoundCloud(link) if link.is_playlist() => {
                self.lookups.set(entry, Stage::Ready(None));
            }
            identity => {
                // The album of a SoundCloud song is the name of the playlist it came from.
                let album = track
                    .album
                    .as_ref()
                    .filter(|_| !matches!(identity, TrackIdentity::SoundCloud(_)));
                let names = SongNames {
                    title: track.title.as_str().to_owned(),
                    artist: track.artist.as_str().to_owned(),
                    album: album.map(|album| album.as_str().to_owned()),
                };
                self.look_up(entry, names, track.duration_ms);
            }
        }
    }

    /// Queues a lookup when online lyrics are on and the song is named well enough.
    fn look_up(&mut self, entry: EntryId, names: SongNames, duration_ms: Option<u32>) {
        // A length that is not known yet is no reason to give up; one that LRCLIB does not take is.
        let duration_secs = duration_ms.map(|ms| ms.saturating_add(500) / 1_000);
        let known = |text: &str, stand_in: &str| !text.trim().is_empty() && text != stand_in;
        if !self.prefs.online_lyrics
            || self.mode == HostMode::Demo
            || duration_secs.is_some_and(|secs| !(1..=MAX_LOOKUP_SECS).contains(&secs))
            || !known(&names.title, "Unknown Title")
            || !known(&names.artist, "Unknown Artist")
        {
            self.lookups.set(entry, Stage::Ready(None));
            return;
        }
        let Some(duration_secs) = duration_secs else {
            self.lookups.set(entry, Stage::NoLength);
            return;
        };
        let album = names.album.filter(|album| known(album, "Unknown Album"));
        self.lookups.set(
            entry,
            Stage::Due(OnlineRequest {
                entry,
                names: SongNames { album, ..names },
                duration_secs,
            }),
        );
    }

    /// What the page is told about `entry` right now.
    fn reply(&mut self, entry: EntryId) -> Vec<Outbound> {
        let message = match self.lookups.stage(entry) {
            None | Some(Stage::Reading | Stage::NoLength) => return Vec::new(),
            Some(Stage::Due(_) | Stage::Asked | Stage::AskedApple) => {
                return vec![answer(entry, None, Some(LyricsOnline::Searching))];
            }
            Some(Stage::Ready(lyrics)) => answer(entry, lyrics.clone(), None),
            // The page stays on the list of entries waited for, in case the file has lyrics now.
            Some(Stage::Rereading) => return vec![answer(entry, None, None)],
            Some(Stage::Failed) => answer(entry, None, Some(LyricsOnline::Unreachable)),
        };
        self.lookups.asked = None;
        vec![message]
    }

    fn answer_and_go_on(&mut self, entry: EntryId) -> Vec<Outbound> {
        let waited = self.lookups.asked == Some(entry) && self.lookups.current == Some(entry);
        let outbound = if waited {
            self.reply(entry)
        } else {
            Vec::new()
        };
        self.tick_online_lyrics();
        outbound
    }

    /// Every turn of the core asks, so only these two songs are copied, not the queue.
    fn around(&self) -> Option<Around> {
        let QueueSnapshot::Open {
            current: Some(view),
            playing,
            play_pending,
            repeat,
            ..
        } = self.session.snapshot_of_current()
        else {
            return None;
        };
        let (_, mut upcoming) = self.session.queue_entries();
        let next = upcoming
            .next()
            .filter(|_| repeat != RepeatMode::One)
            .map(|entry| (entry.id, entry.track.clone()));
        Some(Around {
            current: (view.entry.id, view.entry.track),
            playing: playing || play_pending,
            next,
        })
    }
}

fn answer(entry: EntryId, lyrics: Option<Lyrics>, online: Option<LyricsOnline>) -> Outbound {
    Outbound::Lyrics {
        entry,
        lyrics: lyrics.map(fit),
        online,
    }
}

/// Lyrics too long for one message to the page lose the times of their words first. What is still too long is cut after
/// the last line that fits.
fn fit(mut lyrics: Lyrics) -> Lyrics {
    match &mut lyrics.text {
        LyricsText::Synced(lines) => {
            if fitting(lines) < lines.len() {
                for line in lines.iter_mut() {
                    line.words = Vec::new();
                }
            }
            lines.truncate(fitting(lines));
        }
        LyricsText::Plain(lines) => lines.truncate(fitting(lines)),
    }
    lyrics
}

/// How many of the lines, from the first, fit in one message.
fn fitting<T: Serialize>(lines: &[T]) -> usize {
    let mut left = MAX_FRAME_BYTES - ENVELOPE_BYTES;
    lines
        .iter()
        .take_while(|line| {
            // The comma after the line counts too.
            let size = serde_json::to_vec(line).map_or(usize::MAX, |json| json.len() + 1);
            left.checked_sub(size).map(|rest| left = rest).is_some()
        })
        .count()
}
