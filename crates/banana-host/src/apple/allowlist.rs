//! What the page may name: allowed Apple tracks and artists, browse cover scopes, and the requests still waiting.

use super::*;

impl Router {
    /// Records the art keys of one accepted page, nested shelf items included: each key binds to that row's occurrence
    /// key or that card's opaque reference id for the lifetime of this page scope.
    pub(super) fn remember_browse_art(
        &mut self,
        scope: u64,
        generation: u64,
        collection: &CollectionScope,
        items: &[AppleBrowseItem],
    ) {
        fn collect(
            items: &[AppleBrowseItem],
            keys: &mut HashMap<AppleBrowseArtKey, String>,
            playlists: &mut HashSet<String>,
        ) {
            for item in items {
                match item {
                    AppleBrowseItem::Song(row) => {
                        if let Some(key) = &row.art_key {
                            keys.entry(key.clone())
                                .or_insert_with(|| row.occurrence_key.clone());
                        }
                    }
                    AppleBrowseItem::Card(card) => {
                        if let Some(key) = &card.art_key {
                            keys.entry(key.clone())
                                .or_insert_with(|| card.reference.id.clone());
                        }
                        if card.reference.namespace == ResourceNamespace::Library
                            && card.reference.kind == ResourceKind::Playlist
                        {
                            playlists.insert(card.reference.id.clone());
                        }
                    }
                    AppleBrowseItem::Shelf(shelf) => {
                        if let Some(card) = &shelf.artist
                            && let Some(key) = &card.art_key
                        {
                            keys.entry(key.clone())
                                .or_insert_with(|| card.reference.id.clone());
                        }
                        collect(&shelf.items, keys, playlists);
                    }
                }
            }
        }
        if collection.provider != ResourceProvider::AppleMusic {
            self.apple.browse_art.remove(&scope);
            return;
        }
        let mut keys = HashMap::new();
        let mut playlists = HashSet::new();
        collect(items, &mut keys, &mut playlists);
        self.apple.browse_art.insert(
            scope,
            BrowseArtScope {
                generation,
                collection: collection.clone(),
                keys,
                playlists,
            },
        );
    }

    /// Removes one worker page record from the allowlist and drops its art bindings. A track stays while another live
    /// browse scope or a search or lookup admission still covers it.
    pub(super) fn retire_browse_scope(&mut self, scope: u64) {
        self.apple.browse_art.remove(&scope);
        let Apple {
            allowed,
            allowed_order,
            ..
        } = &mut self.apple;
        allowed.retain(|_, entry| {
            entry.browse_scopes.remove(&scope);
            entry.trusted || !entry.browse_scopes.is_empty()
        });
        allowed_order.retain(|identity| allowed.contains_key(identity));
    }

    /// Removes every browse page origin (any generation) and its art bindings. Tracks admitted by search or lookup stay
    /// allowlisted.
    pub(super) fn retire_all_browse(&mut self) {
        self.apple.browse_art.clear();
        let Apple {
            allowed,
            allowed_order,
            ..
        } = &mut self.apple;
        allowed.retain(|_, entry| {
            entry.browse_scopes.clear();
            entry.trusted
        });
        allowed_order.retain(|identity| allowed.contains_key(identity));
    }

    /// Adds the current Apple entry's artwork to its view.
    pub(crate) fn apple_art(&self, snapshot: &mut QueueSnapshot) {
        let Some((entry, path)) = self.apple.art.as_ref().filter(|_| self.apple.enabled) else {
            return;
        };
        if let QueueSnapshot::Open {
            current: Some(view),
            ..
        } = snapshot
            && view.entry.id == *entry
        {
            view.art_url = Some(path.clone());
        }
    }

    pub(super) fn allow_apple_tracks(&mut self, tracks: impl IntoIterator<Item = TrackMeta>) {
        let apple = &mut self.apple;
        for track in tracks {
            if !matches!(track.identity, TrackIdentity::Catalog(_)) {
                continue;
            }
            let identity = track.identity.clone();
            match apple.allowed.get_mut(&identity) {
                Some(existing) => {
                    // Search or lookup is a trusted admission and is never revoked by browse page retirement.
                    existing.track = track;
                    existing.trusted = true;
                    existing.as_asked = false;
                }
                None => {
                    apple.allowed.insert(
                        identity.clone(),
                        AllowedTrack {
                            track,
                            trusted: true,
                            browse_scopes: HashSet::new(),
                            as_asked: false,
                        },
                    );
                    apple.allowed_order.push_back(identity);
                }
            }
            while apple.allowed_order.len() > APPLE_ALLOWLIST_CAP {
                if let Some(oldest) = apple.allowed_order.pop_front() {
                    apple.allowed.remove(&oldest);
                }
            }
        }
    }

    /// Adds the playable catalog rows of one browse page to the allowlist, recording this page scope as one of the
    /// track's live origins without replacing the page scopes that already cover it.
    pub(super) fn allow_apple_browse_tracks(
        &mut self,
        scope: u64,
        tracks: impl IntoIterator<Item = TrackMeta>,
    ) {
        let apple = &mut self.apple;
        for track in tracks.into_iter().take(MAX_APPLE_RESULTS) {
            if !matches!(track.identity, TrackIdentity::Catalog(_)) {
                continue;
            }
            let identity = track.identity.clone();
            match apple.allowed.get_mut(&identity) {
                Some(existing) => {
                    existing.browse_scopes.insert(scope);
                    if !existing.trusted || existing.as_asked {
                        existing.track = track;
                        existing.as_asked = false;
                    }
                }
                None => {
                    apple.allowed.insert(
                        identity.clone(),
                        AllowedTrack {
                            track,
                            trusted: false,
                            browse_scopes: HashSet::from([scope]),
                            as_asked: false,
                        },
                    );
                    apple.allowed_order.push_back(identity);
                }
            }
            while apple.allowed_order.len() > APPLE_ALLOWLIST_CAP {
                if let Some(oldest) = apple.allowed_order.pop_front() {
                    apple.allowed.remove(&oldest);
                }
            }
        }
    }

    /// Whether a live search has this id; the search is over.
    pub(super) fn take_search_request(&mut self, query_id: u32) -> bool {
        let Some(at) = self
            .apple
            .search_requests
            .iter()
            .position(|known| *known == query_id)
        else {
            return false;
        };
        self.apple.search_requests.remove(at);
        true
    }

    /// The most encoded bytes an artist page may have: one frame.
    pub(super) fn apple_page_cap(&self) -> usize {
        #[cfg(test)]
        if let Some(cap) = self.apple.page_cap {
            return cap;
        }
        MAX_FRAME_BYTES
    }

    /// The artist a live request asked for, and the request is over.
    pub(super) fn take_artist_request(&mut self, request: u32) -> Option<CatalogId> {
        let at = self
            .apple
            .artist_requests
            .iter()
            .position(|(known, _)| *known == request)?;
        self.apple
            .artist_requests
            .remove(at)
            .map(|(_, artist)| artist)
    }

    /// The seed song and credited artist of a live mix request; the request is over.
    pub(super) fn take_mix_request(&mut self, request: u32) -> Option<(CatalogId, CatalogId)> {
        let at = self
            .apple
            .mix_requests
            .iter()
            .position(|(known, _, _)| *known == request)?;
        self.apple
            .mix_requests
            .remove(at)
            .map(|(_, seed, artist)| (seed, artist))
    }

    /// Whether this question to a station still waits for its answer; it is over now.
    pub(super) fn take_station_request(&mut self, request: u32) -> bool {
        let waiting = &mut self.apple.station_requests;
        let at = waiting.iter().position(|known| *known == request);
        at.and_then(|at| waiting.remove(at)).is_some()
    }

    pub(super) fn allow_apple_artist(&mut self, artist: CatalogId) {
        let apple = &mut self.apple;
        apple.artist_turn += 1;
        if let Some(turn) = apple.artists.insert(artist.clone(), apple.artist_turn) {
            apple.artist_order.remove(&turn);
        }
        apple.artist_order.insert(apple.artist_turn, artist);
        while apple.artist_order.len() > APPLE_ARTIST_CAP {
            if let Some((_, oldest)) = apple.artist_order.pop_first() {
                apple.artists.remove(&oldest);
            }
        }
    }

    /// The metadata the router trusts for an Apple identity from the page: only what Apple results gave it.
    pub(crate) fn allowed_apple_track(&self, identity: &TrackIdentity) -> Option<&TrackMeta> {
        self.apple
            .enabled
            .then(|| self.apple.allowed.get(identity).map(|entry| &entry.track))
            .flatten()
    }

    /// The same, but only in Apple's words, never in those of a guest of Listen together.
    pub(crate) fn named_apple_track(&self, identity: &TrackIdentity) -> Option<&TrackMeta> {
        self.allowed_apple_track(identity).filter(|_| {
            self.apple
                .allowed
                .get(identity)
                .is_some_and(|entry| !entry.as_asked)
        })
    }

    pub(crate) fn allow_apple_song_as_asked(&mut self, track: &TrackMeta) {
        self.allow_apple_tracks([track.clone()]);
        if let Some(entry) = self.apple.allowed.get_mut(&track.identity) {
            entry.as_asked = true;
        }
    }
}
