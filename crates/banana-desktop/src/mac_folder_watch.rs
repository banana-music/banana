//! A recursive, non-blocking watch on one folder on macOS: FSEvents, reached through the `notify` crate.
//!
//! It stands in for `banana_win32::directory_changes` with the same calls, so `folder_watch.rs` is the same on both
//! systems. macOS calls back on a thread of `notify`, which sleeps while nothing changes. The callback only notes what
//! changed, and `poll` takes the notes.

use notify::{
    Config, Event, EventKind, FsEventWatcher, RecursiveMode, Watcher,
    event::{CreateKind, MetadataKind, ModifyKind, RemoveKind},
};
use std::{
    collections::BTreeMap,
    fmt, fs, io, mem,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

/// macOS gathers changes for this long before it calls again, so a big copy or a download wakes Banana twice a second at most.
const LATENCY: Duration = Duration::from_millis(500);
/// More paths than this in one batch say no more than "read the folder again".
const MOST_PATHS: usize = 4096;

/// The next batch, or a request to enumerate again after a notification gap.
#[derive(Debug)]
pub(crate) enum Changes {
    /// Each changed path, and whether only a file can have changed there: no folder was added, removed or renamed.
    Paths(Vec<(PathBuf, bool)>),
    /// Too much changed to name: the folder has to be read again.
    Lost,
}

/// What the callback noted since the last poll.
#[derive(Default)]
struct Seen {
    paths: BTreeMap<PathBuf, bool>,
    lost: bool,
    /// The folder itself was moved, deleted or unmounted.
    gone: bool,
}

impl Seen {
    fn note(&mut self, event: Event) {
        self.gone |= event.info() == Some("root changed");
        let only_file = match event.kind {
            // These come with a file, so what had this name was not a folder.
            EventKind::Create(CreateKind::File)
            | EventKind::Remove(RemoveKind::File)
            | EventKind::Modify(ModifyKind::Data(_)) => true,
            // Tags, colors and other notes that programs keep beside a file say nothing about the music.
            EventKind::Modify(ModifyKind::Metadata(
                MetadataKind::Extended | MetadataKind::Other,
            )) => {
                return;
            }
            // The rest can be about a folder: one that came, went or was renamed, one that may be read from now on, a disk
            // inside this folder, or the folder to read again after macOS dropped notifications.
            _ => false,
        };
        for path in event.paths {
            if self.paths.len() >= MOST_PATHS {
                self.lost = true;
                self.paths.clear();
            }
            if !self.lost {
                *self.paths.entry(path).or_insert(true) &= only_file;
            }
        }
    }
}

/// A running FSEvents stream. Dropping it ends the stream and its thread.
pub(crate) struct DirectoryWatch {
    id: FolderId,
    seen: Arc<Mutex<Seen>>,
    _stream: FsEventWatcher,
}

/// Which folder this is: the volume and the folder's number on it.
type FolderId = (u64, u64);

impl fmt::Debug for DirectoryWatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DirectoryWatch").finish_non_exhaustive()
    }
}

fn folder_id(path: &Path) -> io::Result<FolderId> {
    let metadata = fs::metadata(path)?;
    Ok((metadata.dev(), metadata.ino()))
}

fn lock(seen: &Mutex<Seen>) -> MutexGuard<'_, Seen> {
    seen.lock().unwrap_or_else(PoisonError::into_inner)
}

impl DirectoryWatch {
    /// Starts watching `root`, a path without links. The folder stays deletable and its disk can be ejected.
    pub(crate) fn open(root: PathBuf) -> io::Result<Self> {
        // FSEvents takes a folder that macOS keeps closed to Banana and then says nothing about it. Reading it tells.
        fs::read_dir(&root)?;
        let id = folder_id(&root)?;
        let seen = Arc::new(Mutex::new(Seen::default()));
        let notes = Arc::clone(&seen);
        let mut stream = FsEventWatcher::new(
            move |event: notify::Result<Event>| {
                let mut seen = lock(&notes);
                match event {
                    Ok(event) => seen.note(event),
                    Err(_) => seen.lost = true,
                }
            },
            Config::default().with_fsevent_latency(LATENCY),
        )
        .map_err(io::Error::other)?;
        stream
            .watch(&root, RecursiveMode::Recursive)
            .map_err(io::Error::other)?;
        Ok(Self {
            id,
            seen,
            _stream: stream,
        })
    }

    /// Is `path` still the folder this watch follows? A folder renamed away and replaced by another one at the same path
    /// is not.
    pub(crate) fn is_same_folder_as(&self, path: &Path) -> bool {
        folder_id(path).is_ok_and(|id| id == self.id)
    }

    /// What changed since the last call, if anything did. Never waits. An error says that the folder went away.
    pub(crate) fn poll(&mut self) -> io::Result<Option<Changes>> {
        let seen = mem::take(&mut *lock(&self.seen));
        if seen.gone {
            return Err(io::ErrorKind::NotFound.into());
        }
        if seen.lost {
            return Ok(Some(Changes::Lost));
        }
        Ok((!seen.paths.is_empty()).then(|| Changes::Paths(seen.paths.into_iter().collect())))
    }
}

#[cfg(test)]
#[path = "mac_folder_watch_tests.rs"]
mod tests;
