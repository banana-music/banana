//! Covers of add-on search results.
//!
//! An add-on names a picture by address, and that address is never fetched as it comes: `banana_api` accepts SoundCloud's
//! own picture hosts only, and the page gets the local `/art/` path the picture is held at. The results go out first and
//! the covers follow as they arrive, so a slow picture never holds up a search. Pictures stay in memory only.

use super::{AddonEvent, EventKind, EventSink};
use crate::art::{ArtKind, MemoryArt};
use banana_api::{
    ApiError,
    soundcloud::{self, Artwork, ArtworkKind, HttpOEmbed},
};
use banana_ipc::{Outbound, ProviderCover};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    thread,
};

/// How many covers download at once.
const THREADS: usize = 4;
/// The largest cover a result may have. A 300 px one is about 30 KB.
const MAX_COVER_BYTES: usize = 256 * 1024;
/// After this many downloads without a connection the rest of the search keeps its placeholders.
const MAX_OFFLINE: usize = THREADS;

type Fetch = Arc<dyn Fn(&str) -> Result<Artwork, ApiError> + Send + Sync>;

/// Downloads the covers of the newest search and drops what is left of an older one.
pub struct Covers {
    art: Arc<MemoryArt>,
    fetch: Fetch,
    /// Moves on with every search. A download of an earlier one is not told to the page.
    newest: Arc<AtomicU64>,
}

impl std::fmt::Debug for Covers {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Covers").finish_non_exhaustive()
    }
}

/// One cover that arrived.
#[derive(Debug)]
pub struct Arrived {
    search: u64,
    source: String,
    query_id: u32,
    cover: ProviderCover,
}

impl Covers {
    /// Covers over SoundCloud's picture hosts, kept in `art`.
    pub fn new(art: Arc<MemoryArt>) -> Self {
        let http = HttpOEmbed::new();
        Self::with_fetch(art, Arc::new(move |url| soundcloud::artwork(&http, url)))
    }

    pub(super) fn with_fetch(art: Arc<MemoryArt>, fetch: Fetch) -> Self {
        Self {
            art,
            fetch,
            newest: Arc::default(),
        }
    }

    /// The user searches for something else: nothing more is downloaded for the results before.
    pub fn cancel(&self) {
        self.newest.fetch_add(1, Ordering::SeqCst);
    }

    /// Answers with the covers already held, and downloads the others. `wanted` pairs a track's place in the results with
    /// the address its add-on gave.
    pub fn start(
        &self,
        source: &str,
        query_id: u32,
        wanted: &[(u32, String)],
        sink: &EventSink,
    ) -> Option<Outbound> {
        let search = self.newest.fetch_add(1, Ordering::SeqCst) + 1;
        let mut held = Vec::new();
        let mut missing = VecDeque::new();
        for (index, address) in wanted {
            let Some(url) = soundcloud::cover_url(address) else {
                continue;
            };
            match self.art.find_source(&url) {
                Some(art_url) => held.push(ProviderCover {
                    index: *index,
                    art_url,
                }),
                None => missing.push_back((*index, url)),
            }
        }
        let threads = missing.len().min(THREADS);
        let missing = Arc::new(Mutex::new(missing));
        let offline = Arc::new(AtomicUsize::new(0));
        for _ in 0..threads {
            let (missing, offline) = (Arc::clone(&missing), Arc::clone(&offline));
            let (art, fetch) = (Arc::clone(&self.art), Arc::clone(&self.fetch));
            let (newest, sink) = (Arc::clone(&self.newest), Arc::clone(sink));
            let source = source.to_owned();
            // A thread that cannot start leaves its share to the others, or the placeholders in place.
            let _ = thread::Builder::new()
                .name("banana-addon-art".into())
                .spawn(move || {
                    while newest.load(Ordering::SeqCst) == search
                        && offline.load(Ordering::SeqCst) < MAX_OFFLINE
                    {
                        let next = missing
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .pop_front();
                        let Some((index, url)) = next else {
                            return;
                        };
                        let picture = match fetch(&url) {
                            Ok(picture) if picture.bytes.len() <= MAX_COVER_BYTES => picture,
                            Err(ApiError::Offline) => {
                                offline.fetch_add(1, Ordering::SeqCst);
                                continue;
                            }
                            _ => continue,
                        };
                        let kind = match picture.kind {
                            ArtworkKind::Jpeg => ArtKind::Jpeg,
                            ArtworkKind::Png => ArtKind::Png,
                        };
                        let art_url = art.insert_cover(&url, kind, picture.bytes);
                        let told = sink(AddonEvent {
                            id: String::new(),
                            run: 0,
                            kind: EventKind::Cover(Arrived {
                                search,
                                source: source.clone(),
                                query_id,
                                cover: ProviderCover { index, art_url },
                            }),
                        });
                        if !told {
                            return;
                        }
                    }
                });
        }
        message(source, query_id, held)
    }

    /// The page message for a cover that arrived, unless the user has searched for something else since.
    pub fn arrived(&self, arrived: Arrived) -> Option<Outbound> {
        let Arrived {
            search,
            source,
            query_id,
            cover,
        } = arrived;
        (search == self.newest.load(Ordering::SeqCst))
            .then(|| message(&source, query_id, vec![cover]))
            .flatten()
    }
}

fn message(source: &str, query_id: u32, covers: Vec<ProviderCover>) -> Option<Outbound> {
    (!covers.is_empty()).then(|| Outbound::ProviderSearchArt {
        source: source.to_owned(),
        query_id,
        covers,
    })
}
