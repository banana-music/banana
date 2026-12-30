//! Browse answers turned into pages: rows, cards, shelves, and retiring old pages.

use super::*;

/// The collections the page can show in full.
fn is_long_list(key: &BrowseCollectionKey) -> bool {
    matches!(
        key,
        BrowseCollectionKey::Favorites | BrowseCollectionKey::LibrarySongs
    )
}

/// How many page records one collection keeps.
pub(super) fn page_limit(key: &BrowseCollectionKey) -> usize {
    if is_long_list(key) {
        MAX_LONG_LIST_PAGES
    } else {
        MAX_BROWSE_PAGES_PER_COLLECTION
    }
}

impl<P: HelperPort> Worker<P> {
    /// Stores one answer that holds more than a page of songs as pages of [`BROWSE_PAGE_ROWS`] rows. The first one answers
    /// the request; the others wait in the cache, where the cursor of the page before finds them without another read.
    pub(super) fn commit_tracks(
        &mut self,
        job: BrowseJob,
        page: TrackPage,
        out: &mut Vec<WorkerOut>,
        now: Duration,
    ) {
        if job.key == BrowseCollectionKey::Favorites {
            // Numbers only: enough to tell a list that ended from one that was cut off.
            out.push(WorkerOut::Log(format!(
                "apple browse favorites: from {}, {} songs, {} not shown, total {}, next {}",
                job.offset,
                page.tracks.len(),
                page.unplayable + page.unsupported + page.malformed,
                page.total.map_or("unknown".to_owned(), |n| n.to_string()),
                page.next_offset
                    .map_or("none".to_owned(), |n| n.to_string()),
            )));
        }
        let (first, view, generation, key, revision, active_id) = (
            job.offset,
            job.template.view,
            job.generation,
            job.key.clone(),
            job.revision,
            job.active_id,
        );
        // Only the first page is shown now. The songs right behind it may fill up a lookup of artists.
        let behind: Vec<CatalogId> = (page.tracks.iter())
            .skip(BROWSE_PAGE_ROWS)
            .take(MAX_LOOKUP_IDS)
            .filter_map(|track| {
                let track = match track {
                    BrowseTrack::Catalog(song) => &song.track,
                    BrowseTrack::Library(song) => &song.track,
                };
                match &track.identity {
                    TrackIdentity::Catalog(id) => Some(id.clone()),
                    _ => None,
                }
            })
            .collect();
        let (total, next_offset) = (page.total, page.next_offset);
        let mut hidden = (page.unplayable, page.unsupported, page.malformed);
        let mut tracks = page.tracks.into_iter().peekable();
        let (mut job, mut offset) = (Some(job), first);
        loop {
            let rows: Vec<_> = tracks.by_ref().take(BROWSE_PAGE_ROWS).collect();
            let last = tracks.peek().is_none();
            let following = offset.saturating_add(BROWSE_PAGE_ROWS as u32);
            // What is not shown counts for the first page, the one whose size says whether the list ended.
            let (unplayable, unsupported, malformed) = std::mem::take(&mut hidden);
            let part = TrackPage {
                tracks: rows,
                unplayable,
                unsupported,
                malformed,
                next_offset: if last { next_offset } else { Some(following) },
                total,
            };
            let job = job.take().unwrap_or_else(|| BrowseJob {
                active_id,
                waiters: Vec::new(),
                template: AppleBrowseRequest {
                    view,
                    detail: None,
                    cursor: None,
                    refresh: false,
                    query: None,
                },
                refresh: false,
                generation,
                key: key.clone(),
                revision,
                scope: self.browse.scope(),
                offset,
                limit: BROWSE_PAGE_ROWS as u8,
                attempt: 1,
                search_fallback: None,
                held: None,
                pending: None,
                in_flight: false,
                not_before: now,
            });
            self.browse_commit(job, BrowseOutcome::Tracks(part), &behind, out, now);
            if last {
                return;
            }
            offset = following;
        }
    }

    /// Stores one successful page, issues its opaque next cursor, enforces the bounded cache and answers waiters. `behind`
    /// are songs of the same answer that the page shows later.
    pub(super) fn browse_commit(
        &mut self,
        job: BrowseJob,
        outcome: BrowseOutcome,
        behind: &[CatalogId],
        out: &mut Vec<WorkerOut>,
        now: Duration,
    ) {
        if job.revision == 0 && !self.browse.collections.contains_key(&job.key) {
            // Make room for the new collection before it is created.
            self.make_room_for_collection(&job.key, out);
            let id = self.browse.collection_id();
            let mut collection = CollectionRecord::new(job.generation, 1, id);
            collection.last_used = self.browse.lru_tick + 1;
            self.browse.lru_tick += 1;
            self.browse.collections.insert(job.key.clone(), collection);
        }
        let revision = self
            .browse
            .collections
            .get(&job.key)
            .map(|collection| collection.revision)
            .unwrap_or(1);
        let next_offset = outcome_next_offset(&outcome);
        let total = outcome_total(&outcome);
        let hidden = outcome_hidden(&outcome);
        let mut art = BrowseArtCollector::new(job.scope);
        let items = self.browse_items(&job, outcome, &mut art);
        let art_refs = art.refs;
        // After a full page the next link may only be one that could not be read.
        let surely_last =
            items.len() + hidden < usize::from(job.limit) && self.additions_settled(&job.key);
        let mut items = items;
        items.truncate(MAX_APPLE_BROWSE_ROWS);
        // A refreshed library playlist card gets the real count already learned for that library id.
        for item in &mut items {
            let AppleBrowseItem::Card(card) = item else {
                continue;
            };
            if card.track_count.is_some()
                || card.reference.namespace != ResourceNamespace::Library
                || card.reference.kind != ResourceKind::Playlist
            {
                continue;
            }
            let known = self
                .browse
                .detail_refs
                .get(&card.reference.id)
                .and_then(|record| match &record.target {
                    DetailTarget::LibraryPlaylist(id) => self
                        .browse
                        .count_values
                        .get(&playlist_count_key(job.generation, id))
                        .copied(),
                    _ => None,
                });
            if let Some(count) = known {
                card.track_count = Some(count);
            }
        }
        let storefront = self
            .storefront
            .as_ref()
            .map(|storefront| storefront.as_str().to_owned())
            .unwrap_or_default();
        let item_bytes = serde_json::to_vec(&items)
            .map(|bytes| bytes.len())
            .unwrap_or(0);
        // Retained source records are charged too: the page budget covers everything the page record holds, not just
        // the serialized display items.
        let bytes = item_bytes.saturating_add(browse_art_refs_bytes(&art_refs));
        // One page record per offset: a duplicate at the same offset replaces the old record and retires its scope.
        let mut replaced = Vec::new();
        if let Some(collection) = self.browse.collections.get_mut(&job.key) {
            let mut index = 0;
            while index < collection.pages.len() {
                if collection.pages[index].offset == job.offset {
                    if let Some(page) = collection.pages.remove(index) {
                        replaced.push(page);
                    }
                } else {
                    index += 1;
                }
            }
        }
        for page in &replaced {
            self.retire_page(&job.key, page, out);
        }
        if let Some(collection) = self.browse.collections.get_mut(&job.key) {
            collection.pages.push_back(CachedPage {
                offset: job.offset,
                items: items.clone(),
                next_cursor: None,
                next_offset,
                scope: job.scope,
                bytes,
                art_refs: art_refs.clone(),
                total,
            });
            collection.bytes += bytes;
            collection.last_loaded_at = Some(now);
            if matches!(
                job.key,
                BrowseCollectionKey::Tracks(DetailTarget::LibraryPlaylist(_))
            ) {
                collection.order = ListOrder::with_page(
                    collection.order.take(),
                    job.offset,
                    &items,
                    hidden,
                    next_offset,
                    surely_last,
                );
            }
        }
        self.browse.total_bytes += bytes;
        self.browse.touch(&job.key);

        // A bounded number of page records per collection: the oldest page and its cursor and bindings go first.
        loop {
            let overflow = self
                .browse
                .collections
                .get(&job.key)
                .is_some_and(|collection| collection.pages.len() > page_limit(&job.key));
            if !overflow {
                break;
            }
            let popped = self
                .browse
                .collections
                .get_mut(&job.key)
                .and_then(|collection| collection.pages.pop_front());
            if let Some(page) = popped {
                self.retire_page(&job.key, &page, out);
            }
        }
        self.enforce_browse_byte_budget(&job.key, out);

        let collection_scope = self
            .browse
            .collections
            .get(&job.key)
            .map(CollectionRecord::scope)
            .unwrap_or(CollectionScope {
                provider: ResourceProvider::AppleMusic,
                key: String::new(),
                revision,
            });
        let still_cached = self
            .browse
            .collections
            .get(&job.key)
            .is_some_and(|collection| collection.pages.iter().any(|page| page.scope == job.scope));
        // The continuation handle is minted only after the page is safely cached and is stored on the page record,
        // so it is one live handle and page eviction removes it with the page.
        let reply_cursor = if still_cached {
            self.ensure_page_continuation(&job.key, &collection_scope, job.offset, &storefront)
        } else {
            None
        };
        // A load-more that reached a stored page consumes the cursor that led to it. A failed read never reaches
        // here, so its originating cursor stays tied to the still-live owning page and revision for a later retry.
        if let Some(handle) = &job.template.cursor {
            let owned = self.browse.cursors.get(handle).is_some_and(|cursor| {
                cursor.generation == job.generation
                    && cursor.key == job.key
                    && cursor.revision == job.revision
                    && cursor.offset == job.offset
            });
            if owned {
                self.browse.cursors.remove(handle);
            }
        }
        let playlist_genre_key = playlist_genre_key(&job.key);
        let mut delivered = false;
        for waiter in job.waiters {
            if !self.browse.active_ids.remove(&waiter.id) {
                continue;
            }
            delivered = true;
            out.push(WorkerOut::Event(AppleEvent::BrowsePage {
                id: waiter.id,
                generation: job.generation,
                scope: job.scope,
                collection: collection_scope.clone(),
                request: AppleBrowseRequest {
                    view: job.template.view,
                    detail: waiter.detail,
                    cursor: None,
                    refresh: job.refresh,
                    query: None,
                },
                items: items.clone(),
                next_cursor: reply_cursor.clone(),
                total,
                playlist_genre_key: playlist_genre_key.clone(),
            }));
        }
        // After the page, so the host already lists its songs when their artists arrive.
        if delivered {
            self.browse_artist_links(&items, behind, out);
        }
        // Emit the page first, then name its covers. A page that was not kept in the cache has no live scope to bind its
        // art to, so it gets placeholder covers. The covers of a page nobody has seen yet are named when it is served.
        if still_cached && delivered {
            self.tell_browse_art(
                job.generation,
                collection_scope.clone(),
                job.scope,
                &art_refs,
                out,
            );
            if job.template.view == AppleBrowseView::LibraryPlaylists {
                self.queue_playlist_counts(
                    job.generation,
                    collection_scope,
                    job.scope,
                    &items,
                    out,
                );
            }
        }
    }

    /// Drops one evicted page's bytes, cursor and detail references and retires its host allowlist scope.
    pub(super) fn retire_page(
        &mut self,
        key: &BrowseCollectionKey,
        page: &CachedPage,
        out: &mut Vec<WorkerOut>,
    ) {
        self.browse.total_bytes = self.browse.total_bytes.saturating_sub(page.bytes);
        if let Some(collection) = self.browse.collections.get_mut(key) {
            collection.bytes = collection.bytes.saturating_sub(page.bytes);
        }
        if let Some(cursor) = &page.next_cursor {
            self.browse.cursors.remove(cursor);
        }
        self.browse.drop_count_jobs_for_scopes(&[page.scope]);
        self.browse.drop_detail_refs(key, page.scope);
        out.push(WorkerOut::Event(AppleEvent::BrowseScopeRetired {
            generation: self.browse.generation,
            scope: page.scope,
        }));
    }

    /// Removes one collection with every scope, cursor and detail reference it owns, and answers any job still waiting
    /// on it as Stale (eviction must never leave a page request unanswered).
    pub(super) fn remove_collection(
        &mut self,
        key: &BrowseCollectionKey,
        out: &mut Vec<WorkerOut>,
    ) {
        let scopes = self.browse.clear_collection(key);
        for scope in scopes {
            out.push(WorkerOut::Event(AppleEvent::BrowseScopeRetired {
                generation: self.browse.generation,
                scope,
            }));
        }
        self.cancel_jobs_for_key(key, AppleBrowseFailure::Stale, out);
    }

    /// Enforces the shared byte budget by evicting the least recently used pages first. Cursors and bindings go with
    /// their page. A page larger than the whole budget is answered but not cached (no cursor is returned).
    pub(super) fn enforce_browse_byte_budget(
        &mut self,
        keep: &BrowseCollectionKey,
        out: &mut Vec<WorkerOut>,
    ) {
        loop {
            let long_lists: usize = self
                .browse
                .collections
                .iter()
                .filter(|(key, _)| is_long_list(key))
                .map(|(_, collection)| collection.bytes)
                .sum();
            if self.browse.total_bytes.saturating_sub(long_lists) <= BROWSE_CACHE_BYTES {
                break;
            }
            let Some(victim) = self
                .browse
                .collections
                .iter()
                .filter(|(key, collection)| !is_long_list(key) && !collection.pages.is_empty())
                .min_by_key(|(_, collection)| collection.last_used)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            let multi_page = self
                .browse
                .collections
                .get(&victim)
                .is_some_and(|collection| collection.pages.len() > 1);
            if multi_page {
                let popped = self
                    .browse
                    .collections
                    .get_mut(&victim)
                    .and_then(|collection| collection.pages.pop_front());
                if let Some(page) = popped {
                    self.retire_page(&victim, &page, out);
                }
            } else {
                // A single-page collection that is not the page just written may still have older pages; the page
                // just written is only dropped when it alone exceeds the budget.
                let _ = keep;
                self.remove_collection(&victim, out);
            }
        }
    }

    pub(super) fn browse_detail_ref(&mut self, job: &BrowseJob, target: DetailTarget) -> String {
        if let Some(existing) = self.browse.targets.get(&target)
            && let Some(record) = self.browse.detail_refs.get(existing)
            && record.generation == job.generation
            && (target.lasting()
                || target.kept()
                || (record.owner == job.key && record.owner_scope == job.scope))
        {
            let existing = existing.clone();
            self.browse.touch_ref(&existing);
            return existing;
        }
        let reference = if target.kept() {
            self.browse.kept_handle(&target)
        } else {
            self.browse.handle("d")
        };
        self.browse.detail_refs.insert(
            reference.clone(),
            DetailRefRecord {
                target: target.clone(),
                generation: job.generation,
                owner: job.key.clone(),
                owner_scope: job.scope,
            },
        );
        self.browse
            .targets
            .insert(target.clone(), reference.clone());
        if target.kept() {
            self.browse.keep_ref(&reference, &target);
        }
        reference
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn browse_song_row(
        &mut self,
        job: &BrowseJob,
        art: &mut BrowseArtCollector,
        index: &mut usize,
        track: TrackMeta,
        availability: AppleRowAvailability,
        artwork: Option<&ArtworkTemplate>,
    ) -> AppleBrowseItem {
        use banana_ipc::MAX_APPLE_ROW_TEXT_BYTES;
        let item = self.register_track_art(&track, artwork);
        let n = *index;
        *index += 1;
        // Rows carry only bounded display text so a full page always fits one desktop frame.
        let clip = |text: &PlainText| {
            PlainText::sanitize(&bounded_text(text.as_str(), MAX_APPLE_ROW_TEXT_BYTES))
        };
        let track = TrackMeta {
            title: clip(&track.title),
            artist: clip(&track.artist),
            album: track.album.as_ref().map(clip),
            ..track
        };
        let occurrence_key = format!("w{}-{}-{n}", job.generation, job.scope);
        let art_key = art.record(artwork, &occurrence_key, item);
        AppleBrowseItem::Song(AppleBrowseSongRow {
            popular: false,
            genre_names: Vec::new(),
            occurrence_key,
            position: job.offset.saturating_add(n as u32),
            track,
            availability,
            art_key,
            year: None,
            lyric: None,
        })
    }

    /// One album or playlist card: typed reference (provider, namespace, kind, opaque handle), bounded text, an opaque
    /// cover key when Apple supplied a usable artwork template and, for a catalog playlist, Apple's stable catalog id as
    /// non-reference metadata so saved rows can tell same-named playlists apart across refreshes.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn browse_card(
        &mut self,
        job: &BrowseJob,
        art: &mut BrowseArtCollector,
        target: DetailTarget,
        title: &str,
        subtitle: Option<&str>,
        track_count: Option<u32>,
        catalog_id: Option<&str>,
        artwork: Option<&ArtworkTemplate>,
    ) -> AppleBrowseItem {
        let item = self.register_card_art(&target, artwork);
        let handle = self.browse_detail_ref(job, target.clone());
        let art_key = art.record(artwork, &handle, item);
        AppleBrowseItem::Card(AppleBrowseCard {
            reference: target.reference(&handle),
            title: bounded_text(title, MAX_APPLE_CARD_TEXT_BYTES),
            subtitle: subtitle
                .map(|text| bounded_text(text, MAX_APPLE_CARD_TEXT_BYTES))
                .filter(|text| !text.is_empty()),
            track_count,
            catalog_id: catalog_id
                .filter(|id| banana_ipc::is_apple_path_id(id))
                .map(str::to_owned),
            art_key,
            year: None,
            can_add: false,
            can_delete: false,
            mix_line: None,
        })
    }

    /// The card of a library playlist. A missing `canEdit` or `canDelete` counts as no.
    fn library_playlist_card(
        &mut self,
        job: &BrowseJob,
        art: &mut BrowseArtCollector,
        playlist: &LibraryPlaylist,
    ) -> AppleBrowseItem {
        let id = playlist.library_id.as_str();
        let editable = playlist.can_edit == Some(true);
        if editable {
            self.browse.editable.insert(id.to_owned());
        } else {
            self.browse.editable.remove(id);
        }
        let deletable = playlist.can_delete == Some(true);
        if deletable {
            self.browse.deletable.insert(id.to_owned());
        } else {
            self.browse.deletable.remove(id);
        }
        let mut item = self.browse_card(
            job,
            art,
            DetailTarget::LibraryPlaylist(id.to_owned()),
            playlist.title.as_str(),
            playlist.curator.as_ref().map(|curator| curator.as_str()),
            playlist.track_count,
            None,
            playlist.artwork.as_ref(),
        );
        if let AppleBrowseItem::Card(card) = &mut item {
            card.can_add = editable;
            card.can_delete = deletable;
        }
        item
    }

    pub(super) fn library_song_availability(song: &LibrarySong) -> AppleRowAvailability {
        match song.track.identity {
            TrackIdentity::Catalog(_) => AppleRowAvailability::Playable,
            TrackIdentity::LibraryUpload(_) => AppleRowAvailability::UploadOnly,
            _ => AppleRowAvailability::Unavailable,
        }
    }

    pub(super) fn browse_mixed_item(
        &mut self,
        job: &BrowseJob,
        art: &mut BrowseArtCollector,
        item: BrowseItem,
        row_index: &mut usize,
    ) -> Option<AppleBrowseItem> {
        Some(match item {
            BrowseItem::Song(song) => {
                let AppleSong { track, artwork, .. } = song;
                self.browse_song_row(
                    job,
                    art,
                    row_index,
                    track,
                    AppleRowAvailability::Playable,
                    artwork.as_ref(),
                )
            }
            BrowseItem::LibrarySong(song) => {
                let availability = Self::library_song_availability(&song);
                let LibrarySong { track, artwork, .. } = song;
                self.browse_song_row(job, art, row_index, track, availability, artwork.as_ref())
            }
            BrowseItem::Album(album) => {
                // The page leaves out a release it already shows in another shelf, by its catalog id.
                let single = matches!(
                    job.key,
                    BrowseCollectionKey::Tracks(
                        DetailTarget::ArtistSingles(_) | DetailTarget::ArtistAppearsOn(_)
                    )
                );
                let mut card = self.browse_card(
                    job,
                    art,
                    DetailTarget::CatalogAlbum(album.id.as_str().to_owned()),
                    album.title.as_str(),
                    album.artist.as_ref().map(|artist| artist.as_str()),
                    album.track_count,
                    single.then_some(album.id.as_str()),
                    album.artwork.as_ref(),
                );
                if single && let AppleBrowseItem::Card(card) = &mut card {
                    card.year = album.year;
                }
                card
            }
            BrowseItem::LibraryAlbum(album) => self.browse_card(
                job,
                art,
                DetailTarget::LibraryAlbum(album.library_id.as_str().to_owned()),
                album.title.as_str(),
                album.artist.as_ref().map(|artist| artist.as_str()),
                album.track_count,
                None,
                album.artwork.as_ref(),
            ),
            BrowseItem::Playlist(playlist) => {
                let mut card = self.browse_card(
                    job,
                    art,
                    DetailTarget::CatalogPlaylist(playlist.id.as_str().to_owned()),
                    playlist.title.as_str(),
                    playlist.curator.as_ref().map(|curator| curator.as_str()),
                    playlist.track_count,
                    Some(playlist.id.as_str()),
                    playlist.artwork.as_ref(),
                );
                if let AppleBrowseItem::Card(card) = &mut card {
                    card.mix_line = playlist
                        .mix_line
                        .map(|text| bounded_text(text.as_str(), MAX_APPLE_CARD_TEXT_BYTES));
                }
                card
            }
            BrowseItem::LibraryPlaylist(playlist) => {
                self.library_playlist_card(job, art, &playlist)
            }
            BrowseItem::Station(station) => self.browse_card(
                job,
                art,
                DetailTarget::Station(station.id.as_str().to_owned()),
                station.title.as_str(),
                None,
                None,
                None,
                station.artwork.as_ref(),
            ),
        })
    }

    /// Converts one typed read result into bounded IPC rows, cards and shelves. Row keys are scoped to this account
    /// generation and page record; detail references stay opaque. Covers are recorded in display order; an item with no
    /// usable artwork template carries no key.
    pub(super) fn browse_items(
        &mut self,
        job: &BrowseJob,
        outcome: BrowseOutcome,
        art: &mut BrowseArtCollector,
    ) -> Vec<AppleBrowseItem> {
        let mut items = Vec::new();
        let mut row_index = 0usize;
        match outcome {
            BrowseOutcome::Recommendations(page, artists) => {
                for group in page.groups {
                    let target = DetailTarget::RecommendationGroup(group.id.as_str().to_owned());
                    let handle = self.browse_detail_ref(job, target.clone());
                    let mut nested = Vec::new();
                    for item in group.items.into_iter().take(MAX_APPLE_SHELF_ITEMS) {
                        if let Some(item) = self.browse_mixed_item(job, art, item, &mut row_index) {
                            nested.push(item);
                        }
                    }
                    let named = group
                        .title_content
                        .and_then(|id| artists.iter().find(|artist| artist.id == id));
                    let artist = named.and_then(|artist| {
                        let card = self.browse_card(
                            job,
                            art,
                            DetailTarget::CatalogArtist(artist.id.as_str().to_owned()),
                            artist.name.as_str(),
                            None,
                            None,
                            Some(artist.id.as_str()),
                            artist.artwork.as_ref(),
                        );
                        match card {
                            AppleBrowseItem::Card(card) => Some(Box::new(card)),
                            _ => None,
                        }
                    });
                    items.push(AppleBrowseItem::Shelf(AppleBrowseShelf {
                        reference: target.reference(&handle),
                        title: bounded_text(group.title.as_str(), MAX_APPLE_CARD_TEXT_BYTES),
                        artist,
                        items: nested,
                    }));
                    if items.len() >= MAX_APPLE_BROWSE_ROWS {
                        break;
                    }
                }
            }
            // Only ever the second answer of a recommendations read, which goes out with its page.
            BrowseOutcome::Headings(_) => {}
            BrowseOutcome::Mixed(page) => {
                for item in page.items {
                    if items.len() >= MAX_APPLE_BROWSE_ROWS {
                        break;
                    }
                    if let Some(item) = self.browse_mixed_item(job, art, item, &mut row_index) {
                        items.push(item);
                    }
                }
            }
            BrowseOutcome::LibrarySongs(page) => {
                for song in page.songs.into_iter().take(MAX_APPLE_BROWSE_ROWS) {
                    let availability = Self::library_song_availability(&song);
                    let LibrarySong { track, artwork, .. } = song;
                    items.push(self.browse_song_row(
                        job,
                        art,
                        &mut row_index,
                        track,
                        availability,
                        artwork.as_ref(),
                    ));
                }
            }
            BrowseOutcome::LibraryAlbums(page) => {
                for album in page.albums.into_iter().take(MAX_APPLE_BROWSE_ROWS) {
                    items.push(self.browse_card(
                        job,
                        art,
                        DetailTarget::LibraryAlbum(album.library_id.as_str().to_owned()),
                        album.title.as_str(),
                        album.artist.as_ref().map(|artist| artist.as_str()),
                        album.track_count,
                        None,
                        album.artwork.as_ref(),
                    ));
                }
            }
            BrowseOutcome::LibraryArtists(page) => {
                for artist in page.artists.into_iter().take(MAX_APPLE_BROWSE_ROWS) {
                    // Library artists carry artwork only when Apple includes it directly or on the catalog relationship.
                    items.push(self.browse_card(
                        job,
                        art,
                        DetailTarget::LibraryArtist(artist.library_id.as_str().to_owned()),
                        artist.name.as_str(),
                        None,
                        None,
                        None,
                        artist.artwork.as_ref(),
                    ));
                }
            }
            BrowseOutcome::LibraryPlaylists(page) => {
                for playlist in page.playlists.into_iter().take(MAX_APPLE_BROWSE_ROWS) {
                    items.push(self.library_playlist_card(job, art, &playlist));
                }
            }
            BrowseOutcome::Genres(page) => {
                for genre in page.genres.into_iter().take(MAX_APPLE_BROWSE_ROWS) {
                    items.push(self.browse_card(
                        job,
                        art,
                        DetailTarget::Genre(genre.id.as_str().to_owned()),
                        genre.name.as_str(),
                        None,
                        None,
                        None,
                        None,
                    ));
                }
            }
            BrowseOutcome::Search(page) => {
                // Four shelves in a fixed order, each kind in Apple's relevance order; a kind with no results has no
                // shelf. Covers are recorded in display order: songs, artists, albums, playlists.
                let SearchPage {
                    songs,
                    artists,
                    albums,
                    playlists,
                    ..
                } = page;
                let mut song_rows = Vec::new();
                for song in songs.into_iter().take(MAX_APPLE_SEARCH_SHELF_ITEMS) {
                    let AppleSong {
                        track,
                        artwork,
                        year,
                        lyric,
                        ..
                    } = song;
                    let mut row = self.browse_song_row(
                        job,
                        art,
                        &mut row_index,
                        track,
                        AppleRowAvailability::Playable,
                        artwork.as_ref(),
                    );
                    if let AppleBrowseItem::Song(row) = &mut row {
                        row.year = year;
                        row.lyric = lyric;
                    }
                    song_rows.push(row);
                }
                let mut artist_cards = Vec::new();
                for artist in artists.into_iter().take(MAX_APPLE_SEARCH_SHELF_ITEMS) {
                    artist_cards.push(self.browse_card(
                        job,
                        art,
                        DetailTarget::CatalogArtist(artist.id.as_str().to_owned()),
                        artist.name.as_str(),
                        None,
                        None,
                        Some(artist.id.as_str()),
                        artist.artwork.as_ref(),
                    ));
                }
                let mut album_cards = Vec::new();
                for album in albums.into_iter().take(MAX_APPLE_SEARCH_SHELF_ITEMS) {
                    let mut card = self.browse_card(
                        job,
                        art,
                        DetailTarget::CatalogAlbum(album.id.as_str().to_owned()),
                        album.title.as_str(),
                        album.artist.as_ref().map(|artist| artist.as_str()),
                        album.track_count,
                        Some(album.id.as_str()),
                        album.artwork.as_ref(),
                    );
                    if let AppleBrowseItem::Card(card) = &mut card {
                        card.year = album.year.filter(|year| (1000..=2999).contains(year));
                    }
                    album_cards.push(card);
                }
                let mut playlist_cards = Vec::new();
                for playlist in playlists.into_iter().take(MAX_APPLE_SEARCH_SHELF_ITEMS) {
                    playlist_cards.push(self.browse_card(
                        job,
                        art,
                        DetailTarget::CatalogPlaylist(playlist.id.as_str().to_owned()),
                        playlist.title.as_str(),
                        playlist.curator.as_ref().map(|curator| curator.as_str()),
                        playlist.track_count,
                        Some(playlist.id.as_str()),
                        playlist.artwork.as_ref(),
                    ));
                }
                for (kind, title, nested) in [
                    ("songs", "Songs", song_rows),
                    ("artists", "Artists", artist_cards),
                    ("albums", "Albums", album_cards),
                    ("playlists", "Playlists", playlist_cards),
                ] {
                    if nested.is_empty() {
                        continue;
                    }
                    let target = DetailTarget::SearchShelf(kind);
                    let handle = self.browse_detail_ref(job, target.clone());
                    items.push(AppleBrowseItem::Shelf(AppleBrowseShelf {
                        reference: target.reference(&handle),
                        title: title.to_owned(),
                        artist: None,
                        items: nested,
                    }));
                }
            }
            BrowseOutcome::Tracks(page) => {
                let include_genres = matches!(
                    &job.key,
                    BrowseCollectionKey::Tracks(DetailTarget::LibraryPlaylist(_))
                );
                for track in page.tracks.into_iter().take(MAX_APPLE_BROWSE_ROWS) {
                    let popular = matches!(&track, BrowseTrack::Catalog(song) if song.popular);
                    let (track, artwork, availability, genre_names) = match track {
                        BrowseTrack::Catalog(song) => (
                            song.track,
                            song.artwork,
                            AppleRowAvailability::Playable,
                            song.genre_names,
                        ),
                        BrowseTrack::Library(song) => {
                            let availability = Self::library_song_availability(&song);
                            (song.track, song.artwork, availability, song.genre_names)
                        }
                    };
                    let mut row = self.browse_song_row(
                        job,
                        art,
                        &mut row_index,
                        track,
                        availability,
                        artwork.as_ref(),
                    );
                    if include_genres && let AppleBrowseItem::Song(song) = &mut row {
                        song.genre_names = genre_names;
                    }
                    if let AppleBrowseItem::Song(song) = &mut row {
                        song.popular = popular;
                    }
                    items.push(row);
                }
            }
        }
        items
    }
}

/// A bounded copy of display text on a character boundary.
pub(super) fn bounded_text(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_owned();
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

pub(super) fn outcome_next_offset(outcome: &BrowseOutcome) -> Option<u32> {
    match outcome {
        BrowseOutcome::Recommendations(page, _) => page.next_offset,
        BrowseOutcome::Mixed(page) => page.next_offset,
        BrowseOutcome::LibrarySongs(page) => page.next_offset,
        BrowseOutcome::LibraryAlbums(page) => page.next_offset,
        BrowseOutcome::LibraryArtists(page) => page.next_offset,
        BrowseOutcome::LibraryPlaylists(page) => page.next_offset,
        BrowseOutcome::Tracks(page) => page.next_offset,
        BrowseOutcome::Genres(page) => page.next_offset,
        // A search is one page: no continuation.
        BrowseOutcome::Search(_) | BrowseOutcome::Headings(_) => None,
    }
}

/// The entries of a track page that the page does not show.
fn outcome_hidden(outcome: &BrowseOutcome) -> usize {
    match outcome {
        BrowseOutcome::Tracks(page) => {
            page.unplayable
                + page.unsupported
                + page.malformed
                + page.tracks.len().saturating_sub(MAX_APPLE_BROWSE_ROWS)
        }
        _ => 0,
    }
}

pub(super) fn outcome_total(outcome: &BrowseOutcome) -> Option<u32> {
    match outcome {
        BrowseOutcome::LibrarySongs(page) => page.total,
        BrowseOutcome::LibraryAlbums(page) => page.total,
        BrowseOutcome::LibraryArtists(page) => page.total,
        BrowseOutcome::LibraryPlaylists(page) => page.total,
        BrowseOutcome::Tracks(page) => page.total,
        _ => None,
    }
}

pub(super) fn playlist_genre_key(key: &BrowseCollectionKey) -> Option<Box<str>> {
    #[cfg(all(windows, not(test)))]
    if let BrowseCollectionKey::Tracks(DetailTarget::LibraryPlaylist(id)) = key {
        return banana_win32::playlist_genre_key(id).map(String::into_boxed_str);
    }
    #[cfg(target_os = "macos")]
    if let BrowseCollectionKey::Tracks(DetailTarget::LibraryPlaylist(id)) = key {
        return crate::apple::playlist_key::playlist_genre_key(id).map(String::into_boxed_str);
    }
    let _ = key;
    None
}
