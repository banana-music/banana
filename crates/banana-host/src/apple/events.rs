//! Apple worker events reaching the router: what each one tells the page and what it lets the page name.

use super::*;

impl Router {
    /// Feeds one report from the Apple worker.
    pub fn apple_event(&mut self, event: AppleEvent) -> Vec<Outbound> {
        if !self.apple.enabled {
            // Status only: the card's state, never a Sign in value; everything else stays off.
            return match event {
                AppleEvent::Status { state, reason } if self.apple.status_only => {
                    self.apple.state = Some((state, reason));
                    self.apple.click = None;
                    self.apple_status().into_iter().collect()
                }
                _ => Vec::new(),
            };
        }
        match event {
            AppleEvent::Report(report) => self.report_apple(report),
            AppleEvent::Output { seq, ok } => {
                self.report_web_output(banana_ipc::settings::WebPlayer::AppleMusic, seq, ok)
            }
            AppleEvent::Status { state, reason } => {
                let artist_play = if state != AppleState::Connected {
                    self.apple.artist_play
                } else {
                    None
                };
                if artist_play.is_some() {
                    self.cancel_artist_play();
                }
                let writes = if state != AppleState::Connected {
                    self.end_writes()
                } else {
                    Vec::new()
                };
                self.apple.state = Some((state, reason));
                // Every helper status ends a sign-in attempt and starts the refresh count again.
                self.apple.signing_in = false;
                self.apple.click_refreshes = 0;
                // A new value every time the button may render; an older one is no longer accepted.
                self.apple.click = (state == AppleState::SignedOut).then(one_shot);
                self.apple_status()
                    .into_iter()
                    .chain(writes)
                    .chain(artist_play.map(|request| Outbound::AppleArtistPlay {
                        request,
                        tracks: Vec::new(),
                        done: true,
                    }))
                    .collect()
            }
            AppleEvent::SigningIn => {
                self.apple.state = Some((AppleState::SignedOut, None));
                self.apple.signing_in = true;
                self.apple.click = None;
                self.apple_status().into_iter().collect()
            }
            AppleEvent::SearchResults { query_id, tracks } => {
                // Only the answer to a live search: a late one (after a sign out or an account change) changes nothing.
                if !self.take_search_request(query_id) {
                    return Vec::new();
                }
                let tracks: Vec<TrackMeta> = tracks
                    .into_iter()
                    .filter(|track| matches!(track.identity, TrackIdentity::Catalog(_)))
                    .take(MAX_APPLE_RESULTS)
                    .collect();
                self.allow_apple_tracks(tracks.iter().cloned());
                let ids = tracks
                    .iter()
                    .filter_map(|track| match &track.identity {
                        TrackIdentity::Catalog(id) => Some(id.as_str().to_owned()),
                        _ => None,
                    })
                    .collect();
                // An answer for a search id that is already listed replaces it.
                self.apple
                    .search_art
                    .retain(|(known, _)| *known != query_id);
                self.apple.search_art.push_back((query_id, ids));
                while self.apple.search_art.len() > SEARCH_ART_QUERIES {
                    self.apple.search_art.pop_front();
                }
                vec![Outbound::AppleSearchResults { query_id, tracks }]
            }
            AppleEvent::ArtistPage {
                request,
                artist,
                name,
                songs,
                albums,
                latest,
                similar,
                years,
                play_excluded,
                motion,
                banner,
                singles,
                appears_on,
            } => {
                // Only the answer to a live request: a late one (after a sign out) or one nobody asked for changes nothing.
                let Some(asked) = self.take_artist_request(request) else {
                    return Vec::new();
                };
                // The page of another artist than the one asked for is no answer: it ends the request as not found.
                if asked != artist {
                    return vec![Outbound::AppleArtistFailed {
                        request,
                        code: AppleArtistFailure::NotFound,
                    }];
                }
                let songs: Vec<TrackMeta> = songs
                    .into_iter()
                    .filter(|track| matches!(track.identity, TrackIdentity::Catalog(_)))
                    .take(MAX_APPLE_ARTIST_SONGS)
                    .collect();
                let albums: Vec<AppleAlbum> =
                    albums.into_iter().take(MAX_APPLE_ARTIST_ALBUMS).collect();
                // Similar artists: never the artist itself or one twice, and only as many as one message may carry. Each joins
                // the artists the page may open, so a circle on the page can open it.
                let mut similar_seen = HashSet::new();
                let similar: Vec<AppleSimilarArtist> = similar
                    .into_iter()
                    .filter(|other| {
                        other.id != artist && similar_seen.insert(other.id.as_str().to_owned())
                    })
                    .take(MAX_APPLE_ARTIST_SIMILAR)
                    .collect();
                // A year only goes with a song the page gets, once.
                let mut year_seen = HashSet::new();
                let years: Vec<AppleSongYear> = years
                    .into_iter()
                    .filter(|entry| {
                        songs.iter().any(|track| {
                            matches!(&track.identity, TrackIdentity::Catalog(id) if *id == entry.id)
                        }) && year_seen.insert(entry.id.as_str().to_owned())
                    })
                    .collect();
                // The whole encoded page must fit one frame. What does not is cut, the optional parts first, and what is cut
                // is never allowed, so the page and the allowlist say the same. A page that cannot be made to fit ends the
                // request with a failure that names it, never silently.
                let cap = self.apple_page_cap();
                let Some(Outbound::AppleArtistPage {
                    songs,
                    albums,
                    latest,
                    similar,
                    years,
                    play_excluded,
                    singles,
                    appears_on,
                    ..
                }) = fit_artist_page(
                    Outbound::AppleArtistPage {
                        request,
                        artist: artist.clone(),
                        name: name.clone(),
                        songs,
                        albums,
                        latest: latest.map(|album| *album),
                        similar,
                        years,
                        play_excluded,
                        motion,
                        banner,
                        singles: singles.map(|one| *one),
                        appears_on: appears_on.map(|one| *one),
                    },
                    cap,
                )
                else {
                    return vec![Outbound::AppleArtistFailed {
                        request,
                        code: AppleArtistFailure::AppleUnavailable,
                    }];
                };
                self.allow_apple_tracks(songs.iter().cloned());
                self.allow_apple_artist(artist.clone());
                for other in &similar {
                    self.allow_apple_artist(other.id.clone());
                }
                let mut pictures = HashSet::new();
                pictures.insert((ArtistArtKind::Artist, artist.as_str().to_owned()));
                pictures.insert((ArtistArtKind::Banner, artist.as_str().to_owned()));
                pictures.insert((ArtistArtKind::Logo, artist.as_str().to_owned()));
                pictures.extend(
                    albums
                        .iter()
                        .chain(latest.iter())
                        .map(|a| (ArtistArtKind::Album, a.id.as_str().to_owned())),
                );
                pictures.extend(
                    similar
                        .iter()
                        .map(|a| (ArtistArtKind::Similar, a.id.as_str().to_owned())),
                );
                pictures.extend(songs.iter().filter_map(|track| match &track.identity {
                    TrackIdentity::Catalog(id) => {
                        Some((ArtistArtKind::Song, id.as_str().to_owned()))
                    }
                    _ => None,
                }));
                // An answer for a request id that is already listed replaces it.
                self.apple.artist_art.retain(|(known, _)| *known != request);
                self.apple.artist_art.push_back((request, pictures));
                while self.apple.artist_art.len() > ARTIST_ART_PAGES {
                    self.apple.artist_art.pop_front();
                }
                vec![Outbound::AppleArtistPage {
                    request,
                    artist,
                    name,
                    songs,
                    albums,
                    latest,
                    similar,
                    years,
                    play_excluded,
                    motion,
                    banner,
                    singles,
                    appears_on,
                }]
            }
            AppleEvent::ArtistMotion {
                request,
                still,
                video,
            } => {
                // Only the header the page asked for last; the paths are the app's own routes.
                if self.apple.artist_motion != Some(request)
                    || !still.as_deref().is_none_or(is_art_path)
                    || !video.as_deref().is_none_or(is_media_path)
                {
                    return Vec::new();
                }
                vec![Outbound::AppleArtistMotion {
                    request,
                    still,
                    video,
                }]
            }
            AppleEvent::ArtistFailed { request, failure } => {
                if self.take_artist_request(request).is_none() {
                    return Vec::new();
                }
                vec![Outbound::AppleArtistFailed {
                    request,
                    code: failure,
                }]
            }
            AppleEvent::ArtistPlay {
                request,
                tracks,
                done,
            } => {
                if self.apple.artist_play != Some(request) {
                    return Vec::new();
                }
                if done {
                    self.apple.artist_play = None;
                }
                self.allow_apple_tracks(tracks.iter().cloned());
                vec![Outbound::AppleArtistPlay {
                    request,
                    tracks,
                    done,
                }]
            }
            AppleEvent::MixReady { request, tracks } => {
                let Some((seed, _)) = self.take_mix_request(request) else {
                    return Vec::new();
                };
                // Songs already current or upcoming are dropped so a mix adds something new; the seed song stays first.
                let queued: HashSet<TrackIdentity> = match self.session.snapshot() {
                    QueueSnapshot::Open {
                        current,
                        picks,
                        lane,
                        tail,
                        ..
                    } => current
                        .into_iter()
                        .chain(picks)
                        .chain(lane)
                        .chain(tail)
                        .map(|view| view.entry.track.identity)
                        .filter(|identity| matches!(identity, TrackIdentity::Catalog(_)))
                        .collect(),
                    QueueSnapshot::Locked { .. } => HashSet::new(),
                };
                let mut seen = HashSet::new();
                let mut mix = Vec::new();
                if let Some(track) = self
                    .apple
                    .allowed
                    .get(&TrackIdentity::Catalog(seed))
                    .map(|entry| entry.track.clone())
                {
                    seen.insert(track.identity.clone());
                    mix.push(track);
                }
                for track in tracks {
                    if !matches!(track.identity, TrackIdentity::Catalog(_)) {
                        continue;
                    }
                    if queued.contains(&track.identity) || !seen.insert(track.identity.clone()) {
                        continue;
                    }
                    mix.push(track);
                    if mix.len() >= MAX_APPLE_MIX_TRACKS {
                        break;
                    }
                }
                if mix.is_empty() {
                    return vec![Outbound::AppleMixFailed {
                        request,
                        code: AppleMixFailure::Empty,
                    }];
                }
                self.allow_apple_tracks(mix.iter().cloned());
                vec![Outbound::AppleMix {
                    request,
                    tracks: mix,
                }]
            }
            AppleEvent::MixFailed { request, failure } => {
                if self.take_mix_request(request).is_none() {
                    return Vec::new();
                }
                vec![Outbound::AppleMixFailed {
                    request,
                    code: failure,
                }]
            }
            AppleEvent::StationReady { request, tracks } => {
                if !self.take_station_request(request) {
                    return Vec::new();
                }
                let mut seen = HashSet::new();
                let tracks: Vec<TrackMeta> = tracks
                    .into_iter()
                    .filter(|track| matches!(track.identity, TrackIdentity::Catalog(_)))
                    .filter(|track| seen.insert(track.identity.clone()))
                    .take(MAX_APPLE_STATION_TRACKS)
                    .collect();
                if tracks.is_empty() {
                    return vec![Outbound::AppleStationFailed {
                        request,
                        code: AppleMixFailure::Empty,
                    }];
                }
                self.allow_apple_tracks(tracks.iter().cloned());
                vec![Outbound::AppleStation { request, tracks }]
            }
            AppleEvent::StationFailed { request, failure } => {
                if !self.take_station_request(request) {
                    return Vec::new();
                }
                vec![Outbound::AppleStationFailed {
                    request,
                    code: failure,
                }]
            }
            AppleEvent::Favorite { request, result } => {
                let Some(at) = self
                    .apple
                    .favorite_requests
                    .iter()
                    .position(|waiting| *waiting == request)
                else {
                    return Vec::new();
                };
                self.apple.favorite_requests.remove(at);
                vec![Outbound::AppleFavorite { request, result }]
            }
            AppleEvent::LibraryWrite { request, result } => {
                let Some(at) = self
                    .apple
                    .library_requests
                    .iter()
                    .position(|waiting| *waiting == request)
                else {
                    return Vec::new();
                };
                self.apple.library_requests.remove(at);
                vec![Outbound::AppleLibraryWrite { request, result }]
            }
            AppleEvent::Lyrics { entry, lyrics } => self.finish_apple_lyrics(entry, lyrics),
            AppleEvent::HiResArt {
                request,
                path,
                hires_path,
            } => {
                let Some(at) = self
                    .apple
                    .hires_requests
                    .iter()
                    .position(|(id, asked)| *id == request && *asked == path)
                else {
                    return Vec::new();
                };
                self.apple.hires_requests.remove(at);
                if !is_art_path(&hires_path) {
                    return Vec::new();
                }
                vec![Outbound::AppleHiResArt {
                    request,
                    art_url: path,
                    hires_url: hires_path,
                }]
            }
            AppleEvent::QueueArt { account, items } => self.queue_art_bindings(account, items),
            AppleEvent::PageArt {
                account,
                scope,
                page,
                items,
            } => self.page_art(account, scope, &page, items),
            AppleEvent::ArtState { account, records } => self.art_state(account, records),
            AppleEvent::HiResArtFailed { request } => {
                self.apple.hires_requests.retain(|(id, _)| *id != request);
                Vec::new()
            }
            AppleEvent::TrackArtists(pairs) => {
                let mut tracks = Vec::new();
                for (song, credits) in pairs {
                    if tracks.len() == MAX_APPLE_RESULTS {
                        break;
                    }
                    // Only songs the router handed to the page: the allowlist is the one list of what is known.
                    if !self
                        .apple
                        .allowed
                        .contains_key(&TrackIdentity::Catalog(song.clone()))
                    {
                        continue;
                    }
                    let artists = bounded_credits(credits);
                    let Some(first) = artists.first().map(|a| a.id.clone()) else {
                        continue;
                    };
                    // Every credited artist may be opened from the page, not only the first.
                    for credit in &artists {
                        self.allow_apple_artist(credit.id.clone());
                    }
                    tracks.push(AppleTrackArtist {
                        album: self.apple.song_albums.get(&song).cloned(),
                        id: song,
                        artist: first,
                        artists,
                    });
                }
                // A few songs per message, so the largest credit lists still fit one transport frame.
                tracks
                    .chunks(TRACK_ARTISTS_PER_MESSAGE)
                    .map(|chunk| Outbound::AppleTrackArtists {
                        tracks: chunk.to_vec(),
                    })
                    .collect()
            }
            AppleEvent::SongAlbums(albums) => {
                let known = &mut self.apple.song_albums;
                if known.len() + albums.len() > MAX_ARTIST_PICTURES {
                    known.clear();
                }
                known.extend(albums);
                Vec::new()
            }
            AppleEvent::ArtistPictures(pictures) => {
                let known = &mut self.apple.artist_pictures;
                if known.len() + pictures.len() > MAX_ARTIST_PICTURES {
                    known.clear();
                }
                known.extend(pictures);
                Vec::new()
            }
            AppleEvent::SearchFailed { query_id, busy } => {
                if !self.take_search_request(query_id) {
                    return Vec::new();
                }
                vec![Outbound::AppleSearchFailed {
                    query_id,
                    code: if busy {
                        AppleSearchFailure::AppleBusy
                    } else {
                        AppleSearchFailure::AppleUnavailable
                    },
                }]
            }
            AppleEvent::ListenLooked { lookup, found } => {
                self.apple_listen_looked(lookup, found);
                Vec::new()
            }
            AppleEvent::Tracks(tracks) => {
                self.allow_apple_tracks(tracks);
                Vec::new()
            }
            AppleEvent::Isrcs(codes) => {
                self.note_isrcs(
                    codes
                        .into_iter()
                        .map(|(id, code)| (TrackIdentity::Catalog(id), code)),
                );
                Vec::new()
            }
            AppleEvent::SongMoved { from, track } => {
                let input = Input::SongMoved {
                    from: TrackIdentity::Catalog(from),
                    to: track.identity.clone(),
                };
                self.allow_apple_tracks([*track]);
                self.apply(input).0
            }
            AppleEvent::Account(account) => self.apple_account(account),
            AppleEvent::AccountRefreshed(evidence) => {
                self.refresh_apple_evidence(evidence);
                Vec::new()
            }
            AppleEvent::CommandFailed { busy } => vec![Outbound::Error {
                code: if busy {
                    IpcError::AppleBusy
                } else {
                    IpcError::AppleUnavailable
                },
            }],
            // Only for the Discord preview, which the desktop shell draws.
            AppleEvent::PreviewPicture { .. } => Vec::new(),
            AppleEvent::Art { entry, path } => {
                if self.apple.active != Some(entry) || !is_art_path(&path) {
                    return Vec::new();
                }
                self.apple.art = Some((entry, path));
                vec![self.snapshot_message(self.session.snapshot())]
            }
            AppleEvent::BrowseState {
                generation,
                enabled,
            } => {
                if generation != self.apple.browse_generation {
                    // A new account generation: nothing a browse page gave the allowlist may be played any more.
                    self.retire_all_browse();
                    self.apple.browse_generation = generation;
                }
                self.apple.browse_enabled = enabled;
                vec![Outbound::AppleBrowseState {
                    provider: ResourceProvider::AppleMusic,
                    generation,
                    enabled,
                }]
            }
            AppleEvent::BrowsePage {
                id,
                playlist_genre_key,
                generation,
                scope,
                collection,
                request,
                items,
                next_cursor,
                total,
            } => {
                if generation != self.apple.browse_generation
                    || !self.apple.browse_enabled.is_enabled(request.view)
                {
                    return Vec::new();
                }
                let items = bounded_browse_items(request.view, items);
                let Some((items, next_cursor)) = fit_browse_page(
                    id,
                    generation,
                    &request,
                    &collection,
                    items,
                    next_cursor,
                    total,
                ) else {
                    return vec![Outbound::AppleBrowseFailed {
                        id,
                        provider: ResourceProvider::AppleMusic,
                        generation,
                        view: request.view,
                        detail: request.detail,
                        code: AppleBrowseFailure::Malformed,
                    }];
                };
                self.remember_browse_art(scope, generation, &collection, &items);
                let tracks = playable_browse_tracks(&items);
                self.allow_apple_browse_tracks(scope, tracks);
                for artist in page_artists(&items) {
                    self.allow_apple_artist(artist);
                }
                let mut out = Vec::new();
                if request.view == AppleBrowseView::PlaylistTracks
                    && request.detail.as_ref().is_some_and(|detail| {
                        detail.namespace == ResourceNamespace::Library
                            && detail.kind == ResourceKind::Playlist
                    })
                    && let Some(key) = playlist_genre_key.filter(|key| {
                        key.len() == 64
                            && key
                                .bytes()
                                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                    })
                {
                    out.push(Outbound::ApplePlaylistGenreKey {
                        id,
                        generation,
                        key: key.into_string(),
                    });
                }
                out.push(Outbound::AppleBrowsePage {
                    id,
                    provider: ResourceProvider::AppleMusic,
                    generation,
                    view: request.view,
                    detail: request.detail,
                    collection,
                    items,
                    next_cursor,
                    total,
                });
                out
            }
            AppleEvent::BrowseScopeRetired { generation, scope } => {
                if generation == self.apple.browse_generation {
                    self.retire_browse_scope(scope);
                }
                Vec::new()
            }
            AppleEvent::BrowseMeta {
                generation,
                scope,
                collection,
                resource_id,
                track_count,
            } => {
                if generation != self.apple.browse_generation
                    || collection.provider != ResourceProvider::AppleMusic
                    || track_count > 1_000_000
                {
                    return Vec::new();
                }
                let live = self.apple.browse_art.get(&scope).is_some_and(|binding| {
                    binding.generation == generation
                        && binding.collection == collection
                        && binding.playlists.contains(&resource_id)
                });
                if !live {
                    return Vec::new();
                }
                vec![Outbound::AppleBrowseMeta {
                    provider: ResourceProvider::AppleMusic,
                    generation,
                    collection,
                    resource_id,
                    track_count,
                }]
            }
            AppleEvent::BrowseFailed {
                id,
                generation,
                view,
                detail,
                code,
            } => vec![Outbound::AppleBrowseFailed {
                id,
                provider: ResourceProvider::AppleMusic,
                generation,
                view,
                detail,
                code,
            }],
        }
    }
}
