//! Pictures of add-on search results, artist pages and album pages.
//!
//! An add-on names a picture by address, and that address is never fetched as it comes: `banana_api` accepts the picture
//! hosts of the add-on's own source only, and the page gets the local `/art/` path the picture is held at. The results go
//! out first and the pictures follow as they arrive, so a slow one never holds up an answer. They stay in memory only.

use super::{AddonEvent, EventKind, EventSink};
use crate::art::{ArtKind, MemoryArt};
use banana_api::{
    ApiError,
    covers::{HttpCovers, cover_url},
    soundcloud::{Artwork, ArtworkKind},
};
use banana_ipc::{CoverOf, Outbound, ProviderCover};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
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
/// The largest picture at the top of an artist or album page.
const MAX_LARGE_BYTES: usize = 512 * 1024;
/// After this many downloads without a connection the rest of the answer keeps its placeholders.
const MAX_OFFLINE: usize = THREADS;

/// No query id is this large.
const NO_SEARCH: u64 = u64::MAX;

type Fetch = Arc<dyn Fn(&str) -> Result<Artwork, ApiError> + Send + Sync>;

/// The answer a picture belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Answer {
    /// The tracks of a search: only the newest search of a source gets covers.
    Search,
    /// The artists, albums and playlists of a search, which have a query id of their own.
    Catalog,
    /// An artist or album page. The page keeps each one it loaded, so a newer one never drops its pictures.
    Browse,
}

/// One picture of an artist or album page to get.
#[derive(Debug, PartialEq, Eq)]
pub struct Wanted {
    /// Its place, as `providerBrowseArt` counts.
    pub index: u32,
    /// The address the add-on gave.
    pub address: String,
}

/// One download, and every place that shows it.
struct Download {
    url: String,
    max: usize,
    places: Vec<(Option<CoverOf>, u32)>,
}

/// Downloads the covers of the newest search and drops what is left of an older one, and gets the pictures of pages.
pub struct Covers {
    art: Arc<MemoryArt>,
    fetch: Fetch,
    /// The search the user asked for last, for each source, since a search of all sources asks every add-on. Replies can
    /// come in another order, so covers belong to this one and never to the reply that came last.
    newest: Mutex<BTreeMap<(String, Answer), Arc<AtomicU64>>>,
}

impl std::fmt::Debug for Covers {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Covers").finish_non_exhaustive()
    }
}

/// One picture that arrived, for every place that shows it.
#[derive(Debug)]
pub struct Arrived {
    answer: Answer,
    source: String,
    query_id: u32,
    covers: Vec<ProviderCover>,
}

impl Covers {
    /// Pictures from the sources' own hosts, kept in `art`.
    pub fn new(art: Arc<MemoryArt>) -> Self {
        let http = HttpCovers::new();
        Self::with_fetch(art, Arc::new(move |url| http.fetch(url)))
    }

    pub(super) fn with_fetch(art: Arc<MemoryArt>, fetch: Fetch) -> Self {
        Self {
            art,
            fetch,
            newest: Mutex::default(),
        }
    }

    fn newest(&self, source: &str, answer: Answer) -> Arc<AtomicU64> {
        let mut newest = self.newest.lock().unwrap_or_else(PoisonError::into_inner);
        let slot = newest
            .entry((source.to_owned(), answer))
            .or_insert_with(|| Arc::new(AtomicU64::new(NO_SEARCH)));
        Arc::clone(slot)
    }

    /// The user searches `source`: nothing more is downloaded for its results before, and only this search gets covers.
    pub fn expect(&self, source: &str, query_id: u32) {
        self.newest(source, Answer::Search)
            .store(query_id.into(), Ordering::SeqCst);
    }

    /// The same as [`Self::expect`] for a request for artists, albums and playlists. The tracks' covers go on.
    pub fn expect_catalog(&self, source: &str, query_id: u32) {
        self.newest(source, Answer::Catalog)
            .store(query_id.into(), Ordering::SeqCst);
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
        let answer = match wanted.first() {
            Some((Some(_), ..)) => Answer::Catalog,
            _ => Answer::Search,
        };
        if self.newest(source, answer).load(Ordering::SeqCst) != u64::from(query_id) {
            return None;
        }
        let wanted = wanted
            .iter()
            .map(|(of, index, address)| (*of, *index, address.as_str(), MAX_COVER_BYTES));
        self.get(answer, source, query_id, wanted, sink)
    }

    /// The same for the pictures of an artist or album page. The first place is the page's own, larger picture.
    pub fn start_browse(
        &self,
        source: &str,
        query_id: u32,
        wanted: &[Wanted],
        sink: &EventSink,
    ) -> Option<Outbound> {
        let wanted = wanted.iter().map(|one| {
            let max = if one.index == 0 {
                MAX_LARGE_BYTES
            } else {
                MAX_COVER_BYTES
            };
            (None, one.index, one.address.as_str(), max)
        });
        self.get(Answer::Browse, source, query_id, wanted, sink)
    }

    fn get<'a>(
        &self,
        answer: Answer,
        source: &str,
        query_id: u32,
        wanted: impl Iterator<Item = (Option<CoverOf>, u32, &'a str, usize)>,
        sink: &EventSink,
    ) -> Option<Outbound> {
        let search = u64::from(query_id);
        let newest = self.newest(source, answer);
        let mut held = Vec::new();
        // One download for each address, however many places show it: every song of an album has the album's cover.
        let mut missing: VecDeque<Download> = VecDeque::new();
        let mut queued: HashMap<String, usize> = HashMap::new();
        for (of, index, address, max) in wanted {
            let Some(url) = cover_url(source, address) else {
                continue;
            };
            if let Some(art_url) = self.art.find_source(&url) {
                held.push(ProviderCover { index, art_url, of });
            } else if let Some(&at) = queued.get(&url) {
                missing[at].places.push((of, index));
            } else {
                queued.insert(url.clone(), missing.len());
                missing.push_back(Download {
                    url,
                    max,
                    places: vec![(of, index)],
                });
            }
        }
        let threads = missing.len().min(THREADS);
        let missing = Arc::new(Mutex::new(missing));
        let offline = Arc::new(AtomicUsize::new(0));
        for _ in 0..threads {
            let (missing, offline) = (Arc::clone(&missing), Arc::clone(&offline));
            let (art, fetch) = (Arc::clone(&self.art), Arc::clone(&self.fetch));
            let (newest, sink) = (Arc::clone(&newest), Arc::clone(sink));
            let source = source.to_owned();
            // A thread that cannot start leaves its share to the others, or the placeholders in place.
            let _ = thread::Builder::new()
                .name("banana-addon-art".into())
                .spawn(move || {
                    while (answer == Answer::Browse || newest.load(Ordering::SeqCst) == search)
                        && offline.load(Ordering::SeqCst) < MAX_OFFLINE
                    {
                        let next = missing
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .pop_front();
                        let Some(Download { url, max, places }) = next else {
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
                                answer,
                                source: source.clone(),
                                query_id,
                                covers: places
                                    .into_iter()
                                    .map(|(of, index)| ProviderCover {
                                        index,
                                        art_url: art_url.clone(),
                                        of,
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
        message(answer, source, query_id, held)
    }

    /// The page message for a picture that arrived, unless the user has searched for something else since.
    pub fn arrived(&self, arrived: Arrived) -> Option<Outbound> {
        let Arrived {
            answer,
            source,
            query_id,
            covers,
        } = arrived;
        let newest = self.newest(&source, answer);
        (answer == Answer::Browse || newest.load(Ordering::SeqCst) == u64::from(query_id))
            .then(|| message(answer, &source, query_id, covers))
            .flatten()
    }
}

fn message(
    answer: Answer,
    source: &str,
    query_id: u32,
    covers: Vec<ProviderCover>,
) -> Option<Outbound> {
    let source = source.to_owned();
    (!covers.is_empty()).then_some(match answer {
        Answer::Search | Answer::Catalog => Outbound::ProviderSearchArt {
            source,
            query_id,
            covers,
        },
        Answer::Browse => Outbound::ProviderBrowseArt {
            source,
            query_id,
            covers,
        },
    })
}
