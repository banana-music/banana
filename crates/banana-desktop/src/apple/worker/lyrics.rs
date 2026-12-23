//! The lyrics of an Apple Music song, when LRCLIB has none. One song at a time, in memory only, and only with a sign-in. Apple
//! documents no such read, so everything that goes wrong is the same to the listener: this song has no lyrics.

use super::artist::ARTIST_REF_RESERVE;
use super::*;
use banana_core::lyrics::LyricsText;

/// The answers kept, oldest forgotten first. Cleared with the account.
const KEPT: usize = 50;
/// How long a song waits for the storefront and a free request.
const PATIENCE: Duration = Duration::from_secs(15);
/// After Apple refused a read, none is sent for this long.
const PAUSE: Duration = Duration::from_secs(10 * 60);

#[derive(Default)]
pub(crate) struct Lyrics {
    job: Option<Job>,
    kept: VecDeque<(CatalogId, Option<LyricsText>)>,
    paused_until: Option<Instant>,
}

struct Job {
    entry: EntryId,
    song: CatalogId,
    since: Instant,
    /// The read, once it is sent.
    pending: Option<Pending<Option<LyricsText>>>,
}

impl Lyrics {
    /// Drops the song that is waited for. A read that is not sent yet is not sent.
    pub(super) fn cancel(&mut self) {
        self.job = None;
    }

    /// What the old account asked for is answered with nothing, so the host does not wait for it.
    pub(super) fn forget_account(&mut self) {
        self.kept.clear();
        self.paused_until = None;
        if let Some(job) = &mut self.job {
            job.pending = None;
            job.since = job.since.checked_sub(PATIENCE).unwrap_or(job.since);
        }
    }
}

impl<P: HelperPort> Worker<P> {
    /// The host asks for one song at a time, so a new one means that nobody waits for the one before.
    pub(super) fn song_lyrics(&mut self, entry: EntryId, song: CatalogId) {
        self.lyrics.job = Some(Job {
            entry,
            song,
            since: Instant::now(),
            pending: None,
        });
    }

    pub(super) fn drive_lyrics(&mut self, out: &mut Vec<WorkerOut>) {
        let Some(mut job) = self.lyrics.job.take() else {
            return;
        };
        let lyrics =
            if let Some((_, kept)) = self.lyrics.kept.iter().find(|(song, _)| *song == job.song) {
                kept.clone()
            } else if let Some(pending) = &job.pending {
                match pending.try_result() {
                    None => {
                        self.lyrics.job = Some(job);
                        return;
                    }
                    Some(Ok(lyrics)) => {
                        if self.lyrics.kept.len() == KEPT {
                            self.lyrics.kept.pop_front();
                        }
                        self.lyrics.kept.push_back((job.song, lyrics.clone()));
                        lyrics
                    }
                    Some(Err(error)) => {
                        self.lyrics_failed(&error, out);
                        None
                    }
                }
            } else if !self.signed_in
                || job.since.elapsed() >= PATIENCE
                || self
                    .lyrics
                    .paused_until
                    .is_some_and(|until| Instant::now() < until)
            {
                None
            } else {
                // Playback and the pages go first.
                let free = self.catalog.in_flight() + ARTIST_REF_RESERVE < MAX_IN_FLIGHT;
                match self.storefront.as_ref().filter(|_| free) {
                    None => {
                        self.lyrics.job = Some(job);
                        return;
                    }
                    Some(storefront) => match self.catalog.song_lyrics(storefront, &job.song) {
                        Ok(pending) => {
                            job.pending = Some(pending);
                            self.lyrics.job = Some(job);
                            return;
                        }
                        Err(error) => {
                            self.lyrics_failed(&error, out);
                            None
                        }
                    },
                }
            };
        out.push(WorkerOut::Event(AppleEvent::Lyrics {
            entry: job.entry,
            lyrics,
        }));
    }

    fn lyrics_failed(&mut self, error: &CatalogError, out: &mut Vec<WorkerOut>) {
        if matches!(
            error,
            CatalogError::RateLimited
                | CatalogError::Unauthorized
                | CatalogError::Forbidden
                | CatalogError::Status(_)
        ) {
            self.lyrics.paused_until = Some(Instant::now() + PAUSE);
        }
        out.push(WorkerOut::Log(format!(
            "apple lyrics failed: {}",
            error_name(error)
        )));
    }
}
