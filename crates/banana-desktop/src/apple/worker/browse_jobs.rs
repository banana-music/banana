//! Browse jobs: admission, coalescing, scheduling, retries and the browse limits.

use super::*;

impl<P: HelperPort> Worker<P> {
    /// Admits a new browse job into the bounded wait queue before any cursor is consumed or page chain replaced.
    pub(super) fn admit_browse_job(
        &mut self,
        id: u32,
        view: AppleBrowseView,
        detail: Option<ResourceRef>,
        out: &mut Vec<WorkerOut>,
    ) -> bool {
        if self.browse.jobs.len() >= MAX_BROWSE_JOBS {
            out.push(self.browse_failed(id, view, detail, AppleBrowseFailure::Busy));
            return false;
        }
        true
    }

    /// Makes room for `keep` as a new collection under the shared sixteen-collection cap, evicting the least recently
    /// used other collections (with their scopes, cursors and bindings) first.
    pub(super) fn make_room_for_collection(
        &mut self,
        keep: &BrowseCollectionKey,
        out: &mut Vec<WorkerOut>,
    ) {
        while self.browse.collections.len() >= MAX_BROWSE_COLLECTIONS {
            let Some(victim) = self
                .browse
                .collections
                .iter()
                .filter(|(key, _)| *key != keep)
                .min_by_key(|(_, collection)| collection.last_used)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            self.remove_collection(&victim, out);
        }
    }

    /// Joins an identical pending read: same generation, collection, revision, offset and refresh intent. Both the
    /// job table and each job's waiter list are bounded; a coalescing request past either bound gets a correlated Busy
    /// reply and changes no state.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn coalesce_browse(
        &mut self,
        id: u32,
        key: &BrowseCollectionKey,
        generation: u64,
        revision: u64,
        offset: u32,
        refresh: bool,
        view: AppleBrowseView,
        detail: Option<ResourceRef>,
        out: &mut Vec<WorkerOut>,
    ) -> bool {
        if self.browse.jobs.len() >= MAX_BROWSE_JOBS {
            out.push(self.browse_failed(id, view, detail, AppleBrowseFailure::Busy));
            return true;
        }
        let matching = self.browse.jobs.iter().position(|job| {
            job.generation == generation
                && &job.key == key
                && job.revision == revision
                && job.offset == offset
                && job.refresh == refresh
        });
        let Some(index) = matching else {
            return false;
        };
        if self.browse.jobs[index].waiters.len() >= MAX_BROWSE_WAITERS {
            out.push(self.browse_failed(id, view, detail, AppleBrowseFailure::Busy));
            return true;
        }
        if !self.browse.jobs[index]
            .waiters
            .iter()
            .any(|waiter| waiter.id == id)
        {
            self.browse.jobs[index]
                .waiters
                .push(BrowseWaiter { id, detail });
        }
        self.browse.active_ids.insert(id);
        true
    }

    /// Admits and queues a browse job for a first page. Nothing has been consumed or replaced at this point, so a
    /// Busy refusal leaves the worker state untouched.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn enqueue_browse_job(
        &mut self,
        id: u32,
        request: AppleBrowseRequest,
        key: BrowseCollectionKey,
        generation: u64,
        revision: u64,
        offset: u32,
        refresh: bool,
        out: &mut Vec<WorkerOut>,
    ) {
        if !self.admit_browse_job(id, request.view, request.detail.clone(), out) {
            return;
        }
        self.push_browse_job(id, request, key, generation, revision, offset, refresh, out);
    }

    /// Queues an already admitted browse job.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn push_browse_job(
        &mut self,
        id: u32,
        request: AppleBrowseRequest,
        key: BrowseCollectionKey,
        generation: u64,
        revision: u64,
        offset: u32,
        refresh: bool,
        out: &mut Vec<WorkerOut>,
    ) {
        let limit = self.read_limit(&key, offset);
        let scope = self.browse.scope();
        self.browse.active_ids.insert(id);
        let detail = request.detail.clone();
        self.browse.jobs.push(BrowseJob {
            active_id: id,
            waiters: vec![BrowseWaiter { id, detail }],
            template: request,
            refresh,
            generation,
            key,
            revision,
            scope,
            offset,
            limit,
            attempt: 1,
            search_fallback: None,
            held: None,
            pending: None,
            in_flight: false,
            not_before: self.now(),
        });
        self.drive_browse(out);
    }

    /// How many rows to ask for. The first page of an album or a playlist is small, so it shows soon. Whoever goes on gets the
    /// next pages in one answer, as many as the collection has room for: more would push the rows on screen out.
    fn read_limit(&self, key: &BrowseCollectionKey, offset: u32) -> u8 {
        let limit = browse_limit(key);
        let songs = matches!(
            key,
            BrowseCollectionKey::Tracks(
                DetailTarget::LibraryPlaylist(_)
                    | DetailTarget::CatalogPlaylist(_)
                    | DetailTarget::LibraryAlbum(_)
                    | DetailTarget::CatalogAlbum(_)
            )
        );
        if offset == 0 || !songs || self.browse.small_reads {
            return limit;
        }
        let held = (self.browse.collections.get(key)).map_or(0, |held| held.pages.len());
        let room = browse_pages::page_limit(key).saturating_sub(held) * BROWSE_PAGE_ROWS;
        room.clamp(
            usize::from(limit),
            usize::from(apple_json::TRACKS_MAX_LIMIT),
        ) as u8
    }

    /// Starts queued browse jobs while fewer than two are in flight and the shared catalog has at least two of its four
    /// slots free for playback lookups and sign-in evidence. Backoff retries become eligible when `not_before` passes.
    pub(super) fn drive_browse(&mut self, out: &mut Vec<WorkerOut>) {
        loop {
            if self.browse_in_flight() >= MAX_BROWSE_IN_FLIGHT || self.catalog.in_flight() >= 2 {
                break;
            }
            let now = self.now();
            let Some(index) =
                self.browse.jobs.iter().position(|job| {
                    !job.in_flight && job.pending.is_none() && job.not_before <= now
                })
            else {
                break;
            };
            let generation = self.browse.generation;
            let (key, revision, offset, limit, job_generation) = {
                let job = &self.browse.jobs[index];
                (
                    job.key.clone(),
                    job.revision,
                    job.offset,
                    job.limit,
                    job.generation,
                )
            };
            let revision_now = self
                .browse
                .collections
                .get(&key)
                .map(|collection| collection.revision)
                .unwrap_or(0);
            if job_generation != generation || revision_now != revision {
                let job = self.browse.jobs.remove(index);
                self.emit_browse_failures(job, AppleBrowseFailure::Stale, out);
                continue;
            }
            let fallback = self.browse.jobs[index].search_fallback.as_deref();
            match self.submit_browse(&key, offset, limit, fallback) {
                Ok(pending) => {
                    let job = &mut self.browse.jobs[index];
                    job.pending = Some(pending);
                    job.in_flight = true;
                }
                Err(error) => {
                    let job = self.browse.jobs.remove(index);
                    self.browse_retry_or_fail(job, &error, out);
                }
            }
        }
    }

    /// Submits one typed browse read through the single existing catalog drain and correlation.
    pub(super) fn submit_browse(
        &self,
        key: &BrowseCollectionKey,
        offset: u32,
        limit: u8,
        search_fallback: Option<&str>,
    ) -> Result<BrowsePending, CatalogError> {
        match key {
            BrowseCollectionKey::Recommendations => self
                .catalog
                .recommendations(limit, offset, None)
                .map(BrowsePending::Recommendations),
            BrowseCollectionKey::RecommendationShelf(id) => {
                let id = SourceId::new(id.clone()).map_err(|_| CatalogError::InvalidRequest)?;
                self.catalog
                    .recommendation_contents(&id, limit, offset, None)
                    .map(BrowsePending::RecommendationContents)
            }
            BrowseCollectionKey::Recent => self
                .catalog
                .recent_played(limit, offset, None)
                .map(BrowsePending::RecentPlayed),
            BrowseCollectionKey::LibrarySongs => self
                .catalog
                .library_songs(limit, offset, None)
                .map(BrowsePending::LibrarySongs),
            BrowseCollectionKey::LibraryAlbums => self
                .catalog
                .library_albums(limit, offset, None)
                .map(BrowsePending::LibraryAlbums),
            BrowseCollectionKey::LibraryArtists => self
                .catalog
                .library_artists(limit, offset, None)
                .map(BrowsePending::LibraryArtists),
            BrowseCollectionKey::LibraryPlaylists => self
                .catalog
                .library_playlists(limit, offset, None)
                .map(BrowsePending::LibraryPlaylists),
            BrowseCollectionKey::Favorites => self
                .catalog
                .favorite_tracks(limit, offset, None)
                .map(BrowsePending::Tracks),
            BrowseCollectionKey::Tracks(target) => match target {
                DetailTarget::LibraryPlaylist(id) => {
                    let id =
                        LibraryId::new(id.clone()).map_err(|_| CatalogError::InvalidRequest)?;
                    self.catalog
                        .library_playlist_tracks(&id, limit, offset, None)
                        .map(BrowsePending::Tracks)
                }
                DetailTarget::CatalogPlaylist(id) => {
                    let storefront = self
                        .storefront
                        .as_ref()
                        .ok_or(CatalogError::InvalidRequest)?;
                    let id = SourceId::new(id.clone()).map_err(|_| CatalogError::InvalidRequest)?;
                    self.catalog
                        .catalog_playlist_tracks(storefront, &id, limit, offset, None)
                        .map(BrowsePending::Tracks)
                }
                DetailTarget::LibraryAlbum(id) => {
                    let id =
                        LibraryId::new(id.clone()).map_err(|_| CatalogError::InvalidRequest)?;
                    self.catalog
                        .library_album_tracks(&id, limit, offset, None)
                        .map(BrowsePending::Tracks)
                }
                DetailTarget::CatalogAlbum(id) => {
                    let storefront = self
                        .storefront
                        .as_ref()
                        .ok_or(CatalogError::InvalidRequest)?;
                    let id = SourceId::new(id.clone()).map_err(|_| CatalogError::InvalidRequest)?;
                    self.catalog
                        .catalog_album_tracks(storefront, &id, limit, offset, None)
                        .map(BrowsePending::Tracks)
                }
                DetailTarget::LibraryArtist(id) => {
                    let id =
                        LibraryId::new(id.clone()).map_err(|_| CatalogError::InvalidRequest)?;
                    self.catalog
                        .library_artist_albums(&id, limit, offset, None)
                        .map(BrowsePending::LibraryAlbums)
                }
                DetailTarget::ArtistSingles(id) => {
                    let storefront = self
                        .storefront
                        .as_ref()
                        .ok_or(CatalogError::InvalidRequest)?;
                    let id =
                        CatalogId::new(id.clone()).map_err(|_| CatalogError::InvalidRequest)?;
                    self.catalog
                        .catalog_artist_singles(storefront, &id, limit, offset)
                        .map(BrowsePending::RecommendationContents)
                }
                DetailTarget::ArtistAppearsOn(id) => {
                    let storefront = self
                        .storefront
                        .as_ref()
                        .ok_or(CatalogError::InvalidRequest)?;
                    let id =
                        CatalogId::new(id.clone()).map_err(|_| CatalogError::InvalidRequest)?;
                    self.catalog
                        .catalog_artist_appears_on(storefront, &id, limit, offset)
                        .map(BrowsePending::RecommendationContents)
                }
                DetailTarget::RecommendationGroup(_)
                | DetailTarget::CatalogArtist(_)
                | DetailTarget::SearchShelf(_)
                | DetailTarget::Genre(_)
                | DetailTarget::Station(_) => Err(CatalogError::InvalidRequest),
            },
            BrowseCollectionKey::Search(term) => {
                let storefront = self
                    .storefront
                    .as_ref()
                    .ok_or(CatalogError::InvalidRequest)?;
                self.catalog
                    .search_catalog(storefront, search_fallback.unwrap_or(term), limit)
                    .map(BrowsePending::Search)
            }
            BrowseCollectionKey::Genres => {
                let storefront = self
                    .storefront
                    .as_ref()
                    .ok_or(CatalogError::InvalidRequest)?;
                self.catalog
                    .genres(storefront, limit, offset, None)
                    .map(BrowsePending::Genres)
            }
            BrowseCollectionKey::Charts(genre) => {
                let storefront = self
                    .storefront
                    .as_ref()
                    .ok_or(CatalogError::InvalidRequest)?;
                let genre = match genre {
                    Some(id) => {
                        Some(SourceId::new(id.clone()).map_err(|_| CatalogError::InvalidRequest)?)
                    }
                    None => None,
                };
                self.catalog
                    .charts(storefront, genre.as_ref(), limit, offset, None)
                    .map(BrowsePending::Tracks)
            }
        }
    }

    /// Collects finished browse reads. A completion only counts while its generation, active request id and collection
    /// revision still match; a late answer after a timeout, refresh or account change is retired silently.
    pub(super) fn settle_browse(&mut self, out: &mut Vec<WorkerOut>) {
        let now = self.now();
        let mut index = 0;
        while index < self.browse.jobs.len() {
            let job = &self.browse.jobs[index];
            let outcome = job
                .pending
                .as_ref()
                .and_then(BrowsePending::try_result)
                .or_else(|| {
                    // The page goes out without the artists when their read takes too long.
                    let (_, until) = job.held.as_ref()?;
                    (now >= *until).then(|| Ok(BrowseOutcome::Headings(Vec::new())))
                });
            let Some(result) = outcome else {
                index += 1;
                continue;
            };
            let mut job = self.browse.jobs.remove(index);
            job.pending = None;
            job.in_flight = false;
            self.complete_browse_job(job, result, out);
        }
    }

    pub(super) fn complete_browse_job(
        &mut self,
        mut job: BrowseJob,
        result: Result<BrowseOutcome, CatalogError>,
        out: &mut Vec<WorkerOut>,
    ) {
        let now = self.now();
        let generation = self.browse.generation;
        let revision_matches = match job.revision {
            0 => !self.browse.collections.contains_key(&job.key),
            revision => self
                .browse
                .collections
                .get(&job.key)
                .is_some_and(|collection| collection.revision == revision),
        };
        if job.generation != generation
            || !self.browse.active_ids.contains(&job.active_id)
            || !revision_matches
        {
            // Stale completion: visible state, cache, allowlists and artwork stay untouched.
            return;
        }
        if let Ok(BrowseOutcome::Search(page)) = &result
            && page.songs.is_empty()
            && page.artists.is_empty()
            && page.albums.is_empty()
            && page.playlists.is_empty()
            && page.unplayable == 0
            && page.malformed == 0
            && job.search_fallback.is_none()
            && let BrowseCollectionKey::Search(term) = &job.key
            && let Some(word) = search_seed(term)
        {
            // Keep the original query as the cache key and let the UI rank the wider results against it.
            job.search_fallback = Some(word.to_owned());
            self.browse.jobs.push(job);
            return;
        }
        let result = if let Some((page, _)) = job.held.take() {
            // The headings are an extra: whatever became of their read, the page goes out.
            let artists = match result {
                Ok(BrowseOutcome::Headings(artists)) => artists,
                Ok(_) => Vec::new(),
                Err(error) => {
                    out.push(WorkerOut::Log(format!(
                        "apple shelf artists failed: {}",
                        error_name(&error)
                    )));
                    Vec::new()
                }
            };
            Ok(BrowseOutcome::Recommendations(*page, artists))
        } else {
            match result {
                Ok(BrowseOutcome::Recommendations(page, _)) => {
                    let Some(pending) = self.read_shelf_artists(&page) else {
                        let outcome = BrowseOutcome::Recommendations(page, Vec::new());
                        self.browse_commit(job, outcome, &[], out, now);
                        return;
                    };
                    job.pending = Some(BrowsePending::Headings(pending));
                    job.in_flight = true;
                    job.held = Some((Box::new(page), now + SHELF_ARTIST_WAIT));
                    self.browse.jobs.push(job);
                    return;
                }
                result => result,
            }
        };
        // Apple answers "not found" for a view that has nothing in it: this artist has nothing there.
        let result = match result {
            Err(CatalogError::NotFound)
                if job.offset == 0
                    && matches!(
                        job.key,
                        BrowseCollectionKey::Tracks(
                            DetailTarget::ArtistSingles(_) | DetailTarget::ArtistAppearsOn(_)
                        )
                    ) =>
            {
                Ok(BrowseOutcome::Mixed(BrowsePage {
                    items: Vec::new(),
                    unplayable: 0,
                    unsupported: 0,
                    malformed: 0,
                    next_offset: None,
                }))
            }
            result => result,
        };
        match result {
            Err(error) => self.browse_retry_or_fail(job, &error, out),
            Ok(BrowseOutcome::Tracks(page))
                if job.key == BrowseCollectionKey::Favorites
                    || page.tracks.len() > BROWSE_PAGE_ROWS =>
            {
                self.commit_tracks(job, page, out, now);
            }
            Ok(outcome) => self.browse_commit(job, outcome, &[], out, now),
        }
    }

    /// Asks for the artists that the shelf titles of a page name. None when they name nothing, or it cannot be asked now.
    fn read_shelf_artists(&self, page: &RecommendationsPage) -> Option<Pending<Vec<ShelfArtist>>> {
        let mut ids: Vec<CatalogId> = Vec::new();
        for id in page.groups.iter().filter_map(|g| g.title_content.as_ref()) {
            if !ids.contains(id) && ids.len() < MAX_LOOKUP_IDS {
                ids.push(id.clone());
            }
        }
        self.catalog.artists(self.storefront.as_ref()?, &ids).ok()
    }

    /// Bounded retry with backoff and jitter for 429 and transient failures (at most two retries, one for a timeout or a
    /// refusal of the account). Anything else, or the last failed attempt, answers every waiter with a closed error code.
    pub(super) fn browse_retry_or_fail(
        &mut self,
        mut job: BrowseJob,
        error: &CatalogError,
        out: &mut Vec<WorkerOut>,
    ) {
        // A page too large for the helper, or withheld by its credential filter, is asked for again at the same offset
        // in smaller pages: a library page of 25 big items, or one item the filter refuses, no longer fails the whole
        // section. Bounded by BROWSE_MIN_LIMIT, so it ends after three smaller asks.
        if matches!(
            error,
            CatalogError::ResponseTooLarge | CatalogError::ResponseFiltered
        ) && job.limit > BROWSE_MIN_LIMIT
        {
            // The next pages of the other lists are then asked for in small ones from the start.
            self.browse.small_reads |= usize::from(job.limit) > BROWSE_PAGE_ROWS;
            job.limit = smaller_browse_limit(job.limit);
            job.in_flight = false;
            job.pending = None;
            job.not_before = self.now();
            out.push(WorkerOut::Log(format!(
                "apple browse page too large or filtered, asking for {} rows",
                job.limit
            )));
            self.browse.jobs.push(job);
            return;
        }
        let max_attempts = self.browse.policy.max_attempts.max(1);
        // A read that already used the helper's whole request time gets one more try, not two: two further timeouts
        // would outlast the page's own wait for the answer.
        // A refusal can be a passing one too, but asking on would only be refused again: one more try.
        let max_attempts = if *error == CatalogError::Timeout || is_refusal(error) {
            max_attempts.min(2)
        } else {
            max_attempts
        };
        if (browse_retryable(error) || is_refusal(error)) && job.attempt < max_attempts {
            job.attempt += 1;
            job.in_flight = false;
            job.pending = None;
            job.not_before = self.now()
                + browse_backoff(
                    self.browse.policy.retry_base,
                    job.attempt,
                    *error == CatalogError::RateLimited,
                    job.active_id,
                    job.generation,
                );
            self.browse.jobs.push(job);
            return;
        }
        // Names only, for the local log: which read failed and the closed catalog reason, never a URL, id or token.
        out.push(WorkerOut::Log(format!(
            "apple browse {} failed: {}{} (attempt {})",
            browse_key_name(&job.key),
            error_name(error),
            match error {
                CatalogError::Status(status) => format!(" {status}"),
                _ => String::new(),
            },
            job.attempt
        )));
        // The helper answers "not found" when no playlist is marked as the account's favorites.
        let code = match (&job.key, error) {
            (BrowseCollectionKey::Favorites, CatalogError::NotFound) => {
                AppleBrowseFailure::FavoritesUnavailable
            }
            _ => map_browse_error(error),
        };
        self.emit_browse_failures(job, code, out);
        if is_refusal(error) {
            self.recheck_sign_in(out);
        }
    }
}

/// One wider lookup after an empty phrase search. Prefer the longest word and break ties independently of query order.
fn search_seed(term: &str) -> Option<&str> {
    let words = term.split_whitespace();
    words.clone().nth(1)?;
    words
        .map(|word| word.trim_matches(|ch: char| !ch.is_alphanumeric()))
        .filter(|word| word.chars().filter(|ch| ch.is_alphanumeric()).count() >= 3)
        .max_by_key(|word| (word.chars().count(), *word))
}

/// How long a page of shelves waits for the artists its titles name.
pub(crate) const SHELF_ARTIST_WAIT: Duration = Duration::from_secs(2);

/// The smallest page a too large or filtered browse answer is asked for again in.
pub(crate) const BROWSE_MIN_LIMIT: u8 = 5;

/// The next smaller page size after a too large or filtered answer: 25, then 10, then 5.
pub(super) fn smaller_browse_limit(limit: u8) -> u8 {
    if usize::from(limit) > BROWSE_PAGE_ROWS {
        BROWSE_PAGE_ROWS as u8
    } else if limit > 10 {
        10
    } else {
        BROWSE_MIN_LIMIT.min(limit)
    }
}

/// The collection a browse read belongs to, by name only, for the local log.
pub(super) fn browse_key_name(key: &BrowseCollectionKey) -> &'static str {
    match key {
        BrowseCollectionKey::Recommendations => "recommendations",
        BrowseCollectionKey::RecommendationShelf(_) => "recommendation shelf",
        BrowseCollectionKey::Recent => "recent",
        BrowseCollectionKey::LibrarySongs => "library songs",
        BrowseCollectionKey::LibraryAlbums => "library albums",
        BrowseCollectionKey::LibraryArtists => "library artists",
        BrowseCollectionKey::LibraryPlaylists => "library playlists",
        BrowseCollectionKey::Tracks(DetailTarget::ArtistSingles(_)) => "artist singles",
        BrowseCollectionKey::Tracks(DetailTarget::ArtistAppearsOn(_)) => "artist appears on",
        BrowseCollectionKey::Favorites => "favorites",
        BrowseCollectionKey::Tracks(_) => "tracks",
        BrowseCollectionKey::Search(_) => "search",
        BrowseCollectionKey::Genres => "genres",
        BrowseCollectionKey::Charts(_) => "charts",
    }
}

/// Page size for one collection: the shared default of 25, clamped to each endpoint's own limit.
pub(super) fn browse_limit(key: &BrowseCollectionKey) -> u8 {
    let rows = BROWSE_PAGE_ROWS as u8;
    match key {
        BrowseCollectionKey::Recommendations => apple_json::RECOMMENDATIONS_LIMIT.min(rows),
        BrowseCollectionKey::RecommendationShelf(_) => {
            apple_json::RECOMMENDATION_CONTENTS_LIMIT.min(rows)
        }
        BrowseCollectionKey::Recent => apple_json::RECENT_PLAYED_LIMIT.min(rows),
        BrowseCollectionKey::LibrarySongs => apple_json::LIBRARY_SONGS_LIMIT.min(rows),
        BrowseCollectionKey::LibraryAlbums => apple_json::LIBRARY_ALBUMS_LIMIT.min(rows),
        BrowseCollectionKey::LibraryArtists => apple_json::LIBRARY_ARTISTS_LIMIT.min(rows),
        BrowseCollectionKey::LibraryPlaylists => apple_json::LIBRARY_PLAYLISTS_LIMIT.min(rows),
        // Read whole, so in Apple's largest pages; `commit_tracks` cuts them to the page's size.
        BrowseCollectionKey::Favorites => apple_json::TRACKS_MAX_LIMIT,
        BrowseCollectionKey::Tracks(_) => apple_json::TRACKS_DEFAULT_LIMIT.min(rows),
        BrowseCollectionKey::Search(_) => apple_json::SEARCH_LIMIT,
        BrowseCollectionKey::Genres => apple_json::GENRES_LIMIT.min(rows),
        BrowseCollectionKey::Charts(_) => apple_json::CHARTS_MAX_LIMIT.min(rows),
    }
}

/// A failure asking again after a short backoff can fix: 429 and transient helper, timeout and server failures.
pub(super) fn browse_retryable(error: &CatalogError) -> bool {
    matches!(
        error,
        CatalogError::RateLimited
            | CatalogError::Timeout
            | CatalogError::Server
            | CatalogError::Status(_)
            | CatalogError::Failed
            | CatalogError::NotReady
            | CatalogError::Unwritable
            | CatalogError::TooManyInFlight
            | CatalogError::Busy
    )
}

/// Apple refused the token or the sign-in. It can do so in passing, as right after a restart of the helper.
pub(super) fn is_refusal(error: &CatalogError) -> bool {
    matches!(error, CatalogError::Unauthorized | CatalogError::Forbidden)
}

/// Maps a catalog failure to the closed code set the page sees. No raw helper text leaves the worker.
pub(super) fn map_browse_error(error: &CatalogError) -> AppleBrowseFailure {
    match error {
        CatalogError::Timeout => AppleBrowseFailure::Timeout,
        CatalogError::TooManyInFlight
        | CatalogError::Busy
        | CatalogError::RateLimited
        | CatalogError::Server => AppleBrowseFailure::Busy,
        // Apple answered and said no: that is not the listener's connection.
        CatalogError::Status(_) => AppleBrowseFailure::Unavailable,
        CatalogError::NotReady
        | CatalogError::Unwritable
        | CatalogError::Stopped
        | CatalogError::Failed
        | CatalogError::Helper(_) => AppleBrowseFailure::Offline,
        CatalogError::Forbidden => AppleBrowseFailure::Forbidden,
        CatalogError::Unauthorized => AppleBrowseFailure::Expired,
        CatalogError::NotFound => AppleBrowseFailure::NotFound,
        CatalogError::InvalidRequest | CatalogError::RequestBlocked => {
            AppleBrowseFailure::InvalidRequest
        }
        CatalogError::ResponseFiltered | CatalogError::ResponseTooLarge | CatalogError::Decode => {
            AppleBrowseFailure::Malformed
        }
    }
}

/// Exponential backoff for the given attempt (2 or 3) with deterministic jitter. A rate limit doubles the base delay.
/// The helper protocol exposes no trustworthy retry delay, so the delay is always chosen locally and bounded.
pub(super) fn browse_backoff(
    base: Duration,
    attempt: u8,
    rate_limited: bool,
    active_id: u32,
    generation: u64,
) -> Duration {
    let step = attempt.saturating_sub(2).min(4);
    let mut scale = 1u32 << step;
    if rate_limited {
        scale = scale.saturating_mul(2);
    }
    let delay = base.saturating_mul(scale).min(Duration::from_secs(2));
    let base_ms = delay.as_millis() as u64;
    // SplitMix64 over the request identity gives a stable jitter in [0, base/2].
    let mut x = (u64::from(active_id) << 32)
        ^ generation.wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ u64::from(attempt);
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    let jitter = if base_ms == 0 {
        0
    } else {
        z % (base_ms / 2 + 1)
    };
    delay.saturating_add(Duration::from_millis(jitter))
}
