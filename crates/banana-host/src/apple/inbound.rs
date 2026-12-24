//! Apple messages from the page: checked against the allowlists and the route state before they reach the worker.

use super::*;

impl Router {
    /// An Apple message from the page. `None` when the route is off, so the caller refuses it as before.
    pub(crate) fn apple_inbound(
        &mut self,
        id: u32,
        message: &banana_ipc::Inbound,
    ) -> Option<Vec<Outbound>> {
        use banana_ipc::Inbound;
        if !self.apple.enabled {
            return None;
        }
        Some(match message {
            Inbound::AppleSignIn { click } => {
                let ready = matches!(self.apple.state, Some((AppleState::SignedOut, _)));
                if ready && self.apple.click.take() == Some(*click) {
                    self.apple.requests.push(AppleRequest::SignIn);
                    self.apple.signing_in = true;
                    return Some(Vec::new());
                }
                let mut out = vec![Outbound::Error {
                    code: IpcError::NotAllowed,
                }];
                // The value stays burned. A click that came after a newer status (a legitimate but late one) would leave
                // the card with no usable value, so it gets a fresh one, a few times per helper status. An accepted attempt
                // under way ends with its own status instead.
                if ready
                    && !self.apple.signing_in
                    && self.apple.click_refreshes < MAX_CLICK_REFRESHES
                {
                    self.apple.click_refreshes += 1;
                    self.apple.click = Some(one_shot());
                    out.extend(self.apple_status());
                }
                out
            }
            // Both get the card's status at once, also when nothing changed: the page waits for one before it turns these
            // buttons on again. The worker's status that follows replaces it.
            Inbound::AppleSignOut => {
                self.apple.requests.push(AppleRequest::SignOut);
                // Saved before the player has done it, so closing Banana now does not lose it.
                self.set_apple_sign_out_owed(true);
                let mut out = self.apple_wipe();
                out.extend(self.apple_status());
                out
            }
            Inbound::AppleRetry => {
                self.apple.requests.push(AppleRequest::Retry);
                self.apple_status().into_iter().collect()
            }
            Inbound::AppleSearch { query } => {
                if query.len() > MAX_QUERY_BYTES {
                    return Some(vec![Outbound::Error {
                        code: IpcError::Bounds,
                    }]);
                }
                if !matches!(self.apple.state, Some((AppleState::Connected, _))) {
                    return Some(vec![Outbound::AppleSearchFailed {
                        query_id: id,
                        code: AppleSearchFailure::AppleUnavailable,
                    }]);
                }
                self.apple.search_requests.push_back(id);
                while self.apple.search_requests.len() > APPLE_SEARCH_REQUESTS {
                    self.apple.search_requests.pop_front();
                }
                self.apple.requests.push(AppleRequest::Search {
                    query_id: id,
                    query: query.clone(),
                });
                Vec::new()
            }
            Inbound::AppleArtist { artist } => {
                // Only an artist this router handed to the page: the same rule as for a catalog track. One it no longer holds
                // (forgotten after the cap) ends the request with its own code, so the page can say so at once.
                if !self.apple.artists.contains_key(artist) {
                    return Some(vec![Outbound::AppleArtistFailed {
                        request: id,
                        code: AppleArtistFailure::NotListed,
                    }]);
                }
                if !matches!(self.apple.state, Some((AppleState::Connected, _))) {
                    return Some(vec![Outbound::AppleArtistFailed {
                        request: id,
                        code: AppleArtistFailure::AppleUnavailable,
                    }]);
                }
                self.allow_apple_artist(artist.clone());
                self.apple.artist_requests.push_back((id, artist.clone()));
                while self.apple.artist_requests.len() > APPLE_ARTIST_REQUESTS {
                    self.apple.artist_requests.pop_front();
                }
                self.apple.requests.push(AppleRequest::Artist {
                    request: id,
                    artist: artist.clone(),
                });
                Vec::new()
            }
            Inbound::AppleArtistPlay { artist } => {
                self.cancel_artist_play();
                if self.apple.artists.contains_key(artist)
                    && matches!(self.apple.state, Some((AppleState::Connected, _)))
                {
                    self.allow_apple_artist(artist.clone());
                    self.apple.artist_play = Some(id);
                    self.apple.requests.push(AppleRequest::ArtistPlay {
                        request: id,
                        artist: artist.clone(),
                    });
                    Vec::new()
                } else {
                    vec![Outbound::AppleArtistPlay {
                        request: id,
                        tracks: Vec::new(),
                        done: true,
                    }]
                }
            }
            Inbound::AppleArtistMotion {
                artist,
                wide,
                still,
            } => {
                let connected = matches!(self.apple.state, Some((AppleState::Connected, _)));
                match artist {
                    Some(artist) if connected && self.apple.artists.contains_key(artist) => {
                        self.apple.artist_motion = Some(id);
                        self.apple.requests.push(AppleRequest::ArtistMotion {
                            request: id,
                            artist: artist.clone(),
                            wide: *wide,
                            still_only: *still,
                        });
                        Vec::new()
                    }
                    _ => {
                        self.apple.artist_motion = None;
                        self.apple.requests.push(AppleRequest::CancelArtistMotion);
                        // An artist this router does not hold has no header; leaving a page needs no answer.
                        artist
                            .as_ref()
                            .map(|_| Outbound::AppleArtistMotion {
                                request: id,
                                still: None,
                                video: None,
                            })
                            .into_iter()
                            .collect()
                    }
                }
            }
            Inbound::AppleMix { seed, artist } => {
                // Seed song and credited artist must both be ids the host already gave the page.
                if !self.apple.artists.contains_key(artist)
                    || !self
                        .apple
                        .allowed
                        .contains_key(&TrackIdentity::Catalog(seed.clone()))
                {
                    return Some(vec![Outbound::AppleMixFailed {
                        request: id,
                        code: AppleMixFailure::NotListed,
                    }]);
                }
                if !matches!(self.apple.state, Some((AppleState::Connected, _))) {
                    return Some(vec![Outbound::AppleMixFailed {
                        request: id,
                        code: AppleMixFailure::AppleUnavailable,
                    }]);
                }
                self.apple
                    .mix_requests
                    .push_back((id, seed.clone(), artist.clone()));
                while self.apple.mix_requests.len() > APPLE_MIX_REQUESTS {
                    self.apple.mix_requests.pop_front();
                }
                self.apple.requests.push(AppleRequest::Mix {
                    request: id,
                    artist: artist.clone(),
                });
                Vec::new()
            }
            Inbound::AppleStation { station } => {
                // The worker knows which references are stations, and answers for one it did not hand out.
                if !matches!(self.apple.state, Some((AppleState::Connected, _))) {
                    return Some(vec![Outbound::AppleStationFailed {
                        request: id,
                        code: AppleMixFailure::AppleUnavailable,
                    }]);
                }
                self.apple.station_requests.push_back(id);
                while self.apple.station_requests.len() > APPLE_STATION_REQUESTS {
                    self.apple.station_requests.pop_front();
                }
                self.apple.requests.push(AppleRequest::Station {
                    request: id,
                    station: station.clone(),
                });
                Vec::new()
            }
            Inbound::AppleFavorite { song } => {
                if let Some(result) = self.write_refused([song.as_str()]) {
                    return Some(vec![Outbound::AppleFavorite {
                        request: id,
                        result,
                    }]);
                }
                self.apple.favorite_requests.push_back(id);
                self.apple.requests.push(AppleRequest::Favorite {
                    request: id,
                    song: song.clone(),
                });
                Vec::new()
            }
            Inbound::AppleLibraryWrite(write) => {
                if let Err(code) = write.validate() {
                    return Some(vec![Outbound::Error { code }]);
                }
                // The worker checks the playlist or album: it issued the reference and knows what the account may edit.
                let refused = self
                    .write_refused(write.songs().iter().map(String::as_str))
                    .or_else(|| match write {
                        // Only an artist this router handed to the page, as when the page opens one.
                        AppleLibraryWrite::FavoriteArtist { artist }
                        | AppleLibraryWrite::UnfavoriteArtist { artist }
                            if !CatalogId::new(artist.as_str())
                                .is_ok_and(|id| self.apple.artists.contains_key(&id)) =>
                        {
                            Some(AppleFavoriteResult::NotListed)
                        }
                        _ => None,
                    });
                if let Some(result) = refused {
                    return Some(vec![Outbound::AppleLibraryWrite {
                        request: id,
                        result,
                    }]);
                }
                self.apple.library_requests.push_back(id);
                self.apple.requests.push(AppleRequest::LibraryWrite {
                    request: id,
                    write: write.clone(),
                });
                Vec::new()
            }
            Inbound::AppleBrowse(request) => {
                if let Err(code) = request.validate() {
                    return Some(vec![Outbound::Error { code }]);
                }
                let generation = self.apple.browse_generation;
                let failure = |code| {
                    vec![Outbound::AppleBrowseFailed {
                        id,
                        provider: ResourceProvider::AppleMusic,
                        generation,
                        view: request.view,
                        detail: request.detail.clone(),
                        code,
                    }]
                };
                if !matches!(self.apple.state, Some((AppleState::Connected, _)))
                    || self.apple.browse_enabled == AppleBrowseEnabled::NONE
                {
                    return Some(failure(AppleBrowseFailure::NotConnected));
                }
                // This adapter owns Apple Music only; another provider's reference is refused as a cross-provider read.
                if request
                    .detail
                    .as_ref()
                    .is_some_and(|detail| detail.provider != ResourceProvider::AppleMusic)
                {
                    return Some(failure(AppleBrowseFailure::InvalidRequest));
                }
                if !self.apple.browse_enabled.is_enabled(request.view) {
                    let code = match request.view {
                        AppleBrowseView::Favorites => AppleBrowseFailure::FavoritesUnavailable,
                        _ => AppleBrowseFailure::Unavailable,
                    };
                    return Some(failure(code));
                }
                self.apple.requests.push(AppleRequest::Browse {
                    id,
                    request: request.clone(),
                });
                Vec::new()
            }
            Inbound::AppleHiResArt { art_url } => {
                // Nothing to answer while Apple Music is not connected: the page keeps the cover it shows.
                if !is_art_path(art_url)
                    || !matches!(self.apple.state, Some((AppleState::Connected, _)))
                {
                    return Some(Vec::new());
                }
                self.apple.hires_requests.push_back((id, art_url.clone()));
                while self.apple.hires_requests.len() > APPLE_HIRES_REQUESTS {
                    self.apple.hires_requests.pop_front();
                }
                self.apple.requests.push(AppleRequest::HiResArt {
                    request: id,
                    path: art_url.clone(),
                });
                Vec::new()
            }
            Inbound::AppleArtDemand(demand) => {
                self.art_demand(demand);
                Vec::new()
            }
            Inbound::AppleArtMiss(miss) => {
                self.art_miss(miss);
                Vec::new()
            }
            _ => return None,
        })
    }

    /// Why a message that changes something in the listener's Apple account is not passed on: only songs this router gave the
    /// page, only while connected, and never more than a few waiting.
    fn write_refused<'a>(
        &self,
        songs: impl IntoIterator<Item = &'a str>,
    ) -> Option<AppleFavoriteResult> {
        let listed = |song: &str| {
            CatalogId::new(song)
                .is_ok_and(|id| self.apple.allowed.contains_key(&TrackIdentity::Catalog(id)))
        };
        if !matches!(self.apple.state, Some((AppleState::Connected, _))) {
            Some(AppleFavoriteResult::AppleUnavailable)
        } else if !songs.into_iter().all(listed) {
            Some(AppleFavoriteResult::NotListed)
        } else if self.apple.favorite_requests.len() + self.apple.library_requests.len()
            >= APPLE_FAVORITE_REQUESTS
        {
            Some(AppleFavoriteResult::AppleBusy)
        } else {
            None
        }
    }
}
