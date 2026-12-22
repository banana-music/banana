//! Asks LRCLIB for lyrics on a thread of its own. One request at a time, only the newest song, answers kept in memory
//! until Banana closes (nothing on disk, nothing in the log), and nothing sent while the server asked for a pause.

use banana_api::lrclib::{Answer, Lrclib, Song};
use banana_core::{ids::EntryId, lyrics::Lyrics};
use std::{
    collections::{HashMap, VecDeque},
    hash::{BuildHasher, RandomState},
    io,
    panic::{self, AssertUnwindSafe},
    sync::{
        Arc,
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
/// How a job ended. `None`: it was not sent, because only the card wanted it and the card had stopped.
pub type Report = Option<Outcome>;

pub struct OnlineLyrics {
    jobs: mpsc::Sender<(EntryId, Song, bool)>,
    allowed: Arc<AtomicBool>,
    card: Arc<AtomicBool>,
}

impl OnlineLyrics {
    /// `report` runs on the worker thread. It returns false when nobody listens any more, which ends the worker.
    pub fn spawn(report: impl Fn(EntryId, Report) -> bool + Send + 'static) -> io::Result<Self> {
        let client = Lrclib::new(USER_AGENT);
        Self::spawn_with(move |song| client.get(song), report)
    }

    fn spawn_with(
        fetch: impl Fn(&Song) -> Answer + Send + 'static,
        report: impl Fn(EntryId, Report) -> bool + Send + 'static,
    ) -> io::Result<Self> {
        let (jobs, queue) = mpsc::channel::<(EntryId, Song, bool)>();
        let allowed = Arc::new(AtomicBool::new(true));
        let card = Arc::new(AtomicBool::new(true));
        let switch = Arc::clone(&allowed);
        let card_switch = Arc::clone(&card);
        thread::Builder::new()
            .name("banana-lrclib".into())
            .spawn(move || {
                let mut cache = Cache::default();
                let mut blocked_until = Instant::now();
                while let Ok(mut job) = queue.recv() {
                    while let Ok(newer) = queue.try_recv() {
                        job = newer;
                    }
                    // A job queued before the switch was turned off is not sent.
                    if !switch.load(Ordering::SeqCst) {
                        continue;
                    }
                    let (entry, song, for_card) = job;
                    // Nor is one only the Discord card wanted, once the card shows no lyrics.
                    if for_card && !card_switch.load(Ordering::SeqCst) {
                        if !report(entry, None) {
                            break;
                        }
                        continue;
                    }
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
                        thread::sleep(SPACING);
                        outcome
                    };
                    if !report(entry, Some(outcome)) {
                        break;
                    }
                }
            })?;
        Ok(Self {
            jobs,
            allowed,
            card,
        })
    }

    /// Follows the listener's switch.
    pub fn allow(&self, on: bool) {
        self.allowed.store(on, Ordering::SeqCst);
    }

    /// Follows whether the Discord card shows lyrics.
    pub fn allow_card(&self, on: bool) {
        self.card.store(on, Ordering::SeqCst);
    }

    /// `for_card`: nothing on screen asked, only the Discord card.
    pub fn find(&self, entry: EntryId, song: Song, for_card: bool) {
        let _ = self.jobs.send((entry, song, for_card));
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

    fn worker(answer: Answer) -> (OnlineLyrics, mpsc::Receiver<Report>, Arc<AtomicUsize>) {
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

    fn next(rx: &mpsc::Receiver<Report>) -> Outcome {
        report(rx).expect("a job that was sent")
    }

    fn report(rx: &mpsc::Receiver<Report>) -> Report {
        rx.recv_timeout(Duration::from_secs(10)).expect("an answer")
    }

    #[test]
    fn not_found_is_remembered_and_a_failure_is_not() {
        let (lyrics, answers, asked) = worker(Answer::Missing);
        for _ in 0..2 {
            lyrics.find(entry(), song("one"), false);
            assert_eq!(next(&answers), Ok(None));
        }
        assert_eq!(asked.load(Ordering::SeqCst), 1);

        let (lyrics, answers, asked) = worker(Answer::Failed);
        for _ in 0..2 {
            lyrics.find(entry(), song("one"), false);
            assert_eq!(next(&answers), Err(()));
        }
        assert_eq!(asked.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn nothing_is_sent_while_the_server_asked_for_a_pause() {
        let (lyrics, answers, asked) = worker(Answer::Wait(Duration::from_secs(60)));
        lyrics.find(entry(), song("one"), false);
        assert_eq!(next(&answers), Err(()));
        lyrics.find(entry(), song("two"), false);
        assert_eq!(next(&answers), Err(()));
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
        lyrics.find(entry(), song("one"), false);
        assert_eq!(
            starts.recv_timeout(Duration::from_secs(10)).as_deref(),
            Ok("one")
        );
        lyrics.find(entry(), song("two"), false);
        lyrics.allow(false);
        release.send(()).expect("the worker");
        assert_eq!(next(&answers), Ok(None));
        assert!(starts.recv_timeout(Duration::from_secs(2)).is_err());
    }

    #[test]
    fn a_queued_job_only_the_card_wanted_is_not_sent_once_the_card_stops() {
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
        lyrics.find(entry(), song("one"), false);
        assert_eq!(
            starts.recv_timeout(Duration::from_secs(10)).as_deref(),
            Ok("one")
        );
        lyrics.find(entry(), song("two"), true);
        lyrics.allow_card(false);
        release.send(()).expect("the worker");
        assert_eq!(next(&answers), Ok(None));
        assert_eq!(report(&answers), None, "the skipped job is reported");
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
