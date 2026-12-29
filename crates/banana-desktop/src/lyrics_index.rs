//! Finds local songs by a line of their lyrics, on a thread of its own. Nothing is read until the first such search,
//! so start, scanning and ordinary typing do no extra work. The words are kept in memory only.

use crate::library_worker::Indexes;
use banana_ipc::LyricsMatch;
use banana_library::{LyricStamp, LyricWords, PathIndex, fold_words, lyric_stamp, lyrics_in_cloud};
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
    /// Ids whose lyrics are only in the cloud. Reading them would download the songs, so each search only looks whether
    /// they are here by now.
    away: Vec<String>,
}

impl Read {
    /// Takes up a new scan: songs that left are forgotten, and every song is looked at again.
    fn follow(&mut self, table: Arc<PathIndex>) {
        if self.table.as_ref().is_some_and(|t| Arc::ptr_eq(t, &table)) {
            self.pending.append(&mut self.away);
            return;
        }
        let present: std::collections::HashSet<&str> = table.iter().map(|(id, _)| id).collect();
        self.songs.retain(|id, _| present.contains(id.as_str()));
        self.pending = table.iter().map(|(id, _)| id.to_owned()).collect();
        // Taken from the end, so this reads in id order.
        self.pending.reverse();
        self.away.clear();
        self.table = Some(table);
    }

    fn read_next(&mut self, in_cloud: impl Fn(&Path) -> bool) {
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
        if in_cloud(&path) {
            // What an earlier read found stays.
            self.away.push(id);
            return;
        }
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
        read.read_next(lyrics_in_cloud);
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

#[cfg(test)]
mod tests {
    use super::*;
    use banana_library::{ScanCache, scan};
    use std::{fs, sync::atomic::AtomicBool};

    #[test]
    fn songs_only_in_the_cloud_are_passed_over_and_read_once_they_are_here() {
        let folder =
            std::env::temp_dir().join(format!("banana-lyrics-index-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let music = folder.join("music");
        fs::create_dir_all(&music).unwrap();
        for name in ["away", "here"] {
            let mut wav = b"RIFF\x2c\x01\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
            wav.extend_from_slice(b"\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x08\x01\0\0");
            wav.resize(308, 0);
            fs::write(music.join(name).with_extension("wav"), wav).unwrap();
            fs::write(music.join(name).with_extension("lrc"), "Under the sea").unwrap();
        }
        let library = |cancel: &AtomicBool| {
            let (roots, art) = ([music.clone()], folder.join("art"));
            Arc::new(scan(&roots, &ScanCache::default(), &art, cancel, |_| {}).paths)
        };
        let table = library(&AtomicBool::new(false));
        assert_eq!(table.len(), 2);
        let mut read = Read::default();
        // One search: how many songs it finds.
        let mut search = |table: &Arc<PathIndex>, away: bool| {
            read.follow(Arc::clone(table));
            while !read.pending.is_empty() {
                read.read_next(|path| away && path.ends_with("away.wav"));
            }
            read.matches("the sea").len()
        };
        assert_eq!(search(&table, true), 1);
        assert_eq!(search(&table, true), 1);
        // Downloaded in the Finder, with the same size and date and no new scan.
        assert_eq!(search(&table, false), 2);
        // Sent away again, what was read stays, also after a new scan.
        assert_eq!(search(&library(&AtomicBool::new(false)), true), 2);
        let _ = fs::remove_dir_all(&folder);
    }
}
