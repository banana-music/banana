//! Song counts of library playlists, read in the background at a steady pace.

use super::*;

/// A bounded background count read for one library playlist card that came without Apple's trackCount. Reads at most
/// ten 100-track pages and reports a count only when the list is exhausted within that bound. One that Apple says is longer
/// ends after its first page.
pub(crate) const PLAYLIST_COUNT_PAGE_LIMIT: u8 = 100;
pub(crate) const PLAYLIST_COUNT_MAX_PAGES: u8 = 10;
pub(crate) const PLAYLIST_COUNT_MAX_SONGS: u32 = 1000;
pub(crate) const PLAYLIST_COUNT_JOBS: usize = 256;
/// The least time between the starts of two background count pages.
pub(crate) const PLAYLIST_COUNT_PACE: Duration = Duration::from_millis(400);

#[derive(Debug)]
pub(super) struct PlaylistCountJob {
    pub(super) generation: u64,
    pub(super) scope: u64,
    pub(super) collection: CollectionScope,
    pub(super) resource_id: String,
    pub(super) playlist_id: LibraryId,
    pub(super) offset: u32,
    pub(super) pages: u8,
    pub(super) count: u32,
    pub(super) attempt: u8,
    pub(super) pending: Option<Pending<TrackPage>>,
}

impl<P: HelperPort> Worker<P> {
    /// Queues bounded background count reads for library playlist cards that came without Apple's trackCount.
    pub(super) fn queue_playlist_counts(
        &mut self,
        generation: u64,
        collection: CollectionScope,
        scope: u64,
        items: &[AppleBrowseItem],
        out: &mut Vec<WorkerOut>,
    ) {
        if self.browse.counts.len() >= PLAYLIST_COUNT_JOBS {
            return;
        }
        for item in items {
            let AppleBrowseItem::Card(card) = item else {
                continue;
            };
            if card.reference.namespace != ResourceNamespace::Library
                || card.reference.kind != ResourceKind::Playlist
                || card.track_count.is_some()
            {
                continue;
            }
            // The emitted card's reference id is an opaque detail handle; resolve the library playlist id the host
            // asked for from the handle's target record before reading its tracks.
            let playlist_id = self.browse.targets.iter().find_map(|(target, handle)| {
                if handle != &card.reference.id {
                    return None;
                }
                match target {
                    DetailTarget::LibraryPlaylist(id) => LibraryId::new(id.clone()).ok(),
                    _ => None,
                }
            });
            let Some(playlist_id) = playlist_id else {
                continue;
            };
            let key = playlist_count_key(generation, playlist_id.as_str());
            if !self.browse.count_seen.insert(key.clone()) {
                continue;
            }
            if self.browse.counts.len() >= PLAYLIST_COUNT_JOBS {
                self.browse.count_seen.remove(&key);
                break;
            }
            self.browse.counts.push(PlaylistCountJob {
                generation,
                scope,
                collection: collection.clone(),
                resource_id: card.reference.id.clone(),
                playlist_id,
                offset: 0,
                pages: 0,
                count: 0,
                attempt: 0,
                pending: None,
            });
        }
        let _ = out;
    }

    /// Drives background count reads one page at a time, only while the shared catalog has room for playback lookups and
    /// browse reads. A 401/403 refusal clears the queue; a 429/5xx or transient failure pauses every count read with a
    /// growing bounded backoff and retries that job only up to its attempt budget. A job whose page scope is no longer
    /// live is dropped before any read, and a count is reported only when every page held playable songs only: videos,
    /// other unsupported entries and unplayable rows make the total neutral instead of undercounting it as songs.
    pub(super) fn drive_playlist_counts(&mut self, out: &mut Vec<WorkerOut>) {
        let generation = self.browse.generation;
        let live_scopes: HashSet<u64> = self
            .browse
            .collections
            .values()
            .flat_map(|collection| collection.pages.iter().map(|page| page.scope))
            .collect();
        self.browse.retain_live_count_jobs(generation, &live_scopes);
        if self.browse.counts.is_empty() {
            self.browse.counts_not_before = None;
            self.browse.count_failures = 0;
            return;
        }
        if let Some(until) = self.browse.counts_not_before {
            if self.now() < until {
                return;
            }
            self.browse.counts_not_before = None;
        }
        let mut index = 0;
        while index < self.browse.counts.len() {
            let outcome = match &self.browse.counts[index].pending {
                Some(pending) => pending.try_result(),
                None => None,
            };
            let Some(result) = outcome else {
                index += 1;
                continue;
            };
            let mut job = self.browse.counts.remove(index);
            job.pending = None;
            if job.generation != generation || !live_scopes.contains(&job.scope) {
                continue;
            }
            match result {
                Ok(page) => {
                    self.browse.count_failures = 0;
                    if page.unsupported != 0 || page.unplayable != 0 || page.malformed != 0 {
                        continue;
                    }
                    // Apple says it holds more than is ever counted: reading on would end without a number too.
                    if page.total.is_some_and(|all| all > PLAYLIST_COUNT_MAX_SONGS) {
                        continue;
                    }
                    job.offset = job.offset.saturating_add(page.tracks.len() as u32);
                    job.pages = job.pages.saturating_add(1);
                    job.count = job.count.saturating_add(page.tracks.len() as u32);
                    if job.count == 0 || job.count > PLAYLIST_COUNT_MAX_SONGS {
                        continue;
                    }
                    if let Some(next) = page
                        .next_offset
                        .filter(|next| *next > job.offset.saturating_sub(page.tracks.len() as u32))
                    {
                        if job.pages >= PLAYLIST_COUNT_MAX_PAGES {
                            continue;
                        }
                        job.offset = next;
                        self.browse.counts.push(job);
                    } else {
                        self.playlist_count_ready(&job, job.count, out);
                    }
                }
                Err(CatalogError::Unauthorized | CatalogError::Forbidden) => {
                    // Apple refused the account: no queued count may keep asking. count_seen stays so a later reload
                    // in this same generation does not start the same refusals again.
                    self.browse.counts.clear();
                    self.browse.counts_not_before = None;
                    self.browse.count_failures = 0;
                    return;
                }
                Err(error) if is_count_transient(&error) => {
                    // A rate limit or server failure pauses every count read, not just this playlist. The failed job
                    // is retried in place within its own bounded attempts, then dropped; the shared pause grows with
                    // consecutive failures, so a large library cannot turn a refusal into a request burst.
                    self.browse.count_failures = self.browse.count_failures.saturating_add(1);
                    let delay = playlist_count_backoff(
                        self.browse.policy.retry_base,
                        self.browse.count_failures,
                        error == CatalogError::RateLimited,
                    );
                    self.browse.counts_not_before = Some(self.now() + delay);
                    job.attempt = job.attempt.saturating_add(1);
                    if job.attempt < self.browse.policy.max_attempts.max(1) {
                        let at = index.min(self.browse.counts.len());
                        self.browse.counts.insert(at, job);
                    }
                    return;
                }
                Err(_) => {}
            }
        }
        if self.browse.counts.iter().any(|job| job.pending.is_some()) {
            return;
        }
        // Counts are background work: they wait while any page read is queued, backing off or in flight, so a section the
        // listener opened (Library Albums while the sidebar counts its playlists) is never stuck behind them, and they
        // leave the shared catalog room for playback lookups.
        if self.catalog.in_flight() >= 2 || !self.browse.jobs.is_empty() {
            return;
        }
        if self
            .browse
            .counts_next_start
            .is_some_and(|at| self.now() < at)
        {
            return;
        }
        // Drop any job whose page scope retired since the loop above, then start one live job.
        let Some(index) = self
            .browse
            .counts
            .iter()
            .position(|job| job.pending.is_none() && live_scopes.contains(&job.scope))
        else {
            return;
        };
        let job = &mut self.browse.counts[index];
        match (self.catalog).library_playlist_count(&job.playlist_id, job.offset) {
            Ok(pending) => {
                job.pending = Some(pending);
                // Paced: the next count page starts no sooner than this, so a large library is counted at a steady
                // pace instead of back to back against Apple's per-account limits.
                self.browse.counts_next_start = Some(self.now() + self.browse.policy.count_pace);
            }
            Err(_) => {
                self.browse.counts.remove(index);
            }
        }
    }
    /// Records a completed real count on the live cached card and tells the page while its scope is still live.
    pub(super) fn playlist_count_ready(
        &mut self,
        job: &PlaylistCountJob,
        count: u32,
        out: &mut Vec<WorkerOut>,
    ) {
        self.browse.count_values.insert(
            playlist_count_key(job.generation, job.playlist_id.as_str()),
            count,
        );
        let mut scope_live = false;
        for collection in self.browse.collections.values_mut() {
            for page in &mut collection.pages {
                if page.scope != job.scope {
                    continue;
                }
                scope_live = true;
                for item in &mut page.items {
                    if let AppleBrowseItem::Card(card) = item
                        && card.reference.id == job.resource_id
                    {
                        card.track_count = Some(count);
                    }
                }
            }
        }
        if scope_live {
            out.push(WorkerOut::Event(AppleEvent::BrowseMeta {
                generation: job.generation,
                scope: job.scope,
                collection: job.collection.clone(),
                resource_id: job.resource_id.clone(),
                track_count: count,
            }));
        }
    }
}

/// The stable key of one library playlist's count across page refreshes: the library id, never the opaque card handle.
pub(super) fn playlist_count_key(generation: u64, playlist_id: &str) -> String {
    format!("{generation}:{playlist_id}")
}

/// A count read that Apple or the helper could refuse for now: rate limit, server, timeout or helper overload.
pub(super) fn is_count_transient(error: &CatalogError) -> bool {
    matches!(
        error,
        CatalogError::RateLimited
            | CatalogError::Server
            | CatalogError::Status(_)
            | CatalogError::Timeout
            | CatalogError::Failed
            | CatalogError::Busy
            | CatalogError::NotReady
            | CatalogError::Unwritable
            | CatalogError::TooManyInFlight
    )
}

/// Exponential shared pause after a rate-limited or failed count read, capped at two seconds. The first failure waits one
/// base interval; each consecutive failure doubles it, and a 429 doubles it once more.
pub(super) fn playlist_count_backoff(base: Duration, failures: u8, rate_limited: bool) -> Duration {
    let shift = failures.saturating_sub(1).min(8);
    let mut delay = base
        .saturating_mul(1u32 << shift)
        .min(Duration::from_secs(2));
    if rate_limited {
        delay = delay.saturating_mul(2).min(Duration::from_secs(2));
    }
    delay
}
