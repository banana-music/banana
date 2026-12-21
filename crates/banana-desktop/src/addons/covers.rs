//! Covers of add-on search results, artist pages and release pages.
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
    collections::{HashMap, VecDeque, hash_map::Entry},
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
/// The largest 500 px picture of an artist or release page.
const MAX_LARGE_BYTES: usize = 512 * 1024;
/// After this many downloads without a connection the rest of the search keeps its placeholders.
const MAX_OFFLINE: usize = THREADS;

/// No query id is this large.
const NO_SEARCH: u64 = u64::MAX;

type Fetch = Arc<dyn Fn(&str) -> Result<Artwork, ApiError> + Send + Sync>;

/// The page a set of covers is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    /// Search results: only the newest search gets covers.
    Search,
    /// An artist or release page. The page keeps each one it loaded, so its pictures are never dropped for a newer one.
    Browse,
}

/// One picture of an artist or release page to get.
#[derive(Debug)]
pub struct Wanted {
    /// Its place on the page, as `providerBrowseArt` counts.
    pub index: u32,
    /// The address the add-on gave.
    pub address: String,
    /// The page draws it large.
    pub large: bool,
}

/// Downloads the covers of the newest search and drops what is left of an older one.
pub struct Covers {
    art: Arc<MemoryArt>,
    fetch: Fetch,
    /// The search the user asked for last. Replies can come in another order, so covers belong to this one and never to
    /// the reply that came last.
    newest: Arc<AtomicU64>,
}

impl std::fmt::Debug for Covers {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Covers").finish_non_exhaustive()
    }
}

/// One picture that arrived, for every place that shows it.
#[derive(Debug)]
pub struct Arrived {
    page: Page,
    source: String,
    query_id: u32,
    covers: Vec<ProviderCover>,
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
        }
    }

    /// The user searches: nothing more is downloaded for the results before, and only this search gets covers.
    pub fn expect(&self, query_id: u32) {
        self.newest.store(query_id.into(), Ordering::SeqCst);
    }

    /// Answers with the covers already held, and downloads the others. `wanted` pairs a track's place in the results with
    /// the address its add-on gave. A late answer to an older search gets none and leaves the newer one alone.
    pub fn start(
        &self,
        source: &str,
        query_id: u32,
        wanted: &[(u32, String)],
        sink: &EventSink,
    ) -> Option<Outbound> {
        if self.newest.load(Ordering::SeqCst) != u64::from(query_id) {
            return None;
        }
        let wanted = wanted.iter().filter_map(|(index, address)| {
            Some((*index, soundcloud::cover_url(address)?, MAX_COVER_BYTES))
        });
        self.get(Page::Search, source, query_id, wanted, sink)
    }

    /// [`Covers::start`] for an artist or release page.
    pub fn start_browse(
        &self,
        source: &str,
        query_id: u32,
        wanted: &[Wanted],
        sink: &EventSink,
    ) -> Option<Outbound> {
        let wanted = wanted.iter().filter_map(|one| {
            Some(if one.large {
                let url = soundcloud::large_cover_url(&one.address)?;
                (one.index, url, MAX_LARGE_BYTES)
            } else {
                let url = soundcloud::cover_url(&one.address)?;
                (one.index, url, MAX_COVER_BYTES)
            })
        });
        self.get(Page::Browse, source, query_id, wanted, sink)
    }

    fn get(
        &self,
        page: Page,
        source: &str,
        query_id: u32,
        wanted: impl Iterator<Item = (u32, String, usize)>,
        sink: &EventSink,
    ) -> Option<Outbound> {
        let search = u64::from(query_id);
        let mut held = Vec::new();
        // One download for each address, however many places show it: an artist's avatar also stands in for every
        // release without a picture of its own.
        let mut missing: VecDeque<(String, usize, Vec<u32>)> = VecDeque::new();
        let mut queued = HashMap::new();
        for (index, url, max) in wanted {
            match self.art.find_source(&url) {
                Some(art_url) => held.push(ProviderCover { index, art_url }),
                None => match queued.entry(url.clone()) {
                    Entry::Occupied(at) => missing[*at.get()].2.push(index),
                    Entry::Vacant(at) => {
                        at.insert(missing.len());
                        missing.push_back((url, max, vec![index]));
                    }
                },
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
                    while (page == Page::Browse || newest.load(Ordering::SeqCst) == search)
                        && offline.load(Ordering::SeqCst) < MAX_OFFLINE
                    {
                        let next = missing
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .pop_front();
                        let Some((url, max, places)) = next else {
                            return;
                        };
                        let picture = match fetch(&url) {
                            Ok(picture) if picture.bytes.len() <= max => picture,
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
                                page,
                                source: source.clone(),
                                query_id,
                                covers: places
                                    .into_iter()
                                    .map(|index| ProviderCover {
                                        index,
                                        art_url: art_url.clone(),
                                    })
                                    .collect(),
                            }),
                        });
                        if !told {
                            return;
                        }
                    }
                });
        }
        message(page, source, query_id, held)
    }

    /// The page message for a cover that arrived, unless the user has searched for something else since.
    pub fn arrived(&self, arrived: Arrived) -> Option<Outbound> {
        let Arrived {
            page,
            source,
            query_id,
            covers,
        } = arrived;
        (page == Page::Browse || self.newest.load(Ordering::SeqCst) == u64::from(query_id))
            .then(|| message(page, &source, query_id, covers))
            .flatten()
    }
}

fn message(
    page: Page,
    source: &str,
    query_id: u32,
    covers: Vec<ProviderCover>,
) -> Option<Outbound> {
    let source = source.to_owned();
    (!covers.is_empty()).then_some(match page {
        Page::Search => Outbound::ProviderSearchArt {
            source,
            query_id,
            covers,
        },
        Page::Browse => Outbound::ProviderBrowseArt {
            source,
            query_id,
            covers,
        },
    })
}
