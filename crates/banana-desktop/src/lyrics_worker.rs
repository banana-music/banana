//! Reads a song's lyrics on a thread of its own, so a slow disk never holds up the core thread. Only the newest
//! request matters: the ones that pile up behind a read are dropped.

use banana_core::{
    ids::EntryId,
    lyrics::{Lyrics, SongNames},
};
use std::{
    io,
    panic::{self, AssertUnwindSafe},
    path::PathBuf,
    sync::mpsc,
    thread,
};

pub struct LyricsWorker {
    jobs: mpsc::Sender<(EntryId, PathBuf)>,
}

impl LyricsWorker {
    /// `report` runs on the worker thread. It returns false when nobody listens any more, which ends the worker.
    /// Dropping the worker ends it too.
    pub fn spawn(
        report: impl Fn(EntryId, Option<Lyrics>, Option<SongNames>) -> bool + Send + 'static,
    ) -> io::Result<Self> {
        let (jobs, queue) = mpsc::channel::<(EntryId, PathBuf)>();
        thread::Builder::new()
            .name("banana-lyrics".into())
            .spawn(move || {
                while let Ok(mut job) = queue.recv() {
                    while let Ok(newer) = queue.try_recv() {
                        job = newer;
                    }
                    let (entry, path) = job;
                    let lyrics = panic::catch_unwind(AssertUnwindSafe(|| {
                        banana_library::read_lyrics(&path)
                    }))
                    .unwrap_or_default();
                    // Only a song with none of its own may be looked up online, so only then are its names read.
                    let names = lyrics
                        .is_none()
                        .then(|| banana_library::read_names(&path))
                        .flatten();
                    if !report(entry, lyrics, names) {
                        break;
                    }
                }
            })?;
        Ok(Self { jobs })
    }

    pub fn read(&self, entry: EntryId, path: PathBuf) {
        let _ = self.jobs.send((entry, path));
    }
}
