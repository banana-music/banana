//! Keeps what the listener made in Banana across a restart (`listener.json`, see `banana_store::ListenerFile`).
//!
//! The window runs in private mode, so its web storage is gone after a quit. The page therefore sends its document here
//! after a change, and reads it back when it loads, as the module `js/saved.js`. That module is the only file under
//! `ui/` the window does not serve as it is on disk: the copy in the repository is the empty one for the browser preview.

use crate::config::{self, UiHeaders};
use banana_host::ListenerText;
use banana_ipc::{ListenerSave, Outbound};
use banana_store::{ListenerDocument, ListenerFile, ListenerSaveError, ListenerStart};
use std::{
    borrow::Cow,
    path::Path,
    sync::{Arc, Mutex, OnceLock, PoisonError},
    time::{Duration, Instant},
};

/// The module the page reads its saved document from.
pub const SAVED_URL: &str = "banana://localhost/js/saved.js";
/// The id the page gives its built-in Christmas theme (`ui/js/logic/christmas.js`).
const CHRISTMAS_THEME: &str = "banana:christmas";
/// The fastest the file is written, so a burst of changes is one write.
const WRITE_INTERVAL: Duration = Duration::from_secs(1);
/// How long a refused write waits before the next try.
const RETRY_INTERVAL: Duration = Duration::from_secs(5);

/// The saved document as the page's module, shared between the core thread and the window thread. It always holds the
/// newest document the page sent, so a web view that is built again after a crash starts where the last one was.
#[derive(Clone, Debug)]
pub struct SavedPage(Arc<Mutex<Arc<str>>>);

impl SavedPage {
    fn new(state: &str, data: Option<&str>) -> Self {
        Self(Arc::new(Mutex::new(module(state, data))))
    }

    fn set(&self, data: &str) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = module("loaded", Some(data));
    }

    /// The answer for `GET` [`SAVED_URL`]; `None` for every other request.
    pub fn serve(&self, method: &str, uri: &str) -> Option<(u16, UiHeaders, Cow<'static, [u8]>)> {
        if method != "GET" || uri != SAVED_URL {
            return None;
        }
        let text = Arc::clone(&self.0.lock().unwrap_or_else(PoisonError::into_inner));
        Some((
            200,
            config::JS_HEADERS,
            Cow::Owned(text.as_bytes().to_vec()),
        ))
    }
}

/// Whether the data folder held anything of an earlier run when this one started (`main.rs` looks, before it writes
/// anything). The page asks before it keeps more than an earlier version did (`ui/js/logic/recentSongs.js`). Not known
/// counts as an earlier run.
static EARLIER_RUN: OnceLock<bool> = OnceLock::new();

/// Says once, at the start, whether an earlier run left anything in the data folder.
pub fn note_earlier_run(earlier: bool) {
    let _ = EARLIER_RUN.set(earlier);
}

/// The document goes through `JSON.parse` as one string literal, so nothing in it can run as code.
fn module(state: &str, data: Option<&str>) -> Arc<str> {
    module_with(state, data, EARLIER_RUN.get().copied().unwrap_or(true))
}

fn module_with(state: &str, data: Option<&str>, earlier: bool) -> Arc<str> {
    let data = data.map_or_else(
        || "null".to_owned(),
        |data| format!("JSON.parse({})", serde_json::Value::from(data)),
    );
    format!("export const SAVED = {{state: \"{state}\", data: {data}, earlier: {earlier}}};\n")
        .into()
}

/// What an earlier run of Banana leaves in its data folder, any of which is there after the first start: the web view
/// profile, the log, the settings, the music folders and the listener's document.
pub fn earlier_run(app_dir: &Path, profile_existed: bool) -> bool {
    profile_existed
        || [
            config::PREFS_FILE,
            config::LIBRARY_FILE,
            "listener.json",
            "listener.backup.json",
            "logs",
        ]
        .iter()
        .any(|name| app_dir.join(name).exists())
}

/// The file, the page's copy and the document that still has to be written.
#[derive(Debug)]
pub struct ListenerData {
    file: ListenerFile,
    page: SavedPage,
    pending: Option<(u32, ListenerDocument)>,
    last_attempt: Option<Instant>,
    failing: bool,
    christmas: bool,
}

/// Whether the saved settings pick the Christmas theme.
fn picks_christmas(data: Option<&str>) -> bool {
    // A long document takes a while to read, so it is only read once more when it has the name in it.
    data.filter(|data| data.contains(CHRISTMAS_THEME))
        .and_then(|data| serde_json::from_str::<serde_json::Value>(data).ok())
        .is_some_and(|data| {
            data.pointer("/settings/themePack")
                .and_then(serde_json::Value::as_str)
                == Some(CHRISTMAS_THEME)
        })
}

impl ListenerData {
    pub fn open(data_dir: &Path) -> (Self, ListenerStart) {
        let (file, start, data) = ListenerFile::open(data_dir);
        let state = match start {
            ListenerStart::Fresh => "fresh",
            ListenerStart::Loaded => "loaded",
            ListenerStart::Recovered => "recovered",
            ListenerStart::Lost => "lost",
            ListenerStart::Blocked => "blocked",
            ListenerStart::Newer => "newer",
        };
        let data = Self {
            file,
            page: SavedPage::new(state, data.as_deref()),
            pending: None,
            last_attempt: None,
            failing: false,
            christmas: picks_christmas(data.as_deref()),
        };
        (data, start)
    }

    pub fn page(&self) -> SavedPage {
        self.page.clone()
    }

    /// The Christmas theme was on when Banana last saved, so the window can start with its frame and icons.
    pub fn starts_in_christmas(&self) -> bool {
        self.christmas
    }

    /// Takes a document from the page. Answers at once when it cannot be kept; otherwise [`ListenerData::flush`] does.
    pub(crate) fn accept(&mut self, sent: &ListenerText) -> Option<Outbound> {
        match self.file.prepare(&sent.text) {
            Ok(document) => {
                self.page.set(&document.data);
                self.pending = Some((sent.save, document));
                None
            }
            Err(error) => Some(answer(sent.save, error)),
        }
    }

    /// Writes the newest document when it is due. A refused write is told once and tried again.
    pub(crate) fn flush(&mut self, now: Instant, quitting: bool) -> Option<Outbound> {
        let (save, document) = self.pending.as_ref()?;
        let interval = if self.failing {
            RETRY_INTERVAL
        } else {
            WRITE_INTERVAL
        };
        let due = self
            .last_attempt
            .is_none_or(|at| now.saturating_duration_since(at) >= interval);
        if !quitting && !due {
            return None;
        }
        self.last_attempt = Some(now);
        let save = *save;
        match self.file.write(document, now) {
            Ok(()) => {
                self.pending = None;
                self.failing = false;
                Some(Outbound::ListenerSaved {
                    save,
                    state: ListenerSave::Saved,
                })
            }
            Err(error) => {
                let first = !std::mem::replace(&mut self.failing, true);
                first.then(|| answer(save, error))
            }
        }
    }
}

fn answer(save: u32, error: ListenerSaveError) -> Outbound {
    let state = match error {
        ListenerSaveError::TooLarge => ListenerSave::TooLarge,
        ListenerSaveError::Invalid => ListenerSave::Refused,
        ListenerSaveError::Off => ListenerSave::Off,
        ListenerSaveError::Disk => ListenerSave::Failed,
    };
    Outbound::ListenerSaved { save, state }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::PathBuf};

    #[test]
    fn only_a_saved_christmas_choice_starts_in_christmas() {
        assert!(picks_christmas(Some(
            r#"{"settings":{"themePack":"banana:christmas"}}"#
        )));
        for other in [
            None,
            Some(""),
            Some("not json"),
            Some(r#"{"settings":{"themePack":""}}"#),
            Some(r#"{"settings":{"themePack":"banana:blackout"}}"#),
            Some(r#"{"settings":{"themePack":"christmas"}}"#),
            Some(r#"{"themePack":"banana:christmas"}"#),
        ] {
            assert!(!picks_christmas(other), "{other:?}");
        }
    }

    #[test]
    fn the_page_learns_whether_an_earlier_run_left_anything() {
        assert!(module_with("fresh", None, false).ends_with("data: null, earlier: false};\n"));
        assert!(module_with("loaded", Some("{}"), true).contains("earlier: true"));
        let dir = Scratch::new("earlier");
        assert!(
            !earlier_run(&dir.0, false),
            "an empty folder is a first start"
        );
        assert!(earlier_run(&dir.0, true), "the web view profile was there");
        for name in [
            "prefs.json",
            "library.json",
            "listener.json",
            "listener.backup.json",
            "logs",
        ] {
            let path = dir.0.join(name);
            fs::write(&path, b"{}").unwrap();
            assert!(earlier_run(&dir.0, false), "{name}");
            fs::remove_file(&path).unwrap();
        }
        fs::write(dir.0.join("something-else.txt"), b"").unwrap();
        assert!(!earlier_run(&dir.0, false));
    }

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("banana-saved-{}-{tag}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn file(&self) -> String {
            fs::read_to_string(self.0.join("listener.json")).unwrap_or_default()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn sent(save: u32, text: &str) -> ListenerText {
        ListenerText {
            save,
            text: text.into(),
        }
    }

    fn served(page: &SavedPage) -> String {
        let (status, _, body) = page.serve("GET", SAVED_URL).unwrap();
        assert_eq!(status, 200);
        String::from_utf8(body.into_owned()).unwrap()
    }

    fn state(message: Option<Outbound>) -> Option<(u32, ListenerSave)> {
        message.map(|message| match message {
            Outbound::ListenerSaved { save, state } => (save, state),
            other => panic!("unexpected {other:?}"),
        })
    }

    #[test]
    fn a_burst_is_one_write_and_quit_writes_the_rest() {
        let dir = Scratch::new("burst");
        let (mut data, start) = ListenerData::open(&dir.0);
        assert_eq!(start, ListenerStart::Fresh);
        let now = Instant::now();
        assert!(data.accept(&sent(1, r#"{"likes":["1"]}"#)).is_none());
        assert_eq!(
            state(data.flush(now, false)),
            Some((1, ListenerSave::Saved))
        );
        for (save, id) in [(2, "2"), (3, "3")] {
            let text = format!(r#"{{"likes":["{id}"]}}"#);
            assert!(data.accept(&sent(save, &text)).is_none());
            assert!(data.flush(now, false).is_none());
        }
        assert!(dir.file().contains(r#"["1"]"#));
        assert_eq!(state(data.flush(now, true)), Some((3, ListenerSave::Saved)));
        assert!(dir.file().contains(r#"["3"]"#));
        assert!(data.flush(now + RETRY_INTERVAL, true).is_none());
    }

    #[test]
    fn the_page_gets_the_newest_document_even_before_it_is_on_disk() {
        let dir = Scratch::new("page");
        let (mut data, _) = ListenerData::open(&dir.0);
        let page = data.page();
        assert_eq!(
            served(&page),
            "export const SAVED = {state: \"fresh\", data: null, earlier: true};\n"
        );
        data.accept(&sent(1, r#"{"likes":["a\"b"],"other":1}"#));
        assert_eq!(
            served(&page),
            "export const SAVED = {state: \"loaded\", data: JSON.parse(\"{\\\"likes\\\":[\\\"a\\\\\\\"b\\\"]}\"), earlier: true};\n"
        );
        assert!(dir.file().is_empty());
        for (method, uri) in [
            ("POST", SAVED_URL),
            ("GET", "banana://localhost/js/saved.js?x"),
            ("GET", "banana://localhost/js/state.js"),
        ] {
            assert!(page.serve(method, uri).is_none(), "{method} {uri}");
        }
    }

    #[test]
    fn a_refused_write_is_told_once_and_tried_again() {
        let dir = Scratch::new("retry");
        let (mut data, _) = ListenerData::open(&dir.0);
        // A folder with something in it stands where the file goes, so the rename fails.
        let block = dir.0.join("listener.json");
        fs::create_dir_all(block.join("x")).unwrap();
        let now = Instant::now();
        data.accept(&sent(4, "{}"));
        assert_eq!(
            state(data.flush(now, false)),
            Some((4, ListenerSave::Failed))
        );
        assert!(data.flush(now + WRITE_INTERVAL, false).is_none());
        assert!(data.flush(now + RETRY_INTERVAL, false).is_none());
        fs::remove_dir_all(&block).unwrap();
        assert_eq!(
            state(data.flush(now + RETRY_INTERVAL * 2, false)),
            Some((4, ListenerSave::Saved))
        );
    }

    /// The whole way through the core thread: a change right before Quit is on disk when the core has ended.
    #[test]
    fn quit_right_after_a_change_keeps_it() {
        use crate::core_thread::{CoreHandle, CoreMsg};
        use banana_host::HostMode;
        use banana_ipc::Sender;

        let dir = Scratch::new("quit");
        let (core, worker) = CoreHandle::spawn(HostMode::Demo, |_| true, |_| {}).unwrap();
        core.send(CoreMsg::Listener(Box::new(ListenerData::open(&dir.0).0)))
            .unwrap();
        for (save, likes) in [(1, "first"), (2, "last")] {
            let text = format!(r#"{{"likes":["{likes}"]}}"#);
            let (head, tail) = text.split_at(5);
            for (part, text) in [head, tail].into_iter().enumerate() {
                let body = serde_json::json!({
                    "v": 1, "id": save, "sender": "ui", "op": "saveListenerData",
                    "payload": {"save": save, "part": part, "parts": 2, "text": text}
                })
                .to_string();
                let mut frame = u32::try_from(body.len()).unwrap().to_le_bytes().to_vec();
                frame.extend_from_slice(body.as_bytes());
                core.send(CoreMsg::Frame(Sender::Ui, frame)).unwrap();
            }
        }
        core.quit().unwrap();
        worker.join().unwrap();
        let (data, start) = ListenerData::open(&dir.0);
        assert_eq!(start, ListenerStart::Loaded);
        assert!(served(&data.page()).contains("last"));
    }

    #[test]
    fn a_document_that_cannot_be_kept_is_answered_at_once() {
        let dir = Scratch::new("refused");
        let (mut data, _) = ListenerData::open(&dir.0);
        assert_eq!(
            state(data.accept(&sent(5, "[]"))),
            Some((5, ListenerSave::Refused))
        );
        assert!(data.flush(Instant::now(), true).is_none());
    }
}
