//! Watches the saved library folders so a change on disk can start a scan without Rescan now.
//!
//! The watching runs on its own thread, so a drive or share that stops answering can never stall the core thread.
//! The thread only raises a flag after the folders have been quiet; the core thread reads the flag on its tick and
//! starts the scan through the usual scan path. A lost notification (overflow, or a folder that went away and came
//! back) raises the same flag: a scan reads the whole tree again and only re-reads the files that changed.

#[cfg(target_os = "macos")]
use crate::mac_folder_watch::{Changes, DirectoryWatch};
#[cfg(windows)]
use banana_win32::directory_changes::{Changes, DirectoryWatch};
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

/// How often the thread checks for events and new folder lists.
const POLL_INTERVAL: Duration = Duration::from_millis(100);
/// How often a folder that is not watched is tried again, and how often a watched one is checked to still exist.
const RETRY_INTERVAL: Duration = Duration::from_secs(2);
/// A scan waits until this long has passed without a change, so copying an album causes one scan.
const QUIET_PERIOD: Duration = Duration::from_secs(2);
/// A steady stream of changes still starts a scan after this long.
const MAX_WAIT: Duration = Duration::from_secs(15);

/// When changes were first and last seen in the batch that has not started a scan yet.
#[derive(Default)]
pub(crate) struct ChangeWindow(Option<(Instant, Instant)>);

impl ChangeWindow {
    pub(crate) fn note(&mut self, now: Instant) {
        let first = self.0.map_or(now, |(first, _)| first);
        self.0 = Some((first, now));
    }

    /// True once, when the batch is quiet or has waited long enough.
    pub(crate) fn take_ready(&mut self, now: Instant) -> bool {
        let Some((first, last)) = self.0 else {
            return false;
        };
        if now.duration_since(last) < QUIET_PERIOD && now.duration_since(first) < MAX_WAIT {
            return false;
        }
        self.0 = None;
        true
    }
}

struct Slot {
    watch: Option<DirectoryWatch>,
    /// The folder was not watched for a while (or never yet), so files may have changed unseen.
    catch_up: bool,
}

/// The watches on every saved folder, driven by `poll`. Used on the watcher thread.
pub(crate) struct FolderWatch {
    roots: BTreeMap<PathBuf, Slot>,
    /// Banana's own data folder: its cache and artwork files are written during a scan and are not music.
    excluded: PathBuf,
    retry_at: Instant,
    changes: ChangeWindow,
}

impl FolderWatch {
    pub(crate) fn new(roots: &[String], excluded: &Path, now: Instant) -> Self {
        let mut watch = Self {
            roots: BTreeMap::new(),
            excluded: excluded
                .canonicalize()
                .unwrap_or_else(|_| excluded.to_path_buf()),
            retry_at: now,
            changes: ChangeWindow::default(),
        };
        watch.set_roots(roots, now);
        // The first look at a folder follows a scan that may have started before the watch did.
        for slot in watch.roots.values_mut() {
            slot.catch_up = true;
        }
        watch
    }

    /// Follows the saved list: watches added folders, stops watching removed ones. The caller scans for this change.
    pub(crate) fn set_roots(&mut self, roots: &[String], now: Instant) {
        self.roots
            .retain(|path, _| roots.iter().any(|root| path == Path::new(root)));
        for root in roots {
            self.roots.entry(PathBuf::from(root)).or_insert(Slot {
                watch: None,
                catch_up: false,
            });
        }
        self.retry_at = now;
    }

    pub(crate) fn poll(&mut self, now: Instant) {
        let retry = now >= self.retry_at;
        if retry {
            self.retry_at = now + RETRY_INTERVAL;
        }
        for (root, slot) in &mut self.roots {
            let Some(directory) = slot.watch.as_mut() else {
                if retry {
                    if let Some(directory) = open(root, &self.excluded) {
                        slot.watch = Some(directory);
                        if slot.catch_up {
                            self.changes.note(now);
                        }
                        slot.catch_up = false;
                    } else {
                        // Whatever changes while the folder cannot be watched is only found by a scan once it opens.
                        slot.catch_up = true;
                    }
                }
                continue;
            };
            // An unplugged drive may not fail the pending read, and a folder swapped for another one at the same path
            // keeps the old one watched, so on the retry beat the folder at the path must still be the one that is watched.
            let polled = if retry && !directory.is_same_folder_as(root) {
                Err(io::ErrorKind::NotFound.into())
            } else {
                directory.poll()
            };
            match polled {
                Ok(Some(Changes::Paths(paths))) => {
                    if paths.iter().any(|(path, written)| {
                        !inside(path, &self.excluded) && matters(path, *written)
                    }) {
                        self.changes.note(now);
                    }
                }
                Ok(Some(Changes::Lost)) => self.changes.note(now),
                Ok(None) => {}
                Err(_) => {
                    // The folder went away: stop watching it, scan what is left, look again later.
                    slot.watch = None;
                    slot.catch_up = true;
                    self.changes.note(now);
                }
            }
        }
    }

    /// True once when changes were seen and have settled.
    pub(crate) fn take_ready(&mut self, now: Instant) -> bool {
        self.changes.take_ready(now)
    }
}

/// Can this change alter the library? Music files, covers and lyrics files can, and so can a folder that came, went or
/// was renamed. Other files cannot, or a folder of downloads would be scanned without end.
fn matters(path: &Path, written: bool) -> bool {
    if banana_library::is_library_file(path) {
        return true;
    }
    // A write to a folder only says that something inside it changed, which is reported by itself.
    if written {
        return false;
    }
    match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata.is_dir(),
        // What is gone cannot be asked, and a folder can have a name like "Dr.Dre". So only the files that programs
        // make and delete all the time, such as half downloads, lock and temporary files, are left out.
        Err(_) => !passing(path),
    }
}

/// Endings of files that come and go by themselves while a program works.
const PASSING: [&str; 15] = [
    "tmp",
    "temp",
    "part",
    "partial",
    "crdownload",
    "download",
    "opdownload",
    "!ut",
    "!qb",
    "aria2",
    "bak",
    "swp",
    "lock",
    "log",
    "db",
];

/// A temporary or hidden file's name, which no folder of music has.
fn passing(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    name.starts_with(['~', '.'])
        || path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| PASSING.iter().any(|one| ext.eq_ignore_ascii_case(one)))
}

fn open(root: &Path, excluded: &Path) -> Option<DirectoryWatch> {
    let path = root.canonicalize().ok()?;
    // A folder inside Banana's data folder is not a library folder.
    if inside(&path, excluded) {
        return None;
    }
    DirectoryWatch::open(path).ok()
}

/// Is `path` the folder `parent` or inside it? Windows paths ignore case.
fn inside(path: &Path, parent: &Path) -> bool {
    let mut path = path.components();
    parent.components().all(|part| {
        path.next().is_some_and(|item| {
            item.as_os_str()
                .as_encoded_bytes()
                .eq_ignore_ascii_case(part.as_os_str().as_encoded_bytes())
        })
    })
}

/// Watching with its own thread. Dropping it ends the thread, which closes every watch.
pub(crate) struct FolderWatcher {
    roots: Option<mpsc::Sender<Vec<String>>>,
    changed: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl FolderWatcher {
    pub(crate) fn start(roots: &[String], excluded: &Path) -> io::Result<Self> {
        let (tx, rx) = mpsc::channel::<Vec<String>>();
        let changed = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&changed);
        let roots = roots.to_vec();
        let excluded = excluded.to_path_buf();
        let thread = thread::Builder::new()
            .name("banana-watch".into())
            .spawn(move || {
                let mut watch = FolderWatch::new(&roots, &excluded, Instant::now());
                loop {
                    match rx.recv_timeout(POLL_INTERVAL) {
                        Ok(roots) => watch.set_roots(&roots, Instant::now()),
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                    let now = Instant::now();
                    watch.poll(now);
                    if watch.take_ready(now) {
                        flag.store(true, Ordering::Release);
                    }
                }
            })?;
        Ok(Self {
            roots: Some(tx),
            changed,
            thread: Some(thread),
        })
    }

    pub(crate) fn set_roots(&self, roots: &[String]) {
        if let Some(tx) = &self.roots {
            let _ = tx.send(roots.to_vec());
        }
    }

    /// True once per batch of settled changes.
    pub(crate) fn take_changed(&self) -> bool {
        self.changed.swap(false, Ordering::AcqRel)
    }

    /// Ends the thread and hands back its handle so a test can wait for it.
    #[cfg(test)]
    pub(crate) fn stop(mut self) -> thread::JoinHandle<()> {
        self.roots = None;
        self.thread.take().expect("the thread runs until stopped")
    }
}

impl Drop for FolderWatcher {
    /// The thread ends on its own within one poll. Dropping does not wait for it: a share that has stopped answering
    /// can hold the thread in a file call, and neither switching the setting off nor quitting may wait on that.
    fn drop(&mut self) {
        self.roots = None;
        drop(self.thread.take());
    }
}
