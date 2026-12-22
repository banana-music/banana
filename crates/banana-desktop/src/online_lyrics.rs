//! Asks LRCLIB for lyrics on a thread of its own. One request at a time, only the newest job, and only while its song is
//! still wanted. Answers are kept in memory until Banana closes (nothing on disk, nothing in the log), and nothing is sent
//! while the server asked for a pause.

use banana_api::lrclib::{Answer, Lrclib, Song};
use banana_core::{ids::EntryId, lyrics::Lyrics};
use std::{
    collections::{HashMap, VecDeque},
    hash::{BuildHasher, RandomState},
    io,
    panic::{self, AssertUnwindSafe},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

const USER_AGENT: &str = concat!(
    "Banana/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/banana-music/banana)"
);
/// LRCLIB asks for a short delay between requests.
const SPACING: Duration = Duration::from_millis(500);
/// The answers kept, oldest forgotten first.
const KEPT: usize = 200;

/// What the page is told: the lyrics, or none, or that LRCLIB could not be asked.
pub type Outcome = Result<Option<Lyrics>, ()>;

pub struct OnlineLyrics {
    jobs: mpsc::Sender<(EntryId, Song)>,
    allowed: Arc<AtomicBool>,
    /// The songs still current or next. `None` until the first call, when every job is wanted.
    wanted: Arc<Mutex<Option<Vec<EntryId>>>>,
}

impl OnlineLyrics {
    /// `report` runs on the worker thread. It returns false when nobody listens any more, which ends the worker.
    pub fn spawn(report: impl Fn(EntryId, Outcome) -> bool + Send + 'static) -> io::Result<Self> {
        let client = Lrclib::new(USER_AGENT);
        Self::spawn_with(move |song| client.get(song), report)
    }

    fn spawn_with(
        fetch: impl Fn(&Song) -> Answer + Send + 'static,
        report: impl Fn(EntryId, Outcome) -> bool + Send + 'static,
    ) -> io::Result<Self> {
        let (jobs, queue) = mpsc::channel::<(EntryId, Song)>();
        let allowed = Arc::new(AtomicBool::new(true));
        let switch = Arc::clone(&allowed);
        let wanted: Arc<Mutex<Option<Vec<EntryId>>>> = Arc::default();
        let still = Arc::clone(&wanted);
        thread::Builder::new()
            .name("banana-lrclib".into())
            .spawn(move || {
                let mut cache = Cache::default();
                let mut blocked_until = Instant::now();
                let mut next_send = Instant::now();
                while let Ok(mut job) = queue.recv() {
                    // Waits out the space between requests before choosing, so a newer song takes the place of this one.
                    // A kept answer sends nothing and waits for nothing.
                    loop {
                        while let Ok(newer) = queue.try_recv() {
                            job = newer;
                        }
                        let wait = next_send.saturating_duration_since(Instant::now());
                        if wait.is_zero() || cache.answers.contains_key(&job.1) {
                            break;
                        }
                        thread::sleep(wait);
                    }
                    // A job queued before the switch was turned off, or for a song since skipped, is not sent.
                    let skipped = still
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .as_ref()
                        .is_some_and(|wanted| !wanted.contains(&job.0));
                    if !switch.load(Ordering::SeqCst) || skipped {
                        continue;
                    }
                    let (entry, song) = job;
                    let outcome = if let Some(kept) = cache.answers.get(&song) {
                        Ok(kept.clone())
                    } else if Instant::now() < blocked_until {
                        Err(())
                    } else {
                        let answer = panic::catch_unwind(AssertUnwindSafe(|| fetch(&song)))
                            .unwrap_or(Answer::Failed);
                        let outcome = match answer {
                            Answer::Found(lyrics) => Ok(cache.keep(song, Some(lyrics))),
                            Answer::Missing => Ok(cache.keep(song, None)),
                            Answer::Wait(wait) => {
                                blocked_until = Instant::now() + jittered(wait);
                                Err(())
                            }
                            Answer::Failed => Err(()),
                        };
                        next_send = Instant::now() + SPACING;
                        outcome
                    };
                    if !report(entry, outcome) {
                        break;
                    }
                }
            })?;
        Ok(Self {
            jobs,
            allowed,
            wanted,
        })
    }

    /// Follows the listener's switch.
    pub fn allow(&self, on: bool) {
        self.allowed.store(on, Ordering::SeqCst);
    }

    /// Names the entries a waiting lookup may still be sent for.
    pub fn want(&self, entries: Vec<EntryId>) {
        *self.wanted.lock().unwrap_or_else(PoisonError::into_inner) = Some(entries);
    }

    pub fn find(&self, entry: EntryId, song: Song) {
        let _ = self.jobs.send((entry, song));
    }
}

/// Up to 30 percent longer, so many copies refused at once do not come back at once.
fn jittered(wait: Duration) -> Duration {
    let part = RandomState::new().hash_one(0_u8) % 301;
    wait + wait.mul_f64(part as f64 / 1000.0)
}

#[derive(Default)]
struct Cache {
    answers: HashMap<Song, Option<Lyrics>>,
    order: VecDeque<Song>,
}

impl Cache {
    fn keep(&mut self, song: Song, lyrics: Option<Lyrics>) -> Option<Lyrics> {
        if self.order.len() == KEPT
            && let Some(oldest) = self.order.pop_front()
        {
            self.answers.remove(&oldest);
        }
        self.order.push_back(song.clone());
        self.answers.insert(song, lyrics.clone());
        lyrics
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    fn song(title: &str) -> Song {
        Song {
            title: title.into(),
            artist: "The Test Kettles".into(),
            album: None,
            duration_secs: 90,
        }
    }

    fn worker(answer: Answer) -> (OnlineLyrics, mpsc::Receiver<Outcome>, Arc<AtomicUsize>) {
        let asked = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&asked);
        let (tx, rx) = mpsc::channel();
        let worker = OnlineLyrics::spawn_with(
            move |_| {
                count.fetch_add(1, Ordering::SeqCst);
                answer.clone()
            },
            move |_, outcome| tx.send(outcome).is_ok(),
        )
        .expect("a thread");
        (worker, rx, asked)
    }

    fn entry() -> EntryId {
        EntryId::from_raw(1)
    }

    fn next(rx: &mpsc::Receiver<Outcome>) -> Outcome {
        rx.recv_timeout(Duration::from_secs(10)).expect("an answer")
    }

    #[test]
    fn not_found_is_remembered_and_a_failure_is_not() {
        let (lyrics, answers, asked) = worker(Answer::Missing);
        for _ in 0..2 {
            lyrics.find(entry(), song("one"));
            assert_eq!(next(&answers), Ok(None));
        }
        assert_eq!(asked.load(Ordering::SeqCst), 1);

        let (lyrics, answers, asked) = worker(Answer::Failed);
        for _ in 0..2 {
            lyrics.find(entry(), song("one"));
            assert_eq!(next(&answers), Err(()));
        }
        assert_eq!(asked.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn nothing_is_sent_while_the_server_asked_for_a_pause() {
        let (lyrics, answers, asked) = worker(Answer::Wait(Duration::from_secs(60)));
        lyrics.find(entry(), song("one"));
        assert_eq!(next(&answers), Err(()));
        lyrics.find(entry(), song("two"));
        assert_eq!(next(&answers), Err(()));
        assert_eq!(asked.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_job_for_a_song_no_longer_wanted_is_not_sent() {
        let (lyrics, answers, asked) = worker(Answer::Missing);
        lyrics.want(vec![EntryId::from_raw(2)]);
        lyrics.find(entry(), song("skipped"));
        lyrics.find(EntryId::from_raw(2), song("playing"));
        assert_eq!(next(&answers), Ok(None));
        lyrics.want(Vec::new());
        lyrics.find(entry(), song("skipped too"));
        assert!(answers.recv_timeout(Duration::from_millis(700)).is_err());
        assert_eq!(asked.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_job_still_queued_when_the_switch_goes_off_is_not_sent() {
        let (started, starts) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let (tx, answers) = mpsc::channel();
        let lyrics = OnlineLyrics::spawn_with(
            move |song| {
                let _ = started.send(song.title.clone());
                let _ = released.recv_timeout(Duration::from_secs(10));
                Answer::Missing
            },
            move |_, outcome| tx.send(outcome).is_ok(),
        )
        .expect("a thread");
        lyrics.find(entry(), song("one"));
        assert_eq!(
            starts.recv_timeout(Duration::from_secs(10)).as_deref(),
            Ok("one")
        );
        lyrics.find(entry(), song("two"));
        lyrics.allow(false);
        release.send(()).expect("the worker");
        assert_eq!(next(&answers), Ok(None));
        assert!(starts.recv_timeout(Duration::from_secs(2)).is_err());
    }

    #[test]
    fn the_user_agent_names_the_app_and_its_page() {
        assert!(USER_AGENT.starts_with("Banana/"));
        assert!(USER_AGENT.ends_with("(https://github.com/banana-music/banana)"));
        assert!(!USER_AGENT.contains('@'));
        for _ in 0..50 {
            let wait = jittered(Duration::from_secs(10));
            assert!(wait >= Duration::from_secs(10) && wait <= Duration::from_secs(13));
        }
    }
}
