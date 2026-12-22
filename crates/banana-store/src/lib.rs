//! banana-store: preferences and bounded in-memory search index.

mod files;
mod likes;
mod listener;
mod prefs;
mod resume;
mod search;
#[cfg(test)]
mod tests;

pub use files::{
    FileBackend, LibraryRoots, MAX_LIBRARY_ROOTS, MAX_ROOT_BYTES, MAX_ROOTS_FILE_BYTES, load_roots,
    roots_backend, save_roots,
};
pub use likes::LocalLikes;
pub use listener::{
    LISTENER_KEYS, ListenerDocument, ListenerFile, ListenerSaveError, ListenerStart,
    MAX_LISTENER_BYTES,
};
pub use prefs::{
    LibrarySyncChoice, MAX_PREFS_BYTES, MemoryPrefsBackend, Preferences, PrefsBackend,
    PrefsWarning, load_prefs, save_prefs,
};
pub use resume::{RESUME_QUEUE_CAP, load_resume, resume_backend, save_resume};
pub use search::{DocId, SearchHit, SearchIndex};
