//! Browse requests from the page: starting, serving from the cache and invalidating.

use super::*;

impl<P: HelperPort> Worker<P> {
    // ---------- Apple Music Home and Library browse (slice 2) ----------

    pub(super) fn browse_state_event(&self) -> WorkerOut {
        WorkerOut::Event(AppleEvent::BrowseState {
            generation: self.browse.generation,
            enabled: self.browse.enabled(),
        })
    }

    pub(super) fn browse_failed(
        &self,
        id: u32,
        view: AppleBrowseView,
        detail: Option<ResourceRef>,
        code: AppleBrowseFailure,
    ) -> WorkerOut {
        WorkerOut::Event(AppleEvent::BrowseFailed {
            id,
            generation: self.browse.generation,
            view,
            detail,
            code,
        })
    }

    /// Starts a new account generation: bumps it and drops every read, cursor, detail reference and row binding.
    /// Returns the jobs whose waiters need an answer.
    pub(super) fn reset_browse(&mut self) -> Vec<BrowseJob> {
        // The browse generation mirrors the worker's single account generation; it is advanced by the account
        // transition (sign-out, new sign-in, expired auth, helper replacement), never by a browse read itself.
        self.browse.generation = u64::from(self.account_gen);
        self.browse.connected = false;
        self.browse.evidence = None;
        let jobs = std::mem::take(&mut self.browse.jobs);
        self.browse.counts.clear();
        self.browse.count_seen.clear();
        self.browse.count_values.clear();
        self.browse.counts_not_before = None;
        self.browse.counts_next_start = None;
        self.browse.count_failures = 0;
        // Also clear from browse reset so any reset path drops covers and moves the store epoch; account generation
        // changes do the same in drop_old_account_work even when no browse collection was active.
        self.art.store.clear_thumbs();
        // After an account change the registry is empty already. When a sign-in is only confirmed, what the queue and the
        // pages asked for since it began belongs to this same account: they keep their tokens, and their covers are
        // fetched again.
        let now = self.now();
        self.art_registry.store_cleared(now);
        self.browse.collections.clear();
        self.browse.cursors.clear();
        self.browse.detail_refs.clear();
        self.browse.artist_ref_pages.clear();
        self.browse.song_albums.clear();
        self.browse.song_album_order.clear();
        self.browse.targets.clear();
        self.browse.kept_library.clear();
        self.browse.kept_catalog.clear();
        self.browse.handle_salt = std::hash::RandomState::new();
        self.browse.editable.clear();
        self.browse.deletable.clear();
        self.browse.edits.clear();
        self.browse.made = None;
        self.browse.active_ids.clear();
        self.browse.total_bytes = 0;
        self.browse.small_reads = false;
        jobs
    }

    /// Invalidates reads for the current account (sign-out, authorization loss, helper replacement) and tells the
    /// host the new generation with every collection disabled.
    pub(super) fn invalidate_browse(&mut self, code: AppleBrowseFailure, out: &mut Vec<WorkerOut>) {
        let active = self.browse.connected
            || !self.browse.collections.is_empty()
            || !self.browse.jobs.is_empty()
            || !self.browse.counts.is_empty()
            || !self.browse.detail_refs.is_empty()
            || !self.browse.cursors.is_empty();
        if !active && self.browse.generation != 0 {
            return;
        }
        let jobs = self.reset_browse();
        out.push(self.browse_state_event());
        for job in jobs {
            self.emit_browse_failures(job, code, out);
        }
    }

    /// Answers every waiter of a retired job with the closed code. A job is removed before this is called, so every
    /// waiter still listed in it is answered exactly once with its own original detail reference.
    pub(super) fn emit_browse_failures(
        &mut self,
        job: BrowseJob,
        code: AppleBrowseFailure,
        out: &mut Vec<WorkerOut>,
    ) {
        for waiter in job.waiters {
            self.browse.active_ids.remove(&waiter.id);
            out.push(WorkerOut::Event(AppleEvent::BrowseFailed {
                id: waiter.id,
                generation: self.browse.generation,
                view: job.template.view,
                detail: waiter.detail,
                code,
            }));
        }
    }

    /// Retires every in-flight or queued read of one collection, for example when a refresh replaces its page chain.
    pub(super) fn cancel_jobs_for_key(
        &mut self,
        key: &BrowseCollectionKey,
        code: AppleBrowseFailure,
        out: &mut Vec<WorkerOut>,
    ) {
        let generation = self.browse.generation;
        let jobs = std::mem::take(&mut self.browse.jobs);
        let (matching, kept): (Vec<_>, Vec<_>) = jobs
            .into_iter()
            .partition(|job| &job.key == key && job.generation == generation);
        self.browse.jobs = kept;
        for job in matching {
            self.emit_browse_failures(job, code, out);
        }
    }

    pub(super) fn browse_in_flight(&self) -> usize {
        self.browse.jobs.iter().filter(|job| job.in_flight).count()
    }

    /// One `appleBrowse` request: validates scope, coalesces identical pending reads, applies cooldowns and queues a
    /// bounded job. No upstream path, id or URL from the page is ever used.
    pub(super) fn browse_start(
        &mut self,
        id: u32,
        request: AppleBrowseRequest,
        out: &mut Vec<WorkerOut>,
    ) {
        if request.validate().is_err() {
            out.push(self.browse_failed(
                id,
                request.view,
                request.detail,
                AppleBrowseFailure::InvalidRequest,
            ));
            return;
        }
        if !self.browse.connected {
            out.push(self.browse_failed(
                id,
                request.view,
                request.detail,
                AppleBrowseFailure::NotConnected,
            ));
            return;
        }
        if !self.browse.enabled().is_enabled(request.view) {
            let code = if request.view == AppleBrowseView::Favorites {
                AppleBrowseFailure::FavoritesUnavailable
            } else {
                AppleBrowseFailure::Unavailable
            };
            out.push(self.browse_failed(id, request.view, request.detail, code));
            return;
        }
        let Some(storefront) = self.storefront.clone() else {
            out.push(self.browse_failed(
                id,
                request.view,
                request.detail,
                AppleBrowseFailure::Offline,
            ));
            return;
        };
        let generation = self.browse.generation;
        let mut target: Option<DetailTarget> = None;
        if let Some(detail) = &request.detail {
            if detail.provider != ResourceProvider::AppleMusic {
                // Cross-provider: this adapter only resolves Apple Music references.
                out.push(self.browse_failed(
                    id,
                    request.view,
                    request.detail,
                    AppleBrowseFailure::InvalidRequest,
                ));
                return;
            }
            let Some(record) = self.browse.detail_refs.get(&detail.id) else {
                out.push(self.browse_failed(
                    id,
                    request.view,
                    request.detail,
                    AppleBrowseFailure::NotFound,
                ));
                return;
            };
            if record.generation != generation {
                out.push(self.browse_failed(
                    id,
                    request.view,
                    request.detail,
                    AppleBrowseFailure::NotFound,
                ));
                return;
            }
            // Provider, namespace, kind and handle must all match the reference the worker issued for this target:
            // a playlist reference cannot open album tracks, and a library namespace cannot open a catalog item.
            if record.target.reference(&detail.id) != *detail
                || record.target.view() != request.view
            {
                out.push(self.browse_failed(
                    id,
                    request.view,
                    request.detail,
                    AppleBrowseFailure::InvalidRequest,
                ));
                return;
            }
            // A search page's artist and shelf handles are identities only: no read opens them.
            if !record.target.readable() {
                out.push(self.browse_failed(
                    id,
                    request.view,
                    request.detail,
                    AppleBrowseFailure::InvalidRequest,
                ));
                return;
            }
            target = Some(record.target.clone());
            self.browse.touch_ref(&detail.id);
        }
        if matches!(
            request.view,
            AppleBrowseView::PlaylistTracks
                | AppleBrowseView::AlbumTracks
                | AppleBrowseView::ArtistAlbums
                | AppleBrowseView::ArtistSingles
                | AppleBrowseView::ArtistAppearsOn
        ) && target.is_none()
        {
            out.push(self.browse_failed(
                id,
                request.view,
                request.detail,
                AppleBrowseFailure::InvalidRequest,
            ));
            return;
        }
        let key = match (request.view, &target) {
            (AppleBrowseView::Recommendations, None) => BrowseCollectionKey::Recommendations,
            (AppleBrowseView::Recommendations, Some(DetailTarget::RecommendationGroup(group))) => {
                BrowseCollectionKey::RecommendationShelf(group.clone())
            }
            (AppleBrowseView::Recent, None) => BrowseCollectionKey::Recent,
            (AppleBrowseView::LibrarySongs, None) => BrowseCollectionKey::LibrarySongs,
            (AppleBrowseView::LibraryAlbums, None) => BrowseCollectionKey::LibraryAlbums,
            (AppleBrowseView::LibraryArtists, None) => BrowseCollectionKey::LibraryArtists,
            (AppleBrowseView::LibraryPlaylists, None) => BrowseCollectionKey::LibraryPlaylists,
            (AppleBrowseView::Favorites, None) => BrowseCollectionKey::Favorites,
            (AppleBrowseView::Genres, None) => BrowseCollectionKey::Genres,
            (AppleBrowseView::Charts, None) => BrowseCollectionKey::Charts(None),
            (AppleBrowseView::Charts, Some(DetailTarget::Genre(id))) => {
                BrowseCollectionKey::Charts(Some(id.clone()))
            }
            (AppleBrowseView::Search, None) => match request.query.as_deref() {
                Some(query) => BrowseCollectionKey::Search(search_key(query)),
                None => {
                    out.push(self.browse_failed(
                        id,
                        request.view,
                        request.detail,
                        AppleBrowseFailure::InvalidRequest,
                    ));
                    return;
                }
            },
            (
                AppleBrowseView::PlaylistTracks
                | AppleBrowseView::AlbumTracks
                | AppleBrowseView::ArtistAlbums
                | AppleBrowseView::ArtistSingles
                | AppleBrowseView::ArtistAppearsOn,
                Some(target),
            ) if target.view() == request.view => BrowseCollectionKey::Tracks(target.clone()),
            _ => {
                out.push(self.browse_failed(
                    id,
                    request.view,
                    request.detail,
                    AppleBrowseFailure::InvalidRequest,
                ));
                return;
            }
        };
        let now = self.now();
        // Typing makes many searches: one for an older term that is still waiting its turn (not sent to Apple yet) is
        // answered stale and never sent, so typing cannot queue up reads against Apple's rate limit. A search already
        // sent finishes and is cached.
        if matches!(key, BrowseCollectionKey::Search(_)) {
            let mut index = 0;
            while index < self.browse.jobs.len() {
                let job = &self.browse.jobs[index];
                let older_search = matches!(job.key, BrowseCollectionKey::Search(_))
                    && job.key != key
                    && !job.in_flight
                    && job.pending.is_none();
                if older_search {
                    let job = self.browse.jobs.remove(index);
                    self.emit_browse_failures(job, AppleBrowseFailure::Stale, out);
                } else {
                    index += 1;
                }
            }
        }
        let current_revision = self
            .browse
            .collections
            .get(&key)
            .map(|collection| collection.revision)
            .unwrap_or(0);

        // Load more: the cursor is a one-shot worker-owned handle tied to endpoint, collection, revision, storefront
        // and account generation. Refresh never carries a cursor (checked by `validate`).
        if let Some(cursor_handle) = &request.cursor {
            let Some(cursor) = self.browse.cursors.get(cursor_handle).cloned() else {
                out.push(self.browse_failed(
                    id,
                    request.view,
                    request.detail,
                    AppleBrowseFailure::InvalidRequest,
                ));
                return;
            };
            let Some((collection_revision, last_loaded_at)) = self
                .browse
                .collections
                .get(&key)
                .map(|collection| (collection.revision, collection.last_loaded_at))
            else {
                out.push(self.browse_failed(
                    id,
                    request.view,
                    request.detail,
                    AppleBrowseFailure::InvalidRequest,
                ));
                return;
            };
            if cursor.generation != generation
                || cursor.key != key
                || cursor.revision != collection_revision
                || cursor.storefront != storefront.as_str()
            {
                out.push(self.browse_failed(
                    id,
                    request.view,
                    request.detail,
                    AppleBrowseFailure::InvalidRequest,
                ));
                return;
            }
            if self.coalesce_browse(
                id,
                &key,
                generation,
                collection_revision,
                cursor.offset,
                false,
                request.view,
                request.detail.clone(),
                out,
            ) {
                return;
            }
            if last_loaded_at
                .is_some_and(|at| now.saturating_sub(at) < self.browse.policy.load_more_cooldown)
            {
                // The cursor is not consumed by a cooldown refusal, so the page may ask again later.
                out.push(self.browse_failed(
                    id,
                    request.view,
                    request.detail,
                    AppleBrowseFailure::Busy,
                ));
                return;
            }
            // The successor page may already be cached (for example after returning to the first page): return that
            // page record and its scope instead of fetching it again or appending a duplicate at the same offset.
            let successor_cached = self.browse.collections.get(&key).is_some_and(|collection| {
                collection
                    .pages
                    .iter()
                    .any(|page| page.offset == cursor.offset)
            });
            if successor_cached {
                self.browse.cursors.remove(cursor_handle);
                let served = self.serve_cached_browse_page(
                    id,
                    request.view,
                    request.detail.clone(),
                    &key,
                    cursor.offset,
                    storefront.as_str(),
                    out,
                );
                debug_assert!(served, "the cached successor was found just above");
                return;
            }
            // Admission comes before anything changes: a full wait queue refuses Busy and leaves the handle live.
            // The cursor stays tied to this active read and is consumed only when its successor page is stored, so a
            // terminal retryable failure leaves the owning page's handle usable for another try.
            if !self.admit_browse_job(id, request.view, request.detail.clone(), out) {
                return;
            }
            self.push_browse_job(
                id,
                request,
                key,
                generation,
                collection_revision,
                cursor.offset,
                false,
                out,
            );
            return;
        }

        let stale = self
            .browse
            .collections
            .get(&key)
            .is_some_and(|collection| collection.stale);
        if request.refresh || stale {
            if self.coalesce_browse(
                id,
                &key,
                generation,
                current_revision,
                0,
                true,
                request.view,
                request.detail.clone(),
                out,
            ) {
                return;
            }
            if let Some(collection) = self.browse.collections.get(&key)
                && !stale
                && collection
                    .last_refresh_at
                    .is_some_and(|at| now.saturating_sub(at) < self.browse.policy.refresh_cooldown)
            {
                out.push(self.browse_failed(
                    id,
                    request.view,
                    request.detail,
                    AppleBrowseFailure::Busy,
                ));
                return;
            }
            // Admission comes before any state is replaced: a refused refresh leaves the old page chain, its handles
            // and no empty collection record behind.
            if !self.admit_browse_job(id, request.view, request.detail.clone(), out) {
                return;
            }
            // Refresh replaces only this collection's page chain: every old page handle and page binding of this
            // collection dies, while other collections and the local page stay usable. The collection key stays
            // the same and its revision rises.
            let collection_id = match self.browse.collections.get(&key) {
                Some(collection) => collection.id,
                None => self.browse.collection_id(),
            };
            let old_scopes = self.browse.clear_collection(&key);
            for scope in old_scopes {
                out.push(WorkerOut::Event(AppleEvent::BrowseScopeRetired {
                    generation,
                    scope,
                }));
            }
            self.cancel_jobs_for_key(&key, AppleBrowseFailure::Stale, out);
            // A refresh of a collection that is not cached yet takes a new collection slot, so the same eight
            // collection cap applies as for a first page.
            if !self.browse.collections.contains_key(&key) {
                self.make_room_for_collection(&key, out);
            }
            let revision = current_revision + 1;
            let mut collection = CollectionRecord::new(generation, revision, collection_id);
            collection.last_refresh_at = Some(now);
            collection.last_used = self.browse.lru_tick + 1;
            self.browse.lru_tick += 1;
            self.browse.collections.insert(key.clone(), collection);
            self.push_browse_job(id, request, key, generation, revision, 0, true, out);
            return;
        }

        // A plain first-page request reuses a cached first page without fetching again (Back over a warm cache).
        if self.serve_cached_browse_page(
            id,
            request.view,
            request.detail.clone(),
            &key,
            0,
            storefront.as_str(),
            out,
        ) {
            return;
        }
        if self.coalesce_browse(
            id,
            &key,
            generation,
            current_revision,
            0,
            false,
            request.view,
            request.detail.clone(),
            out,
        ) {
            return;
        }
        self.enqueue_browse_job(
            id,
            request,
            key,
            generation,
            current_revision,
            0,
            false,
            out,
        );
    }

    /// Returns one cached page record for this collection, without fetching it again. Its continuation handle is the
    /// single live handle stored on the page record, so repeated visits reuse it and page eviction removes it with the
    /// page.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn serve_cached_browse_page(
        &mut self,
        id: u32,
        view: AppleBrowseView,
        detail: Option<ResourceRef>,
        key: &BrowseCollectionKey,
        offset: u32,
        storefront: &str,
        out: &mut Vec<WorkerOut>,
    ) -> bool {
        let Some((page, collection_scope)) =
            self.browse.collections.get(key).and_then(|collection| {
                collection
                    .pages
                    .iter()
                    .find(|page| page.offset == offset)
                    .cloned()
                    .map(|page| (page, collection.scope()))
            })
        else {
            return false;
        };
        self.browse.touch(key);
        let next_cursor = self.ensure_page_continuation(key, &collection_scope, offset, storefront);
        let generation = self.browse.generation;
        // A cached page names its artists again: the page may have dropped its songs since it last saw it.
        let mut links = Vec::new();
        let behind = self.songs_behind(key, offset);
        self.browse_artist_links(&page.items, &behind, &mut links);
        out.push(WorkerOut::Event(AppleEvent::BrowsePage {
            id,
            generation,
            scope: page.scope,
            collection: collection_scope.clone(),
            request: AppleBrowseRequest {
                view,
                detail,
                cursor: None,
                refresh: false,
                query: None,
            },
            total: page.total,
            playlist_genre_key: browse_pages::playlist_genre_key(key),
            items: page.items.clone(),
            next_cursor,
        }));
        out.extend(links);
        // The page goes out first. Its keys are unchanged, and its covers are named again as they stand now.
        self.tell_browse_art(
            generation,
            collection_scope.clone(),
            page.scope,
            &page.art_refs,
            out,
        );
        // The first page asked for again also names the covers of the collection's other cached pages, in page order: the
        // page still shows their rows, and a path it knew may be gone from the shared cover list since.
        if offset == 0 {
            let rest: Vec<(u64, Vec<BrowseArtRef>)> = self
                .browse
                .collections
                .get(key)
                .map(|collection| {
                    collection
                        .pages
                        .iter()
                        .filter(|cached| cached.offset != 0)
                        .map(|cached| (cached.scope, cached.art_refs.clone()))
                        .collect()
                })
                .unwrap_or_default();
            for (scope, refs) in rest {
                self.tell_browse_art(generation, collection_scope.clone(), scope, &refs, out);
            }
        }
        if view == AppleBrowseView::LibraryPlaylists {
            self.queue_playlist_counts(generation, collection_scope, page.scope, &page.items, out);
        }
        true
    }

    /// The first songs of the page after this one, when it is cached already.
    fn songs_behind(&self, key: &BrowseCollectionKey, offset: u32) -> Vec<CatalogId> {
        let next = self.browse.collections.get(key).and_then(|collection| {
            let mut later = collection.pages.iter().filter(|page| page.offset > offset);
            later.next()
        });
        next.map(|page| row_songs(&page.items)).unwrap_or_default()
    }

    /// Makes sure a cached page has one live continuation handle for its next page, stored on the page record and in
    /// the cursor table under the same name. A consumed or missing handle is replaced by one that is tracked by the
    /// page, so repeated warm visits do not mint untracked handles and page eviction drops the handle with the page.
    pub(super) fn ensure_page_continuation(
        &mut self,
        key: &BrowseCollectionKey,
        collection_scope: &CollectionScope,
        page_offset: u32,
        storefront: &str,
    ) -> Option<String> {
        let (stored_handle, next_offset) = {
            let collection = self.browse.collections.get(key)?;
            let page = collection
                .pages
                .iter()
                .find(|page| page.offset == page_offset)?;
            (
                page.next_cursor.clone(),
                page.next_offset.filter(|offset| *offset > page.offset),
            )
        };
        let expected_offset = next_offset?;
        let generation = self.browse.generation;
        let revision = collection_scope.revision;
        let stored_live = stored_handle.filter(|handle| {
            self.browse.cursors.get(handle).is_some_and(|cursor| {
                cursor.generation == generation
                    && &cursor.key == key
                    && cursor.revision == revision
                    && cursor.offset == expected_offset
                    && cursor.storefront == storefront
            })
        });
        let handle = if let Some(handle) = stored_live {
            handle
        } else if let Some((existing, _)) = self.browse.cursors.iter().find(|(_, cursor)| {
            cursor.generation == generation
                && &cursor.key == key
                && cursor.revision == revision
                && cursor.offset == expected_offset
                && cursor.storefront == storefront
        }) {
            // Reuse the one live continuation for this next page if one already exists.
            existing.clone()
        } else {
            let handle = self.browse.handle("k");
            self.browse.cursors.insert(
                handle.clone(),
                CursorRecord {
                    generation,
                    key: key.clone(),
                    revision,
                    offset: expected_offset,
                    storefront: storefront.to_owned(),
                },
            );
            handle
        };
        // The page record owns the live handle, so retiring the page removes exactly this handle.
        if let Some(collection) = self.browse.collections.get_mut(key)
            && let Some(page) = collection
                .pages
                .iter_mut()
                .find(|page| page.offset == page_offset)
        {
            page.next_cursor = Some(handle.clone());
        }
        Some(handle)
    }
}
