//! What the listener made in Banana (likes, playlists, play counts, page settings), kept in `listener.json`.
//!
//! The page owns the document and sends it whole. This module checks it, writes it atomically and keeps a second good
//! copy, so a damaged file never costs more than the changes since that copy.

use crate::{FileBackend, PrefsBackend};
use serde_json::{Map, Value};
use std::{
    fs, io,
    path::Path,
    thread,
    time::{Duration, Instant},
};

/// Largest document on disk. A like or a play count is about 40 bytes, so this holds well over 100,000 of them.
pub const MAX_LISTENER_BYTES: usize = 8 * 1024 * 1024;
const VERSION: u64 = 1;
const FILE: &str = "listener.json";
const BACKUP_FILE: &str = "listener.backup.json";
/// While Banana runs, the backup is replaced by the last saved document at most this often.
const BACKUP_INTERVAL: Duration = Duration::from_secs(10 * 60);
const READ_RETRIES: u32 = 5;
const READ_PAUSE: Duration = Duration::from_millis(100);

/// The only top-level names that reach the disk. Anything else the page sends is left out, so account rows, tokens or
/// a provider's library cannot end up in the file by accident. `tests/ui/listenerData.test.mjs` pairs this list with
/// the names the page writes.
pub const LISTENER_KEYS: &[&str] = &[
    "settings",
    "library",
    "likes",
    "appleLikes",
    "scLikes",
    "follows",
    "blocked",
    "recent",
    // Recently played from every source (ui/js/logic/recentSongs.js). The page writes it only while that is switched on.
    "recentSongs",
    "plays",
    "songPlays",
    "plPlayed",
    "playlists",
    "plSort",
    "plOrder",
    "plFolders",
    "plService",
    "plGroup",
    "listSort",
    "plCollapsed",
    "coverInSidebar",
    "npLyrics",
    "likedAppleList",
    "appleUsed",
    "miniOnTop",
    "sidebarWidth",
    "panelWidth",
];

/// How the last run's document came back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListenerStart {
    /// Nothing was saved yet.
    Fresh,
    Loaded,
    /// The file was damaged or missing; the backup took its place.
    Recovered,
    /// Neither copy could be read as a document. Both were set aside.
    Lost,
    /// Windows did not let Banana read or move the file. Nothing is written in this run.
    Blocked,
    /// A newer Banana wrote the file. Nothing is written in this run.
    Newer,
}

/// Why a document was not written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListenerSaveError {
    TooLarge,
    /// Not a JSON object.
    Invalid,
    /// This run must leave the file alone ([`ListenerStart::Blocked`] or [`ListenerStart::Newer`]).
    Off,
    /// The disk refused the write. The file still holds the previous document.
    Disk,
}

enum Found {
    Missing,
    Good(Vec<u8>, Map<String, Value>),
    Damaged,
    Newer,
    Unreadable,
}

fn find(backend: &FileBackend) -> Found {
    // A virus scanner or a backup tool can hold the file for a moment.
    let mut read = backend.read();
    for _ in 0..READ_RETRIES {
        if read.is_ok() {
            break;
        }
        thread::sleep(READ_PAUSE);
        read = backend.read();
    }
    let bytes = match read {
        Ok(None) => return Found::Missing,
        Ok(Some(bytes)) => bytes,
        Err(_) => return Found::Unreadable,
    };
    if bytes.len() > MAX_LISTENER_BYTES {
        return Found::Damaged;
    }
    let Ok(Value::Object(mut document)) = serde_json::from_slice(&bytes) else {
        return Found::Damaged;
    };
    match document.get("version").and_then(Value::as_u64) {
        Some(VERSION) => {}
        Some(version) if version > VERSION => return Found::Newer,
        _ => return Found::Damaged,
    }
    match document.remove("data") {
        Some(Value::Object(data)) => Found::Good(bytes, data),
        _ => Found::Damaged,
    }
}

/// Moves a damaged file out of the way as `<name>.damaged`, for anyone who wants to look at it.
fn set_aside(backend: &FileBackend) -> io::Result<()> {
    let mut name = backend.path().file_name().unwrap_or_default().to_owned();
    name.push(".damaged");
    fs::rename(backend.path(), backend.path().with_file_name(name))
}

/// Checks a document from the page and keeps the known names only.
fn checked(text: &str) -> Result<Map<String, Value>, ListenerSaveError> {
    if text.len() > MAX_LISTENER_BYTES {
        return Err(ListenerSaveError::TooLarge);
    }
    let Ok(Value::Object(mut data)) = serde_json::from_str(text) else {
        return Err(ListenerSaveError::Invalid);
    };
    data.retain(|key, _| LISTENER_KEYS.contains(&key.as_str()));
    Ok(data)
}

/// `listener.json` and its backup.
#[derive(Debug)]
pub struct ListenerFile {
    main: FileBackend,
    backup: FileBackend,
    /// The bytes of the last good document, as loaded or written.
    current: Option<Vec<u8>>,
    /// When the backup was last known to hold `current` or an older good document.
    backed_up: Option<Instant>,
    off: bool,
}

/// A document from the page that passed every check and is ready to write.
#[derive(Debug, PartialEq, Eq)]
pub struct ListenerDocument {
    bytes: Vec<u8>,
    /// The page's own part, as JSON text.
    pub data: String,
}

impl ListenerFile {
    /// Reads the last run's document. The returned text is a JSON object with the known names only.
    pub fn open(data_dir: &Path) -> (Self, ListenerStart, Option<String>) {
        let mut file = Self {
            main: FileBackend::with_max_bytes(data_dir.join(FILE), MAX_LISTENER_BYTES),
            backup: FileBackend::with_max_bytes(data_dir.join(BACKUP_FILE), MAX_LISTENER_BYTES),
            current: None,
            backed_up: None,
            off: false,
        };
        let (start, data) = file.load();
        file.off = matches!(start, ListenerStart::Blocked | ListenerStart::Newer);
        let text = data.map(|mut data| {
            data.retain(|key, _| LISTENER_KEYS.contains(&key.as_str()));
            Value::Object(data).to_string()
        });
        (file, start, text)
    }

    fn load(&mut self) -> (ListenerStart, Option<Map<String, Value>>) {
        let main = find(&self.main);
        let damaged = matches!(main, Found::Damaged);
        match main {
            Found::Good(bytes, data) => {
                // The run starts with two good copies. The window waits for this, so a backup that holds the document
                // already is not written again. A failed copy only means the older backup stays.
                let kept = matches!(self.backup.read(), Ok(Some(copy)) if copy == bytes);
                if kept || self.backup.write_atomic(&bytes).is_ok() {
                    self.backed_up = Some(Instant::now());
                }
                self.current = Some(bytes);
                return (ListenerStart::Loaded, Some(data));
            }
            Found::Newer => return (ListenerStart::Newer, None),
            Found::Unreadable => {
                // The file may be fine and only locked. Show the backup, and write nothing over the real one.
                let shown = match find(&self.backup) {
                    Found::Good(_, data) => Some(data),
                    _ => None,
                };
                return (ListenerStart::Blocked, shown);
            }
            Found::Damaged if set_aside(&self.main).is_err() => {
                return (ListenerStart::Blocked, None);
            }
            Found::Damaged | Found::Missing => {}
        }
        match find(&self.backup) {
            Found::Good(bytes, data) => {
                // Two good copies again, and the next start has nothing to report. If this fails, the next save tries.
                let _ = self.main.write_atomic(&bytes);
                self.backed_up = Some(Instant::now());
                self.current = Some(bytes);
                (ListenerStart::Recovered, Some(data))
            }
            Found::Missing if damaged => (ListenerStart::Lost, None),
            Found::Missing => (ListenerStart::Fresh, None),
            Found::Damaged if set_aside(&self.backup).is_ok() => (ListenerStart::Lost, None),
            Found::Newer => (ListenerStart::Newer, None),
            Found::Damaged | Found::Unreadable => (ListenerStart::Blocked, None),
        }
    }

    /// Checks a document from the page without writing it.
    pub fn prepare(&self, text: &str) -> Result<ListenerDocument, ListenerSaveError> {
        if self.off {
            return Err(ListenerSaveError::Off);
        }
        let data = Value::Object(checked(text)?).to_string();
        let bytes = format!(r#"{{"version":{VERSION},"data":{data}}}"#).into_bytes();
        if bytes.len() > MAX_LISTENER_BYTES {
            return Err(ListenerSaveError::TooLarge);
        }
        Ok(ListenerDocument { bytes, data })
    }

    /// Writes a prepared document. The one it replaces becomes the backup when the backup is old.
    pub fn write(
        &mut self,
        document: &ListenerDocument,
        now: Instant,
    ) -> Result<(), ListenerSaveError> {
        if self.off {
            return Err(ListenerSaveError::Off);
        }
        if self.current.as_ref() == Some(&document.bytes) && self.main.path().exists() {
            return Ok(());
        }
        let due = self
            .backed_up
            .is_none_or(|at| now.saturating_duration_since(at) >= BACKUP_INTERVAL);
        if let Some(current) = self.current.as_ref().filter(|_| due)
            && self.backup.write_atomic(current).is_ok()
        {
            self.backed_up = Some(now);
        }
        self.main
            .write_atomic(&document.bytes)
            .map_err(|_| ListenerSaveError::Disk)?;
        self.current = Some(document.bytes.clone());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("banana-listener-{}-{tag}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn write(&self, name: &str, bytes: &[u8]) {
            fs::write(self.0.join(name), bytes).unwrap();
        }

        fn read(&self, name: &str) -> Vec<u8> {
            fs::read(self.0.join(name)).unwrap()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn save(file: &mut ListenerFile, text: &str, now: Instant) -> Result<(), ListenerSaveError> {
        let document = file.prepare(text)?;
        file.write(&document, now)
    }

    fn likes(text: Option<String>) -> Value {
        serde_json::from_str::<Value>(&text.expect("a document"))
            .unwrap()
            .remove("likes")
    }

    trait Remove {
        fn remove(self, key: &str) -> Value;
    }

    impl Remove for Value {
        fn remove(mut self, key: &str) -> Value {
            self.as_object_mut().unwrap().remove(key).unwrap()
        }
    }

    #[test]
    fn a_saved_document_comes_back_and_unknown_names_do_not() {
        let dir = Scratch::new("round-trip");
        let (mut file, start, data) = ListenerFile::open(&dir.0);
        assert_eq!((start, data), (ListenerStart::Fresh, None));
        let sent = r#"{"likes":["l.1"],"settings":{"theme":"light"},"token":"no","soundCloudLibrary":[1]}"#;
        save(&mut file, sent, Instant::now()).unwrap();

        let (_, start, data) = ListenerFile::open(&dir.0);
        assert_eq!(start, ListenerStart::Loaded);
        assert_eq!(
            serde_json::from_str::<Value>(&data.unwrap()).unwrap(),
            serde_json::json!({"likes": ["l.1"], "settings": {"theme": "light"}})
        );
        let text = String::from_utf8(dir.read(FILE)).unwrap();
        assert!(!text.contains("token") && !text.contains("soundCloudLibrary"));
    }

    #[test]
    fn a_damaged_file_is_set_aside_and_the_last_good_copy_returns() {
        for (tag, bad) in [
            ("cut", br#"{"version":1,"data":{"likes":["#.to_vec()),
            ("empty", Vec::new()),
            ("no-version", br#"{"data":{}}"#.to_vec()),
            ("too-large", vec![b' '; MAX_LISTENER_BYTES + 1]),
        ] {
            let dir = Scratch::new(tag);
            let (mut file, ..) = ListenerFile::open(&dir.0);
            save(&mut file, r#"{"likes":["l.1"]}"#, Instant::now()).unwrap();
            // The next start makes the backup.
            drop(ListenerFile::open(&dir.0));
            dir.write(FILE, &bad);

            let (_, start, data) = ListenerFile::open(&dir.0);
            assert_eq!(start, ListenerStart::Recovered, "{tag}");
            assert_eq!(likes(data), serde_json::json!(["l.1"]), "{tag}");
            assert_eq!(dir.read("listener.json.damaged"), bad, "{tag}");
            // The real file is back at once, so the next start reports nothing, even without a change in between.
            assert_eq!(dir.read(FILE), dir.read(BACKUP_FILE), "{tag}");
            assert_eq!(ListenerFile::open(&dir.0).1, ListenerStart::Loaded, "{tag}");
        }
    }

    #[test]
    fn two_damaged_copies_are_both_kept_aside() {
        let dir = Scratch::new("both");
        dir.write(FILE, b"x");
        dir.write(BACKUP_FILE, b"y");
        let (_, start, data) = ListenerFile::open(&dir.0);
        assert_eq!((start, data), (ListenerStart::Lost, None));
        assert_eq!(dir.read("listener.json.damaged"), b"x");
        assert_eq!(dir.read("listener.backup.json.damaged"), b"y");
    }

    #[test]
    fn a_refused_document_leaves_the_good_file_alone() {
        let dir = Scratch::new("refused");
        let (mut file, ..) = ListenerFile::open(&dir.0);
        save(&mut file, r#"{"likes":["l.1"]}"#, Instant::now()).unwrap();
        let good = dir.read(FILE);
        let huge = format!(r#"{{"likes":["{}"]}}"#, "a".repeat(MAX_LISTENER_BYTES));
        for (text, error) in [
            ("[]", ListenerSaveError::Invalid),
            (r#"{"likes":"#, ListenerSaveError::Invalid),
            (huge.as_str(), ListenerSaveError::TooLarge),
        ] {
            assert_eq!(save(&mut file, text, Instant::now()), Err(error));
            assert_eq!(dir.read(FILE), good);
        }
    }

    #[test]
    fn a_newer_or_unreadable_file_is_never_written_over() {
        let dir = Scratch::new("newer");
        let newer = br#"{"version":2,"data":{"likes":[]}}"#;
        dir.write(FILE, newer);
        let (mut file, start, _) = ListenerFile::open(&dir.0);
        assert_eq!(start, ListenerStart::Newer);
        assert_eq!(
            save(&mut file, "{}", Instant::now()),
            Err(ListenerSaveError::Off)
        );
        assert_eq!(dir.read(FILE), newer);

        // A folder in the file's place cannot be read as a file.
        let dir = Scratch::new("unreadable");
        fs::create_dir(dir.0.join(FILE)).unwrap();
        let (mut file, start, _) = ListenerFile::open(&dir.0);
        assert_eq!(start, ListenerStart::Blocked);
        assert_eq!(
            save(&mut file, "{}", Instant::now()),
            Err(ListenerSaveError::Off)
        );
    }

    #[test]
    fn a_start_writes_the_backup_only_when_it_holds_something_else() {
        let dir = Scratch::new("same-backup");
        let backup = dir.0.join(BACKUP_FILE);
        let (mut file, ..) = ListenerFile::open(&dir.0);
        save(&mut file, r#"{"likes":["1"]}"#, Instant::now()).unwrap();
        drop(ListenerFile::open(&dir.0));
        assert_eq!(dir.read(BACKUP_FILE), dir.read(FILE));
        // A file that is written again loses this date.
        let old = std::time::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        let held = fs::File::options().write(true).open(&backup).unwrap();
        held.set_modified(old).unwrap();
        drop(held);
        let (mut file, ..) = ListenerFile::open(&dir.0);
        assert_eq!(fs::metadata(&backup).unwrap().modified().unwrap(), old);
        save(&mut file, r#"{"likes":["2"]}"#, Instant::now()).unwrap();
        assert_ne!(dir.read(BACKUP_FILE), dir.read(FILE));
        drop(ListenerFile::open(&dir.0));
        assert_eq!(dir.read(BACKUP_FILE), dir.read(FILE));
    }

    #[test]
    fn the_backup_follows_a_long_run_but_not_every_save() {
        let dir = Scratch::new("backup");
        let start = Instant::now();
        let (mut file, ..) = ListenerFile::open(&dir.0);
        save(&mut file, r#"{"likes":["1"]}"#, start).unwrap();
        save(&mut file, r#"{"likes":["2"]}"#, start).unwrap();
        let first = dir.read(BACKUP_FILE);
        assert!(String::from_utf8_lossy(&first).contains(r#"["1"]"#));
        save(&mut file, r#"{"likes":["3"]}"#, start).unwrap();
        assert_eq!(dir.read(BACKUP_FILE), first);
        save(&mut file, r#"{"likes":["4"]}"#, start + BACKUP_INTERVAL).unwrap();
        assert!(String::from_utf8_lossy(&dir.read(BACKUP_FILE)).contains(r#"["3"]"#));
    }
}
