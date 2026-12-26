//! Browse state: cached collections and pages, their jobs, and the references they hand out.

use super::*;

/// What a host-issued opaque detail reference points at in the worker. Built only from validated parser ids.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum DetailTarget {
    LibraryPlaylist(String),
    CatalogPlaylist(String),
    LibraryAlbum(String),
    CatalogAlbum(String),
    LibraryArtist(String),
    RecommendationGroup(String),
    /// A catalog artist of a search page. An identity handle only: the page opens the artist with `appleArtist` and
    /// its catalog id, so no browse view reads it.
    CatalogArtist(String),
    /// The singles and EPs of a catalog artist whose page is open.
    ArtistSingles(String),
    /// The albums by others that the artist of an open page appears on.
    ArtistAppearsOn(String),
    /// One kind's shelf of a search page (`songs`, `artists`, `albums`, `playlists`). Never read on its own.
    SearchShelf(&'static str),
    /// One catalog genre of the genres page. Opening it reads its most-played songs chart.
    Genre(String),
    /// A station that hands out songs. Nothing to open: the page asks for its next songs with `appleStation`.
    Station(String),
}

impl DetailTarget {
    /// The view that may read this target. Any other view naming the reference is rejected as cross-resource.
    pub(super) fn view(&self) -> AppleBrowseView {
        match self {
            Self::LibraryPlaylist(_) | Self::CatalogPlaylist(_) => AppleBrowseView::PlaylistTracks,
            Self::LibraryAlbum(_) | Self::CatalogAlbum(_) => AppleBrowseView::AlbumTracks,
            Self::LibraryArtist(_) | Self::CatalogArtist(_) => AppleBrowseView::ArtistAlbums,
            Self::ArtistSingles(_) => AppleBrowseView::ArtistSingles,
            Self::ArtistAppearsOn(_) => AppleBrowseView::ArtistAppearsOn,
            Self::RecommendationGroup(_) | Self::Station(_) => AppleBrowseView::Recommendations,
            Self::SearchShelf(_) => AppleBrowseView::Search,
            Self::Genre(_) => AppleBrowseView::Charts,
        }
    }

    /// Whether a browse read may open this target. Search identities and shelves cannot, and a station has no page.
    pub(super) fn readable(&self) -> bool {
        !matches!(
            self,
            Self::CatalogArtist(_) | Self::SearchShelf(_) | Self::Station(_)
        )
    }

    /// Whether a reference to this target outlives the page that showed it, until the account changes. A genre is one of
    /// Apple's few public catalog ids, and the page reads each genre's chart as a list of its own, which would push the
    /// genres list and every reference in it out. A station plays on, and asks for songs, long after Home was read again.
    pub(super) fn lasting(&self) -> bool {
        matches!(self, Self::Genre(_) | Self::Station(_))
    }

    /// Whether this is something the listener opens from a card. The page keeps such a card for longer than the worker
    /// keeps the list it came from: the sidebar shows the playlists all the time. So a reference to it stays until the
    /// account changes or [`KEPT_REFS`] others were used after it, and it is the same one each time the item is listed.
    pub(super) fn kept(&self) -> bool {
        matches!(
            self,
            Self::LibraryPlaylist(_)
                | Self::CatalogPlaylist(_)
                | Self::LibraryAlbum(_)
                | Self::CatalogAlbum(_)
                | Self::LibraryArtist(_)
                | Self::RecommendationGroup(_)
        )
    }

    /// The provider, namespace and kind a typed reference to this target carries. Library and catalog namespaces
    /// stay distinct even when the resource kind and raw ID text are the same.
    pub(super) fn reference_kind(&self) -> (ResourceNamespace, ResourceKind) {
        match self {
            Self::LibraryPlaylist(_) => (ResourceNamespace::Library, ResourceKind::Playlist),
            Self::CatalogPlaylist(_) => (ResourceNamespace::Catalog, ResourceKind::Playlist),
            Self::LibraryAlbum(_) => (ResourceNamespace::Library, ResourceKind::Album),
            Self::CatalogAlbum(_) => (ResourceNamespace::Catalog, ResourceKind::Album),
            Self::LibraryArtist(_) => (ResourceNamespace::Library, ResourceKind::Artist),
            Self::RecommendationGroup(_) => (ResourceNamespace::Catalog, ResourceKind::Shelf),
            Self::CatalogArtist(_) | Self::ArtistSingles(_) | Self::ArtistAppearsOn(_) => {
                (ResourceNamespace::Catalog, ResourceKind::Artist)
            }
            Self::SearchShelf(_) => (ResourceNamespace::Catalog, ResourceKind::Shelf),
            Self::Genre(_) => (ResourceNamespace::Catalog, ResourceKind::Genre),
            Self::Station(_) => (ResourceNamespace::Catalog, ResourceKind::Station),
        }
    }

    pub(super) fn reference(&self, handle: &str) -> ResourceRef {
        let (namespace, kind) = self.reference_kind();
        ResourceRef {
            provider: ResourceProvider::AppleMusic,
            namespace,
            kind,
            id: handle.to_owned(),
        }
    }
}

/// One collection a page chain belongs to. Refresh replaces only the chain of its own key.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum BrowseCollectionKey {
    Recommendations,
    RecommendationShelf(String),
    Recent,
    LibrarySongs,
    LibraryAlbums,
    LibraryArtists,
    LibraryPlaylists,
    Favorites,
    Tracks(DetailTarget),
    /// One catalog search, by its normalized term (trimmed, inner whitespace collapsed, lowercased).
    Search(String),
    /// The storefront's catalog genres list.
    Genres,
    /// The storefront's most-played songs chart, optionally for one catalog genre id.
    Charts(Option<String>),
}

/// The cache key of a search term: trimmed, inner whitespace collapsed to one space, lowercased. Apple's search is not
/// case sensitive, so `His  World` and `his world` share one cached page. Lowercasing can lengthen a few letters, so the
/// key is cut back at a character boundary to the query bound the page was held to.
pub(crate) fn search_key(term: &str) -> String {
    let mut key = term
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    if key.len() > banana_ipc::MAX_APPLE_SEARCH_QUERY_BYTES {
        let mut end = banana_ipc::MAX_APPLE_SEARCH_QUERY_BYTES;
        while !key.is_char_boundary(end) {
            end -= 1;
        }
        key.truncate(end);
        key.truncate(key.trim_end().len());
    }
    key
}

/// A detail reference issued by the worker, tied to the account generation and the collection that showed the card.
#[derive(Clone, Debug)]
pub(super) struct DetailRefRecord {
    pub(super) target: DetailTarget,
    pub(super) generation: u64,
    pub(super) owner: BrowseCollectionKey,
    pub(super) owner_scope: u64,
}

/// A cursor issued with a page. Kept in the worker, tied to endpoint/collection/revision/offset/storefront/generation.
/// The continuation position is the page's own `offset`, independent of how many page records the cache holds now.
#[derive(Clone, Debug)]
pub(super) struct CursorRecord {
    pub(super) generation: u64,
    pub(super) key: BrowseCollectionKey,
    pub(super) revision: u64,
    pub(super) offset: u32,
    pub(super) storefront: String,
}

/// One cover source of a cached browse page: the opaque key the page carried, the scoped resource id it covers and the
/// resolved 300 px source. Keeping the ordered records lets a cached page be served again with the same keys and its
/// store-missing covers re-queued.
#[derive(Clone)]
pub(super) struct BrowseArtRef {
    pub(super) art_key: AppleBrowseArtKey,
    pub(super) resource_id: String,
    pub(super) source: ArtworkUrl,
    /// Whose picture it is. A record pushed out of the registry is made again from this and the source.
    pub(super) item: ArtItem,
}

/// Neither the address nor the Apple id of a cover is ever formatted.
impl std::fmt::Debug for BrowseArtRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("BrowseArtRef(..)")
    }
}

/// Fixed struct overhead charged per retained [`BrowseArtRef`] against [`BROWSE_CACHE_BYTES`], plus the bytes of its
/// key, resource id and source URL. Keeps art metadata inside the same page budget as the serialized items.
pub(crate) const BROWSE_ART_REF_OVERHEAD_BYTES: usize = std::mem::size_of::<BrowseArtRef>();

/// Bytes charged to the browse cache for one page's retained art-ref metadata.
pub(super) fn browse_art_refs_bytes(refs: &[BrowseArtRef]) -> usize {
    refs.iter().fold(0usize, |total, art_ref| {
        total
            .saturating_add(BROWSE_ART_REF_OVERHEAD_BYTES)
            .saturating_add(art_ref.art_key.as_str().len())
            .saturating_add(art_ref.resource_id.len())
            .saturating_add(art_ref.source.as_str().len())
            .saturating_add(art_ref.item.id.len())
    })
}

/// Builds one page's art keys and records in display order: every list row and card, also those in a shelf, gets the next
/// index. Items without a usable artwork template still take their display position but carry no key.
pub(super) struct BrowseArtCollector {
    pub(super) scope: u64,
    pub(super) next_index: usize,
    pub(super) refs: Vec<BrowseArtRef>,
}

impl BrowseArtCollector {
    pub(super) fn new(scope: u64) -> Self {
        Self {
            scope,
            next_index: 0,
            refs: Vec::new(),
        }
    }

    pub(super) fn record(
        &mut self,
        template: Option<&ArtworkTemplate>,
        resource_id: &str,
        item: Option<ArtItem>,
    ) -> Option<AppleBrowseArtKey> {
        let index = self.next_index;
        self.next_index += 1;
        let source = thumb_source(template)?;
        let art_key = AppleBrowseArtKey::new(format!("b{:x}-{}", self.scope, index))?;
        self.refs.push(BrowseArtRef {
            art_key: art_key.clone(),
            resource_id: resource_id.to_owned(),
            source,
            item: item?,
        });
        Some(art_key)
    }
}

/// One cached page record and the opaque cursor that leads to the next page.
#[derive(Clone, Debug)]
pub(super) struct CachedPage {
    pub(super) offset: u32,
    pub(super) items: Vec<AppleBrowseItem>,
    pub(super) next_cursor: Option<String>,
    pub(super) next_offset: Option<u32>,
    pub(super) scope: u64,
    pub(super) bytes: usize,
    pub(super) art_refs: Vec<BrowseArtRef>,
    pub(super) total: Option<u32>,
}

/// The worker's memory-only state for one collection.
#[derive(Clone, Debug)]
pub(super) struct CollectionRecord {
    /// Opaque provider collection key number, stable across refresh of the same collection key.
    pub(super) id: u64,
    pub(super) generation: u64,
    pub(super) revision: u64,
    pub(super) pages: VecDeque<CachedPage>,
    pub(super) bytes: usize,
    pub(super) last_loaded_at: Option<Duration>,
    pub(super) last_refresh_at: Option<Duration>,
    pub(super) last_used: u64,
    /// The listener changed it on Apple Music since it was read: the next first page is read again.
    pub(super) stale: bool,
    /// The rows of a library playlist as the page shows them, for changing its order.
    pub(super) order: Option<ListOrder>,
}

impl CollectionRecord {
    pub(super) fn new(generation: u64, revision: u64, id: u64) -> Self {
        Self {
            id,
            generation,
            revision,
            pages: VecDeque::new(),
            bytes: 0,
            last_loaded_at: None,
            last_refresh_at: None,
            last_used: 0,
            stale: false,
            order: None,
        }
    }

    pub(super) fn scope(&self) -> CollectionScope {
        CollectionScope {
            provider: ResourceProvider::AppleMusic,
            key: format!("c{}", self.id),
            revision: self.revision,
        }
    }
}

/// The typed result of one browse read.
pub(super) enum BrowseOutcome {
    Recommendations(RecommendationsPage, Vec<ShelfArtist>),
    Mixed(BrowsePage),
    LibrarySongs(LibrarySongsPage),
    LibraryAlbums(LibraryAlbumsPage),
    LibraryArtists(LibraryArtistsPage),
    LibraryPlaylists(LibraryPlaylistsPage),
    Tracks(TrackPage),
    Search(SearchPage),
    Genres(GenresPage),
    /// The artists the shelf titles of a held recommendations page name.
    Headings(Vec<ShelfArtist>),
}

/// One in-flight or queued browse read. `waiters` are the coalesced inbound ids that all receive the page.
pub(super) enum BrowsePending {
    Recommendations(Pending<RecommendationsPage>),
    RecommendationContents(Pending<BrowsePage>),
    RecentPlayed(Pending<BrowsePage>),
    LibrarySongs(Pending<LibrarySongsPage>),
    LibraryAlbums(Pending<LibraryAlbumsPage>),
    LibraryArtists(Pending<LibraryArtistsPage>),
    LibraryPlaylists(Pending<LibraryPlaylistsPage>),
    Tracks(Pending<TrackPage>),
    Search(Pending<SearchPage>),
    Genres(Pending<GenresPage>),
    Headings(Pending<Vec<ShelfArtist>>),
}

impl BrowsePending {
    pub(super) fn try_result(&self) -> Option<Result<BrowseOutcome, CatalogError>> {
        match self {
            Self::Recommendations(p) => p
                .try_result()
                .map(|r| r.map(|page| BrowseOutcome::Recommendations(page, Vec::new()))),
            Self::RecommendationContents(p) | Self::RecentPlayed(p) => {
                p.try_result().map(|r| r.map(BrowseOutcome::Mixed))
            }
            Self::LibrarySongs(p) => p.try_result().map(|r| r.map(BrowseOutcome::LibrarySongs)),
            Self::LibraryAlbums(p) => p.try_result().map(|r| r.map(BrowseOutcome::LibraryAlbums)),
            Self::LibraryArtists(p) => p.try_result().map(|r| r.map(BrowseOutcome::LibraryArtists)),
            Self::LibraryPlaylists(p) => p
                .try_result()
                .map(|r| r.map(BrowseOutcome::LibraryPlaylists)),
            Self::Tracks(p) => p.try_result().map(|r| r.map(BrowseOutcome::Tracks)),
            Self::Search(p) => p.try_result().map(|r| r.map(BrowseOutcome::Search)),
            Self::Genres(p) => p.try_result().map(|r| r.map(BrowseOutcome::Genres)),
            Self::Headings(p) => p.try_result().map(|r| r.map(BrowseOutcome::Headings)),
        }
    }
}

/// One coalesced request waiting on a browse job. Each waiter keeps its own detail reference so a reply echoes the
/// exact handle that request carried even when another page's handle resolves to the same target.
#[derive(Clone, Debug)]
pub(super) struct BrowseWaiter {
    pub(super) id: u32,
    pub(super) detail: Option<ResourceRef>,
}

pub(super) struct BrowseJob {
    /// The active request id: the first inbound id that started this read. A late completion must still match it.
    pub(super) active_id: u32,
    pub(super) waiters: Vec<BrowseWaiter>,
    pub(super) template: AppleBrowseRequest,
    pub(super) refresh: bool,
    pub(super) generation: u64,
    pub(super) key: BrowseCollectionKey,
    pub(super) revision: u64,
    pub(super) scope: u64,
    pub(super) offset: u32,
    pub(super) limit: u8,
    pub(super) attempt: u8,
    pub(super) search_fallback: Option<String>,
    /// A recommendations page that arrived, held until this time while the artists its shelf titles name are read.
    pub(super) held: Option<(Box<RecommendationsPage>, Duration)>,
    pub(super) pending: Option<BrowsePending>,
    pub(super) in_flight: bool,
    pub(super) not_before: Duration,
}

/// All browse state of the worker. Memory-only and cleared on every account generation change.
pub(super) struct Browse {
    pub(super) generation: u64,
    pub(super) connected: bool,
    pub(super) evidence: Option<AccountEvidence>,
    pub(super) collections: HashMap<BrowseCollectionKey, CollectionRecord>,
    pub(super) cursors: HashMap<String, CursorRecord>,
    pub(super) detail_refs: HashMap<String, DetailRefRecord>,
    pub(super) targets: HashMap<DetailTarget, String>,
    /// The references of [`DetailTarget::kept`], with when each was last used. Those of the library are counted apart, so
    /// that no amount of searching pushes the listener's own playlists out.
    pub(super) kept_library: HashMap<String, u64>,
    pub(super) kept_catalog: HashMap<String, u64>,
    pub(super) kept_tick: u64,
    /// Makes the handles of kept references. New for each account.
    pub(super) handle_salt: std::hash::RandomState,
    /// The library playlists Apple says the listener may edit, by library id.
    pub(super) editable: HashSet<String>,
    /// The ones Apple says the listener may delete.
    pub(super) deletable: HashSet<String>,
    /// What Banana changed in a library playlist a moment ago, by library id.
    pub(super) edits: HashMap<String, RecentEdit>,
    /// The last playlist made here with songs in it.
    pub(super) made: Option<RecentPlaylist>,
    pub(super) jobs: Vec<BrowseJob>,
    /// Bounded background playlist count reads for cards without Apple's count.
    pub(super) counts: Vec<PlaylistCountJob>,
    /// Stable `generation:library-playlist-id` keys whose count was asked for; an opaque card handle changes on
    /// refresh, the library id does not.
    pub(super) count_seen: HashSet<String>,
    /// Counts learned from complete, all-song playlist reads, by the same stable key, so a refreshed page gets its
    /// count without reading the playlist again.
    pub(super) count_values: HashMap<String, u32>,
    /// While set, no count read starts before this instant (rate limit or server refusal backoff).
    pub(super) counts_not_before: Option<Duration>,
    /// The next count page starts no sooner than this (the steady pace); answers are still collected meanwhile.
    pub(super) counts_next_start: Option<Duration>,
    /// Consecutive 429/5xx count failures; grows the shared pause and resets on a successful page.
    pub(super) count_failures: u8,
    /// Inbound ids still waiting for an answer from an active job.
    pub(super) active_ids: HashSet<u32>,
    pub(super) next_handle: u64,
    pub(super) next_scope: u64,
    pub(super) next_collection_id: u64,
    pub(super) total_bytes: usize,
    pub(super) lru_tick: u64,
    pub(super) policy: BrowsePolicy,
    /// An answer with more than one page of songs was too large for the helper, or it held one back.
    pub(super) small_reads: bool,
    /// The artist pages whose album references are still held, oldest first: `(owner, scope)` of each, so only the latest
    /// [`ARTIST_REF_PAGES`] keep theirs.
    pub(super) artist_ref_pages: VecDeque<(BrowseCollectionKey, u64)>,
    /// The references issued for the albums of songs, by catalog album id, and the order they were issued in.
    pub(super) song_albums: HashMap<String, ResourceRef>,
    pub(super) song_album_order: VecDeque<String>,
}

/// How many references of [`DetailTarget::kept`] stay, for the library and for the catalog each; the one unused for the
/// longest goes first. More than the page can show at once, with the sidebar and all the lists it holds.
pub(super) const KEPT_REFS: usize = 4096;

/// How many albums of songs keep a reference; the oldest goes first.
pub(super) const SONG_ALBUM_REFS: usize = 4096;

/// How many artist pages keep the references of their albums (the page keeps as many artists in its own cache).
pub(super) const ARTIST_REF_PAGES: usize = 8;

impl Default for Browse {
    fn default() -> Self {
        Self {
            generation: 0,
            connected: false,
            evidence: None,
            collections: HashMap::new(),
            cursors: HashMap::new(),
            detail_refs: HashMap::new(),
            targets: HashMap::new(),
            kept_library: HashMap::new(),
            kept_catalog: HashMap::new(),
            kept_tick: 0,
            handle_salt: std::hash::RandomState::new(),
            editable: HashSet::new(),
            deletable: HashSet::new(),
            edits: HashMap::new(),
            made: None,
            jobs: Vec::new(),
            counts: Vec::new(),
            count_seen: HashSet::new(),
            count_values: HashMap::new(),
            counts_not_before: None,
            counts_next_start: None,
            count_failures: 0,
            active_ids: HashSet::new(),
            next_handle: 1,
            next_scope: 1,
            next_collection_id: 1,
            total_bytes: 0,
            lru_tick: 0,
            policy: BrowsePolicy::default(),
            small_reads: false,
            artist_ref_pages: VecDeque::new(),
            song_albums: HashMap::new(),
            song_album_order: VecDeque::new(),
        }
    }
}

impl Browse {
    /// Starts the album references of one artist page and retires those of the oldest pages beyond the limit. Returns the
    /// owner and scope the page's references belong to.
    pub(super) fn start_artist_refs(&mut self, artist: &str) -> (BrowseCollectionKey, u64) {
        let owner = BrowseCollectionKey::Tracks(DetailTarget::CatalogArtist(artist.to_owned()));
        let scope = self.scope();
        // Reading the same artist again replaces its page: the older entry would otherwise hold a slot for references the
        // page no longer shows, and push a live artist out early.
        let replaced: Vec<u64> = self
            .artist_ref_pages
            .iter()
            .filter(|(old_owner, _)| *old_owner == owner)
            .map(|(_, old_scope)| *old_scope)
            .collect();
        self.artist_ref_pages
            .retain(|(old_owner, _)| *old_owner != owner);
        for old_scope in replaced {
            self.drop_detail_refs(&owner, old_scope);
        }
        self.artist_ref_pages.push_back((owner.clone(), scope));
        while self.artist_ref_pages.len() > ARTIST_REF_PAGES {
            if let Some((old_owner, old_scope)) = self.artist_ref_pages.pop_front() {
                self.drop_detail_refs(&old_owner, old_scope);
            }
        }
        (owner, scope)
    }

    /// A reference to an album or a shelf of one artist page, owned by it. None while browse is not connected.
    pub(super) fn artist_page_ref(
        &mut self,
        owner: &BrowseCollectionKey,
        scope: u64,
        target: DetailTarget,
    ) -> Option<ResourceRef> {
        if !self.connected {
            return None;
        }
        let handle = self.handle("d");
        let reference = target.reference(&handle);
        self.detail_refs.insert(
            handle,
            DetailRefRecord {
                target,
                generation: self.generation,
                owner: owner.clone(),
                owner_scope: scope,
            },
        );
        Some(reference)
    }

    /// The reference that opens the album of a song. It belongs to no page, so it lasts until the account changes or
    /// [`SONG_ALBUM_REFS`] newer albums have taken its place. None while browse is not connected.
    pub(super) fn song_album_ref(&mut self, album: &str) -> Option<ResourceRef> {
        if !self.connected {
            return None;
        }
        if let Some(reference) = self.song_albums.get(album) {
            return Some(reference.clone());
        }
        while self.song_albums.len() >= SONG_ALBUM_REFS {
            let old = self.song_album_order.pop_front()?;
            if let Some(reference) = self.song_albums.remove(&old) {
                self.detail_refs.remove(&reference.id);
            }
        }
        // Scope 0 is never given to a page, so retiring a page leaves these alone.
        let reference = self.artist_page_ref(
            &BrowseCollectionKey::Recent,
            0,
            DetailTarget::CatalogAlbum(album.to_owned()),
        )?;
        self.song_albums.insert(album.to_owned(), reference.clone());
        self.song_album_order.push_back(album.to_owned());
        Some(reference)
    }

    /// The handle of a kept reference. The same item gets the same one for as long as the account stays, also after its
    /// reference was dropped, so the page finds a playlist again in a fresh list without going by its name. It tells
    /// nothing about Apple's id, because it is a keyed hash with a key that never leaves the worker.
    pub(super) fn kept_handle(&mut self, target: &DetailTarget) -> String {
        use std::hash::BuildHasher;
        let handle = format!("d{:016x}", self.handle_salt.hash_one(target));
        match self.detail_refs.get(&handle) {
            Some(record) if record.target != *target => self.handle("d"),
            _ => handle,
        }
    }

    /// Notes that a kept reference was listed or opened, and drops the one unused for the longest beyond [`KEPT_REFS`].
    pub(super) fn keep_ref(&mut self, handle: &str, target: &DetailTarget) {
        self.kept_tick += 1;
        let kept = match target.reference_kind().0 {
            ResourceNamespace::Library => &mut self.kept_library,
            _ => &mut self.kept_catalog,
        };
        kept.insert(handle.to_owned(), self.kept_tick);
        if kept.len() <= KEPT_REFS {
            return;
        }
        let oldest = kept
            .iter()
            .min_by_key(|(_, used)| **used)
            .map(|(handle, _)| handle.clone());
        if let Some(oldest) = oldest {
            kept.remove(&oldest);
            self.drop_ref(&oldest);
        }
    }

    /// Whether this reference stays when the page that showed it goes.
    fn is_kept(&self, handle: &str) -> bool {
        self.kept_library.contains_key(handle) || self.kept_catalog.contains_key(handle)
    }

    /// Notes that the page used this reference, if it is one that is kept.
    pub(super) fn touch_ref(&mut self, handle: &str) {
        if self.is_kept(handle)
            && let Some(target) = self.detail_refs.get(handle).map(|r| r.target.clone())
        {
            self.keep_ref(handle, &target);
        }
    }

    fn drop_ref(&mut self, handle: &str) {
        if let Some(record) = self.detail_refs.remove(handle)
            && self
                .targets
                .get(&record.target)
                .is_some_and(|h| h == handle)
        {
            self.targets.remove(&record.target);
        }
    }

    pub(super) fn enabled(&self) -> AppleBrowseEnabled {
        if self.connected {
            AppleBrowseEnabled::CONNECTED
        } else {
            AppleBrowseEnabled::NONE
        }
    }

    pub(super) fn handle(&mut self, prefix: &str) -> String {
        let n = self.next_handle;
        self.next_handle += 1;
        format!("{prefix}{n}")
    }

    pub(super) fn scope(&mut self) -> u64 {
        let n = self.next_scope;
        self.next_scope += 1;
        n
    }

    pub(super) fn collection_id(&mut self) -> u64 {
        let n = self.next_collection_id;
        self.next_collection_id += 1;
        n
    }

    pub(super) fn touch(&mut self, key: &BrowseCollectionKey) {
        let tick = self.lru_tick + 1;
        self.lru_tick = tick;
        if let Some(c) = self.collections.get_mut(key) {
            c.last_used = tick;
        }
    }

    /// Drops every cursor, detail reference and page of a collection (its scopes are returned so the caller can tell the
    /// host to retire their allowlist entries).
    pub(super) fn clear_collection(&mut self, key: &BrowseCollectionKey) -> Vec<u64> {
        let Some(mut collection) = self.collections.remove(key) else {
            return Vec::new();
        };
        let mut scopes = Vec::new();
        while let Some(page) = collection.pages.pop_front() {
            scopes.push(page.scope);
            self.total_bytes = self.total_bytes.saturating_sub(page.bytes);
            if let Some(cursor) = &page.next_cursor {
                self.cursors.remove(cursor);
            }
            self.drop_detail_refs(key, page.scope);
        }
        self.cursors.retain(|_, c| &c.key != key);
        self.drop_count_jobs_for_scopes(&scopes);
        scopes
    }

    /// Drops queued count jobs belonging to retired/changed page scopes, forgetting their seen keys when no count was
    /// learned yet so a fresh page can ask once. A refusal-cleared queue keeps its seen keys because it does not pass
    /// through here.
    pub(super) fn drop_count_jobs_for_scopes(&mut self, scopes: &[u64]) {
        let mut dropped = Vec::new();
        self.counts.retain(|job| {
            if scopes.contains(&job.scope) {
                dropped.push(playlist_count_key(job.generation, job.playlist_id.as_str()));
                false
            } else {
                true
            }
        });
        for key in dropped {
            if !self.count_values.contains_key(&key) {
                self.count_seen.remove(&key);
            }
        }
    }

    /// Keeps only count jobs whose scope is live in the current generation, forgetting seen keys of jobs that never
    /// produced a count so a later page can ask again.
    pub(super) fn retain_live_count_jobs(&mut self, generation: u64, live_scopes: &HashSet<u64>) {
        let mut dropped = Vec::new();
        self.counts.retain(|job| {
            if job.generation == generation && live_scopes.contains(&job.scope) {
                true
            } else {
                dropped.push(playlist_count_key(job.generation, job.playlist_id.as_str()));
                false
            }
        });
        for key in dropped {
            if !self.count_values.contains_key(&key) {
                self.count_seen.remove(&key);
            }
        }
    }

    /// The references of [`DetailTarget::lasting`] and [`DetailTarget::kept`] stay. They end with the account.
    pub(super) fn drop_detail_refs(&mut self, owner: &BrowseCollectionKey, owner_scope: u64) {
        let stale: Vec<String> = self
            .detail_refs
            .iter()
            .filter(|(_, r)| &r.owner == owner && r.owner_scope == owner_scope)
            .filter(|(name, r)| !r.target.lasting() && !self.is_kept(name))
            .map(|(name, _)| name.clone())
            .collect();
        for name in stale {
            self.drop_ref(&name);
        }
    }
}
