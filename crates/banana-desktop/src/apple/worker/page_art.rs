//! Covers named on pages: registering page items, telling the page their tokens and states, and its demand.

use super::*;

/// The search answers and artist pages whose pictures stay named: as many as the host holds, eight of each.
pub(super) const MAX_PICTURE_PAGES: usize = 16;

/// One picture of a search answer or an artist page: its place there, whose it is and its address.
#[derive(Clone)]
pub(super) struct PictureRef {
    pub(super) slot: ArtSlot,
    pub(super) item: ArtItem,
    pub(super) source: ArtworkUrl,
}

pub(super) fn millis(time: Duration) -> u32 {
    u32::try_from(time.as_millis()).unwrap_or(u32::MAX)
}

/// A binding as it leaves the worker.
pub(super) fn art_record(binding: ArtBinding) -> ArtRecord {
    ArtRecord {
        token: ArtTokenText::from_bytes(binding.token.bytes()),
        revision: binding.revision,
        state: match binding.state {
            ArtState::Registered => ArtStatus::Registered,
            ArtState::Requested => ArtStatus::Requested,
            ArtState::Deferred => ArtStatus::Deferred,
            ArtState::Ready => ArtStatus::Ready,
            ArtState::Absent => ArtStatus::Absent,
            ArtState::Rejected => ArtStatus::Rejected,
            ArtState::Stale => ArtStatus::Stale,
            ArtState::TransientFailure => ArtStatus::Failed,
        },
        art_url: binding.path,
        retry_ms: binding.retry_after.map(millis),
    }
}

impl<P: HelperPort> Worker<P> {
    /// Queues what the registry needs: new demand, retries whose wait is over, smaller sides, and the covers of queued songs
    /// that only now became known.
    pub(super) fn drive_art_demand(
        &mut self,
        replay: Option<PageArtReplay>,
        out: &mut Vec<WorkerOut>,
    ) {
        let now = self.now();
        if self.art_rows_due && self.storefront.is_some() {
            self.art_rows_due = false;
            self.bind_queue_rows(now);
            self.tell_queue_art(true, out);
        }
        if self.art_registry.take_fresh() {
            if !self.art_queue_tracks.is_empty() {
                self.pin_known_queue_tracks(now);
            }
            self.tell_queue_art(false, out);
        }
        if let Some(replay) = replay {
            self.replay_page_art(replay, out);
        }
        self.art_registry.rearm(now);
        let mut queued = false;
        while let Some((_, url)) = self.art_registry.next_wanted() {
            queued |= self.enqueue_art(url);
        }
        if queued {
            self.finish_art_queue(out);
        }
    }

    // ---------- artwork identity ----------

    pub(super) fn art_item(
        &self,
        namespace: ArtNamespace,
        resource: ArtResource,
        id: &str,
        role: ArtRole,
    ) -> ArtItem {
        ArtItem {
            epoch: self.art_registry.epoch(),
            storefront: match namespace {
                ArtNamespace::Catalog => self.storefront.as_ref().map(|s| s.as_str().to_owned()),
                ArtNamespace::Library => None,
            },
            namespace,
            resource,
            id: id.to_owned(),
            role,
        }
    }

    /// Binds an item to its picture. `url` is the address resolved from `template` for the role of the item.
    pub(super) fn register_art(
        &mut self,
        item: ArtItem,
        template: Option<&ArtworkTemplate>,
        url: Option<ArtworkUrl>,
    ) {
        let image = match (template, url) {
            (_, Some(url)) => Ok((art_source_key(&url), url)),
            (Some(_), None) => Err(ArtState::Rejected),
            (None, None) => Err(ArtState::Absent),
        };
        self.art_registry.register(item, image);
    }

    /// A library row is bound under its library id, also when Apple maps it to a catalog song: its picture can differ.
    pub(super) fn register_track_art(
        &mut self,
        track: &TrackMeta,
        artwork: Option<&ArtworkTemplate>,
    ) -> Option<ArtItem> {
        let (namespace, id) = match (&track.library_id, &track.identity) {
            (Some(id), _) | (None, TrackIdentity::LibraryUpload(id)) => {
                (ArtNamespace::Library, id.as_str())
            }
            (None, TrackIdentity::Catalog(id)) => (ArtNamespace::Catalog, id.as_str()),
            _ => return None,
        };
        let item = self.art_item(namespace, ArtResource::Song, id, ArtRole::Cover);
        self.register_art(item.clone(), artwork, thumb_source(artwork));
        Some(item)
    }

    /// Keeps the picture of every song of an answer before the answer is cut down to tracks.
    pub(super) fn register_songs(&mut self, songs: &[AppleSong]) {
        for song in songs {
            if let (TrackIdentity::Catalog(id), Some(code)) = (&song.track.identity, &song.isrc)
                && banana_host::is_isrc(code)
            {
                self.new_isrcs.push((id.clone(), code.clone()));
            }
            self.register_track_art(&song.track, song.artwork.as_ref());
            for artist in &song.artists {
                self.remember_artist_picture(&artist.id, artist.artwork.as_ref());
            }
        }
    }

    /// The address the player reports for the song now playing, for a song no answer named a picture for.
    pub(super) fn register_playing(&mut self, id: &str, url: &ArtworkUrl) {
        let item = self.art_item(ArtNamespace::Catalog, ArtResource::Song, id, ArtRole::Cover);
        self.art_registry
            .register_if_unbound(item, art_source_key(url), url.clone());
    }

    /// Every picture of an artist answer: the artist's own, the songs', the albums' and the similar artists'.
    pub(super) fn register_artist_page(&mut self, page: &AppleArtist) {
        let catalog = ArtNamespace::Catalog;
        let portrait = self.art_item(
            catalog,
            ArtResource::Artist,
            page.id.as_str(),
            ArtRole::Portrait,
        );
        let artwork = page.artwork.as_ref();
        self.register_art(portrait, artwork, thumb_source(artwork));
        self.remember_artist_picture(&page.id, artwork);
        for (role, template, size, png) in [
            (ArtRole::Banner, &page.banner, EDITORIAL_BANNER_BOX, false),
            (ArtRole::Logo, &page.logo, EDITORIAL_LOGO_BOX, true),
        ] {
            // An answer without the editorial extension says nothing about these.
            if let Some(template) = template {
                let item = self.art_item(catalog, ArtResource::Artist, page.id.as_str(), role);
                let url = editorial_source(Some(template), size, png);
                self.register_art(item, Some(template), url);
            }
        }
        self.register_songs(&page.songs);
        for album in page.latest.iter().chain(&page.albums) {
            let item = self.art_item(
                catalog,
                ArtResource::Album,
                album.id.as_str(),
                ArtRole::Cover,
            );
            let artwork = album.artwork.as_ref();
            self.register_art(item, artwork, thumb_source(artwork));
        }
        for other in &page.similar {
            let item = self.art_item(
                catalog,
                ArtResource::Artist,
                other.id.as_str(),
                ArtRole::Portrait,
            );
            let artwork = other.artwork.as_ref();
            self.register_art(item, artwork, thumb_source(artwork));
        }
    }

    /// The picture of a browse card, for the targets that are an item of their own.
    pub(super) fn register_card_art(
        &mut self,
        target: &DetailTarget,
        artwork: Option<&ArtworkTemplate>,
    ) -> Option<ArtItem> {
        use ArtNamespace::{Catalog, Library};
        let (namespace, resource, id, role) = match target {
            DetailTarget::LibraryPlaylist(id) => {
                (Library, ArtResource::Playlist, id, ArtRole::Cover)
            }
            DetailTarget::CatalogPlaylist(id) => {
                (Catalog, ArtResource::Playlist, id, ArtRole::Cover)
            }
            DetailTarget::LibraryAlbum(id) => (Library, ArtResource::Album, id, ArtRole::Cover),
            DetailTarget::CatalogAlbum(id) => (Catalog, ArtResource::Album, id, ArtRole::Cover),
            DetailTarget::LibraryArtist(id) => {
                (Library, ArtResource::Artist, id, ArtRole::Portrait)
            }
            DetailTarget::CatalogArtist(id) => {
                (Catalog, ArtResource::Artist, id, ArtRole::Portrait)
            }
            DetailTarget::Station(id) => (Catalog, ArtResource::Station, id, ArtRole::Cover),
            DetailTarget::ArtistSingles(_)
            | DetailTarget::ArtistAppearsOn(_)
            | DetailTarget::RecommendationGroup(_)
            | DetailTarget::SearchShelf(_)
            | DetailTarget::Genre(_) => return None,
        };
        let item = self.art_item(namespace, resource, id, role);
        self.register_art(item.clone(), artwork, thumb_source(artwork));
        Some(item)
    }

    /// Names the cover of each item of one page the host holds. Nothing is downloaded for it: the page asks for the ones it
    /// shows.
    pub(super) fn tell_page_art(
        &mut self,
        scope: Option<u64>,
        page: ArtPage,
        refs: impl IntoIterator<Item = (ArtSlot, ArtItem, ArtworkUrl)>,
        out: &mut Vec<WorkerOut>,
    ) {
        // Without the host's account number yet, every page is told once it comes.
        let Some(account) = self.art_account else {
            return;
        };
        let now = self.now();
        let mut items = Vec::new();
        for (slot, item, source) in refs {
            let known = self
                .art_registry
                .token_of(&item)
                .filter(|token| self.art_registry.has_image(*token));
            let token = known.or_else(|| {
                self.art_registry
                    .register(item, Ok((art_source_key(&source), source)))
            });
            if let Some(token) = token {
                items.push(PageArtBinding {
                    slot,
                    art: art_record(self.art_registry.binding(token, now)),
                });
            }
        }
        if !items.is_empty() {
            out.push(WorkerOut::Event(AppleEvent::PageArt {
                account,
                scope,
                page,
                items,
            }));
        }
    }

    pub(super) fn tell_browse_art(
        &mut self,
        generation: u64,
        collection: CollectionScope,
        scope: u64,
        refs: &[BrowseArtRef],
        out: &mut Vec<WorkerOut>,
    ) {
        let items = refs.iter().map(|art_ref| {
            let slot = ArtSlot::Item {
                key: art_ref.art_key.clone(),
                id: art_ref.resource_id.clone(),
            };
            (slot, art_ref.item.clone(), art_ref.source.clone())
        });
        let page = ArtPage::Browse {
            generation,
            collection,
        };
        self.tell_page_art(Some(scope), page, items, out);
    }

    /// Keeps and names the pictures of a search answer or an artist page.
    pub(super) fn tell_pictures(
        &mut self,
        page: ArtPage,
        refs: Vec<PictureRef>,
        out: &mut Vec<WorkerOut>,
    ) {
        self.picture_pages.retain(|(known, _)| *known != page);
        self.picture_pages.push_back((page.clone(), refs.clone()));
        while self.picture_pages.len() > MAX_PICTURE_PAGES {
            self.picture_pages.pop_front();
        }
        let items = refs
            .into_iter()
            .map(|picture| (picture.slot, picture.item, picture.source));
        self.tell_page_art(None, page, items, out);
    }

    pub(super) fn replay_page_art(&mut self, replay: PageArtReplay, out: &mut Vec<WorkerOut>) {
        // A cover may belong to several pages. Select every matching slot before registration can evict more records.
        let mut pages = Vec::new();
        for record in self.browse.collections.values() {
            for page in &record.pages {
                let refs: Vec<_> = page
                    .art_refs
                    .iter()
                    .filter(|art| self.art_registry.should_replay(&replay, &art.item))
                    .cloned()
                    .collect();
                if !refs.is_empty() {
                    pages.push((record.scope(), page.scope, refs));
                }
            }
        }
        for (collection, scope, refs) in pages {
            self.tell_browse_art(self.browse.generation, collection, scope, &refs, out);
        }
        for index in 0..self.picture_pages.len() {
            let (page, refs) = &self.picture_pages[index];
            let items: Vec<_> = refs
                .iter()
                .filter(|picture| self.art_registry.should_replay(&replay, &picture.item))
                .map(|picture| {
                    (
                        picture.slot.clone(),
                        picture.item.clone(),
                        picture.source.clone(),
                    )
                })
                .collect();
            if !items.is_empty() {
                self.tell_page_art(None, page.clone(), items, out);
            }
        }
    }

    /// The pictures of an artist page, each with its place there.
    pub(super) fn artist_pictures(&self, page: &AppleArtist) -> Vec<PictureRef> {
        let mut pictures = Vec::new();
        let mut add = |role, resource, art_role, id: &CatalogId, source: Option<ArtworkUrl>| {
            if let Some(source) = source {
                pictures.push(PictureRef {
                    slot: ArtSlot::Picture {
                        role,
                        id: id.clone(),
                    },
                    item: self.art_item(ArtNamespace::Catalog, resource, id.as_str(), art_role),
                    source,
                });
            }
        };
        use ArtistArtKind as Kind;
        let artist = ArtResource::Artist;
        add(
            Kind::Artist,
            artist,
            ArtRole::Portrait,
            &page.id,
            thumb_source(page.artwork.as_ref()),
        );
        add(
            Kind::Banner,
            artist,
            ArtRole::Banner,
            &page.id,
            editorial_source(page.banner.as_ref(), EDITORIAL_BANNER_BOX, false),
        );
        add(
            Kind::Logo,
            artist,
            ArtRole::Logo,
            &page.id,
            editorial_source(page.logo.as_ref(), EDITORIAL_LOGO_BOX, true),
        );
        let mut albums = HashSet::new();
        for album in page.latest.iter().chain(&page.albums) {
            // The latest release is mostly one of the albums too: one picture serves both, whichever names it.
            let source = thumb_source(album.artwork.as_ref());
            if source.is_some() && albums.insert(album.id.clone()) {
                add(
                    Kind::Album,
                    ArtResource::Album,
                    ArtRole::Cover,
                    &album.id,
                    source,
                );
            }
        }
        for other in &page.similar {
            add(
                Kind::Similar,
                artist,
                ArtRole::Portrait,
                &other.id,
                thumb_source(other.artwork.as_ref()),
            );
        }
        pictures.extend(self.song_pictures(&page.songs));
        pictures
    }

    pub(super) fn song_pictures(&self, songs: &[AppleSong]) -> Vec<PictureRef> {
        songs
            .iter()
            .filter_map(|song| {
                let TrackIdentity::Catalog(id) = &song.track.identity else {
                    return None;
                };
                Some(PictureRef {
                    slot: ArtSlot::Picture {
                        role: ArtistArtKind::Song,
                        id: id.clone(),
                    },
                    item: self.art_item(
                        ArtNamespace::Catalog,
                        ArtResource::Song,
                        id.as_str(),
                        ArtRole::Cover,
                    ),
                    source: thumb_source(song.artwork.as_ref())?,
                })
            })
            .collect()
    }

    /// Sends on the states that changed for covers somebody needs, a bounded number per turn.
    pub(super) fn tell_art_states(&mut self, out: &mut Vec<WorkerOut>) {
        let Some(account) = self.art_account else {
            return;
        };
        let records: Vec<ArtRecord> = self
            .art_state_updates()
            .into_iter()
            .map(art_record)
            .collect();
        if !records.is_empty() {
            out.push(WorkerOut::Event(AppleEvent::ArtState { account, records }));
        }
    }

    pub(super) fn art_demand(
        &mut self,
        demand: banana_ipc::AppleArtDemand,
        out: &mut Vec<WorkerOut>,
    ) {
        let Some(account) = self.art_account.filter(|known| *known == demand.generation) else {
            return;
        };
        if self.art_subscription != Some(demand.subscription) {
            self.art_subscription = Some(demand.subscription);
            self.art_registry.release_demand();
        }
        let queued: HashSet<ArtToken> = self
            .art_rows
            .iter()
            .filter_map(|(_, token)| *token)
            .collect();
        let add = demand.add.iter().map(|want| {
            let token = ArtToken::from_bytes(want.token.bytes());
            let priority = match want.visibility {
                ArtVisibility::Near => ArtPriority::Prefetch,
                ArtVisibility::Visible if queued.contains(&token) => ArtPriority::QueueVisible,
                ArtVisibility::Visible => ArtPriority::Visible,
            };
            (token, want.revision, priority)
        });
        let batch = ArtDemand {
            sequence: u64::from(demand.sequence),
            add: add.collect(),
            remove: demand
                .remove
                .iter()
                .map(|token| ArtToken::from_bytes(token.bytes()))
                .collect(),
        };
        let reply = self.apply_demand(batch, out);
        // What was taken answers by itself when its state is told; only a refusal has to be said here.
        let retry_ms = reply.retry_after.map(millis);
        let refused = reply.refused.into_iter().map(|token| ArtRecord {
            token: ArtTokenText::from_bytes(token.bytes()),
            revision: 0,
            state: ArtStatus::Deferred,
            art_url: None,
            retry_ms,
        });
        let now = self.now();
        let mut forgotten = Vec::new();
        let records: Vec<ArtRecord> = reply
            .stale
            .into_iter()
            .map(|token| {
                let binding = self.art_registry.binding(token, now);
                if binding.state == ArtState::Stale {
                    forgotten.push(token);
                }
                art_record(binding)
            })
            .chain(refused)
            .collect();
        if !records.is_empty() {
            out.push(WorkerOut::Event(AppleEvent::ArtState { account, records }));
        }
        // A row far down the queue whose record was pushed out gets a new token, and the page asks with that one.
        if !forgotten.is_empty() {
            self.recover_art(&forgotten, out);
        }
    }

    pub(super) fn recover_art(&mut self, forgotten: &[ArtToken], out: &mut Vec<WorkerOut>) {
        self.art_rows_due = true;
        let replay = self.art_registry.page_replay(forgotten);
        self.drive_art_demand(Some(replay), out);
    }

    pub(super) fn art_miss(&mut self, miss: banana_ipc::AppleArtMiss, out: &mut Vec<WorkerOut>) {
        let Some(account) = self.art_account.filter(|known| *known == miss.generation) else {
            return;
        };
        let token = ArtToken::from_bytes(miss.token.bytes());
        let taken = self.report_miss(token, miss.revision, &miss.art_url, out);
        // A report that is out of date, or about a cover nobody needs, is answered with how things stand.
        if !taken || !self.art_registry.is_wanted(token) {
            let record = art_record(self.art_registry.binding(token, self.now()));
            let forgotten = record.state == ArtStatus::Stale;
            out.push(WorkerOut::Event(AppleEvent::ArtState {
                account,
                records: vec![record],
            }));
            // The record was pushed out: whatever still shows the item gets a new token for it.
            if forgotten {
                self.recover_art(&[token], out);
            }
        }
    }

    /// Applies one batch of what a page shows and no longer shows.
    pub(crate) fn apply_demand(
        &mut self,
        demand: ArtDemand,
        out: &mut Vec<WorkerOut>,
    ) -> ArtDemandReply {
        let now = self.now();
        let reply = self.art_registry.apply_demand(demand, now);
        self.drive_art_demand(None, out);
        reply
    }

    /// The page could not show the cover at `path`. `false` when the report is out of date.
    pub(crate) fn report_miss(
        &mut self,
        token: ArtToken,
        revision: u32,
        path: &str,
        out: &mut Vec<WorkerOut>,
    ) -> bool {
        let now = self.now();
        let taken = self.art_registry.report_miss(token, revision, path, now);
        self.drive_art_demand(None, out);
        taken
    }

    /// The covers of leased items whose state changed since the last call, a bounded number at a time.
    pub(crate) fn art_state_updates(&mut self) -> Vec<ArtBinding> {
        let now = self.now();
        self.art_registry.take_updates(now)
    }
}
