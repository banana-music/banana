//! Finds local songs by a line of their lyrics, on a thread of its own. Nothing is read until the first such search,
//! so start, scanning and ordinary typing do no extra work. The words are kept in memory only.

use crate::library_worker::Indexes;
use banana_ipc::LyricsMatch;
use banana_library::{LyricStamp, LyricWords, PathIndex, fold_words, lyric_stamp};
use std::{
    collections::HashMap,
    io,
    panic::{self, AssertUnwindSafe},
    path::Path,
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

/// The most songs one answer names.
const MAX_MATCHES: usize = 30;
/// While lyrics are still being read, how often the songs found so far are sent.
const PROGRESS_EVERY: Duration = Duration::from_millis(500);

pub struct LyricsIndex {
    searches: mpsc::Sender<(u32, String)>,
}

impl LyricsIndex {
    /// `report` runs on the index thread with the message id of the search, the songs found and whether every song
    /// has been read. It returns false when nobody listens any more, which ends the thread.
    pub fn spawn(
        indexes: Arc<Indexes>,
        report: impl Fn(u32, Vec<LyricsMatch>, bool) -> bool + Send + 'static,
    ) -> io::Result<Self> {
        let (searches, queue) = mpsc::channel();
        thread::Builder::new()
            .name("banana-lyrics-search".into())
            .spawn(move || run(&indexes, &queue, &report))?;
        Ok(Self { searches })
    }

    pub fn search(&self, query_id: u32, query: String) {
        let _ = self.searches.send((query_id, query));
    }
}

#[derive(Default)]
struct Read {
    songs: HashMap<String, (LyricStamp, LyricWords)>,
    table: Option<Arc<PathIndex>>,
    /// Ids still to look at since the library last changed.
    pending: Vec<String>,
}

impl Read {
    /// Takes up a new scan: songs that left are forgotten, and every song is looked at again.
    fn follow(&mut self, table: Arc<PathIndex>) {
        if self.table.as_ref().is_some_and(|t| Arc::ptr_eq(t, &table)) {
            return;
        }
        let present: std::collections::HashSet<&str> = table.iter().map(|(id, _)| id).collect();
        self.songs.retain(|id, _| present.contains(id.as_str()));
        self.pending = table.iter().map(|(id, _)| id.to_owned()).collect();
        // Taken from the end, so this reads in id order.
        self.pending.reverse();
        self.table = Some(table);
    }

    fn read_next(&mut self) {
        let Some(id) = self.pending.pop() else {
            return;
        };
        let path = self
            .table
            .as_ref()
            .and_then(|table| table.path(&id).map(Path::to_path_buf));
        let Some(path) = path else {
            return;
        };
        let stamp = lyric_stamp(&path);
        if self.songs.get(&id).is_some_and(|(old, _)| *old == stamp) {
            return;
        }
        let words =
            panic::catch_unwind(AssertUnwindSafe(|| LyricWords::read(&path))).unwrap_or_default();
        self.songs.insert(id, (stamp, words));
    }

    fn matches(&self, phrase: &str) -> Vec<LyricsMatch> {
        let mut found: Vec<_> = self
            .songs
            .iter()
            .filter_map(|(id, (_, words))| {
                words.line_with(phrase).map(|line| LyricsMatch {
                    id: id.clone(),
                    line: line.to_owned(),
                })
            })
            .collect();
        found.sort_unstable_by(|a, b| a.id.cmp(&b.id));
        found.truncate(MAX_MATCHES);
        found
    }
}

fn run(
    indexes: &Indexes,
    queue: &mpsc::Receiver<(u32, String)>,
    report: &dyn Fn(u32, Vec<LyricsMatch>, bool) -> bool,
) {
    let mut read = Read::default();
    // The newest search: its id, its folded text, what was last sent for it and when.
    let mut asked: Option<(u32, String, usize, Instant)> = None;
    loop {
        let mut next = if read.pending.is_empty() {
            match queue.recv() {
                Ok(search) => Some(search),
                Err(_) => return,
            }
        } else {
            match queue.try_recv() {
                Ok(search) => Some(search),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => return,
            }
        };
        // Only the newest of the searches that piled up matters.
        while let Ok(newer) = queue.try_recv() {
            next = Some(newer);
        }
        if let Some((id, query)) = next {
            read.follow(indexes.paths());
            let phrase = fold_words(&query);
            let found = read.matches(&phrase);
            let sent = found.len();
            if !report(id, found, read.pending.is_empty()) {
                return;
            }
            asked = Some((id, phrase, sent, Instant::now()));
            continue;
        }
        read.read_next();
        let Some((id, phrase, sent, at)) = &mut asked else {
            continue;
        };
        let done = read.pending.is_empty();
        if done || at.elapsed() >= PROGRESS_EVERY {
            let found = read.matches(phrase);
            *at = Instant::now();
            if done || found.len() != *sent {
                *sent = found.len();
                if !report(*id, found, done) {
                    return;
                }
            }
        }
    }
}
