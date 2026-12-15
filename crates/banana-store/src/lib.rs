//! banana-store: preferences and bounded in-memory search index. Lane: Orca.

mod likes;
mod prefs;
mod search;
#[cfg(test)]
mod tests;

pub use likes::LocalLikes;
pub use prefs::{
    LibrarySyncChoice, MAX_PREFS_BYTES, MemoryPrefsBackend, Preferences, PrefsBackend,
    PrefsWarning, load_prefs, save_prefs,
};
pub use search::{DocId, SearchHit, SearchIndex};
