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
use banana_ipc::{CoverOf, Outbound, ProviderCover};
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

/// No query id is this large.
const NO_SEARCH: u64 = u64::MAX;

type Fetch = Arc<dyn Fn(&str) -> Result<Artwork, ApiError> + Send + Sync>;

/// Downloads the covers of the newest search and drops what is left of an older one.
pub struct Covers {
    art: Arc<MemoryArt>,
    fetch: Fetch,
    /// The search the user asked for last. Replies can come in another order, so covers belong to this one and never to
    /// the reply that came last.
    newest: Arc<AtomicU64>,
    /// The same for the newest request for artists, albums and playlists, which has an id of its own.
    newest_catalog: Arc<AtomicU64>,
}

impl std::fmt::Debug for Covers {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Covers").finish_non_exhaustive()
    }
}

/// One cover that arrived.
#[derive(Debug)]
pub struct Arrived {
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
            newest: Arc::new(AtomicU64::new(NO_SEARCH)),
            newest_catalog: Arc::new(AtomicU64::new(NO_SEARCH)),
        }
    }

    /// The user searches: nothing more is downloaded for the results before, and only this search gets covers.
    pub fn expect(&self, query_id: u32) {
        self.newest.store(query_id.into(), Ordering::SeqCst);
    }

    /// The same as [`Self::expect`] for a request for artists, albums and playlists. The tracks' covers go on.
    pub fn expect_catalog(&self, query_id: u32) {
        self.newest_catalog.store(query_id.into(), Ordering::SeqCst);
    }

    /// Answers with the covers already held, and downloads the others. `wanted` names a result by its list (`None` for
    /// tracks) and place, with the picture address its add-on gave. All of one call are tracks, or none is. A late
    /// answer to an older search gets none and leaves the newer one alone.
    pub fn start(
        &self,
        source: &str,
        query_id: u32,
        wanted: &[(Option<CoverOf>, u32, String)],
        sink: &EventSink,
    ) -> Option<Outbound> {
        let search = u64::from(query_id);
        let newest = match wanted.first() {
            Some((Some(_), ..)) => &self.newest_catalog,
            _ => &self.newest,
        };
        if newest.load(Ordering::SeqCst) != search {
            return None;
        }
        let mut held = Vec::new();
        let mut missing = VecDeque::new();
        for (of, index, address) in wanted {
            let Some(url) = soundcloud::cover_url(address) else {
                continue;
            };
            match self.art.find_source(&url) {
                Some(art_url) => held.push(ProviderCover {
                    index: *index,
                    art_url,
                    of: *of,
                }),
                None => missing.push_back((*of, *index, url)),
            }
        }
        let threads = missing.len().min(THREADS);
        let missing = Arc::new(Mutex::new(missing));
        let offline = Arc::new(AtomicUsize::new(0));
        for _ in 0..threads {
            let (missing, offline) = (Arc::clone(&missing), Arc::clone(&offline));
            let (art, fetch) = (Arc::clone(&self.art), Arc::clone(&self.fetch));
            let (newest, sink) = (Arc::clone(newest), Arc::clone(sink));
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
                        let Some((of, index, url)) = next else {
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
                                source: source.clone(),
                                query_id,
                                cover: ProviderCover { index, art_url, of },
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
            source,
            query_id,
            cover,
        } = arrived;
        let newest = match cover.of {
            Some(_) => &self.newest_catalog,
            None => &self.newest,
        };
        (newest.load(Ordering::SeqCst) == u64::from(query_id))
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
