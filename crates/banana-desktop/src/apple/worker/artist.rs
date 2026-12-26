//! Artist pages and the artists of songs: core page, optional views, and artist links for rows.

use super::*;

/// Catalog slots that the optional artist lookups after a search leave free.
pub(super) const ARTIST_REF_RESERVE: usize = 2;
/// Bounded queue of artist pages whose optional extras could not start because the catalog was busy.
pub(super) const MAX_QUEUED_ARTIST_EXTRAS: usize = 8;

/// One artist core page waiting for a free optional-views read. `plain` asks for the extras without the editorial
/// artwork extension after Apple refused it, keeping latest release and similar artists.
pub(super) struct QueuedArtistExtras {
    pub(super) request: u32,
    pub(super) deadline: Instant,
    pub(super) page: Box<AppleArtist>,
    pub(super) plain: bool,
}

/// The most song-to-artist links the worker remembers (and song ids it has asked about). Past this the memory starts over;
/// a song asked about again only costs one more lookup.
pub(super) const MAX_ARTIST_LINKS: usize = 4096;
/// The pause before the one retry of a failed artist lookup.
pub(super) const ARTIST_RETRY_PAUSE: Duration = Duration::from_secs(3);

/// The catalog ids among these tracks.
pub(super) fn catalog_ids<'a>(tracks: impl IntoIterator<Item = &'a TrackMeta>) -> Vec<CatalogId> {
    tracks
        .into_iter()
        .filter_map(|track| match &track.identity {
            TrackIdentity::Catalog(id) => Some(id.clone()),
            _ => None,
        })
        .collect()
}

/// The playable catalog songs among the rows of a browse page, also those in a shelf.
pub(super) fn row_songs(items: &[AppleBrowseItem]) -> Vec<CatalogId> {
    fn rows(items: &[AppleBrowseItem], ids: &mut Vec<CatalogId>) {
        for item in items {
            match item {
                AppleBrowseItem::Song(row)
                    if row.availability == AppleRowAvailability::Playable =>
                {
                    if let TrackIdentity::Catalog(id) = &row.track.identity {
                        ids.push(id.clone());
                    }
                }
                AppleBrowseItem::Shelf(shelf) => rows(&shelf.items, ids),
                _ => {}
            }
        }
    }
    let mut ids = Vec::new();
    rows(items, &mut ids);
    ids
}

/// Whether these are a song's full credits: a plain lookup gives the artists' ids without their names.
fn all_named(credits: &[AppleArtistCredit]) -> bool {
    !credits.is_empty() && credits.iter().all(|credit| credit.name.is_some())
}

/// The credited artists of each song that names any, as `(song, artists)` in Apple's order, each with its name when the
/// answer carried one.
pub(super) fn artist_pairs(songs: &[AppleSong]) -> Vec<(CatalogId, Vec<AppleArtistCredit>)> {
    songs
        .iter()
        .filter_map(|song| match &song.track.identity {
            TrackIdentity::Catalog(id) if !song.artists.is_empty() => Some((
                id.clone(),
                song.artists
                    .iter()
                    .map(|a| AppleArtistCredit {
                        id: a.id.clone(),
                        name: a.name.clone(),
                    })
                    .collect(),
            )),
            _ => None,
        })
        .collect()
}

impl<P: HelperPort> Worker<P> {
    /// The core of an artist page has arrived. Its optional views are `sent` already, or they are read next, when a
    /// catalog slot and the time budget allow. A busy catalog defers the extras in a bounded queue instead of skipping them; the wait ends at a
    /// deadline inside the page's budget, so a slow or lost optional read never costs the core page.
    pub(super) fn artist_core_ready(
        &mut self,
        request: u32,
        started: Instant,
        page: AppleArtist,
        sent: Option<Pending<AppleArtist>>,
        out: &mut Vec<WorkerOut>,
    ) {
        let now = Instant::now();
        let deadline =
            (now + self.artist_policy.extras_wait).min(started + self.artist_policy.page_budget);
        if now >= deadline {
            out.push(WorkerOut::Log(
                "apple artist extras skipped: out of time".into(),
            ));
            self.emit_artist_page(request, page, out);
            return;
        }
        if let Some(pending) = sent {
            // Looked at now: the two answers often arrive together, or this one came first.
            let extras = Waiting::ArtistExtras(request, deadline, Box::new(page), pending, false);
            self.settle(extras, out);
            return;
        }
        if self.storefront.is_none() {
            out.push(WorkerOut::Log(
                "apple artist extras skipped: no storefront".into(),
            ));
            self.emit_artist_page(request, page, out);
            return;
        }
        if self.catalog.in_flight() >= 2 || self.browse_in_flight() >= 2 {
            self.defer_artist_extras(request, deadline, page, false, out);
            return;
        }
        let extras = self
            .storefront
            .clone()
            .ok_or(CatalogError::Stopped)
            .and_then(|storefront| self.catalog.artist_extras(&storefront, &page.id));
        match extras {
            Ok(pending) => {
                self.waiting.push(Waiting::ArtistExtras(
                    request,
                    deadline,
                    Box::new(page),
                    pending,
                    false,
                ));
            }
            Err(error) => {
                out.push(WorkerOut::Log(format!(
                    "apple artist extras not sent: {}",
                    error_name(&error)
                )));
                self.emit_artist_page(request, page, out);
            }
        }
    }

    /// Queues one core page for optional views while the catalog has no room, bounded by [`MAX_QUEUED_ARTIST_EXTRAS`].
    /// If the queue is full its oldest page goes out without extras instead of growing without a bound.
    pub(super) fn defer_artist_extras(
        &mut self,
        request: u32,
        deadline: Instant,
        page: AppleArtist,
        plain: bool,
        out: &mut Vec<WorkerOut>,
    ) {
        if Instant::now() >= deadline {
            self.emit_artist_page(request, page, out);
            return;
        }
        while self.queued_artist_extras.len() >= MAX_QUEUED_ARTIST_EXTRAS {
            let Some(old) = self.queued_artist_extras.pop_front() else {
                break;
            };
            out.push(WorkerOut::Log(
                "apple artist extras dropped: queue full".into(),
            ));
            self.emit_artist_page(old.request, *old.page, out);
        }
        out.push(WorkerOut::Log(if plain {
            "apple artist extras deferred: retrying without editorial art".into()
        } else {
            "apple artist extras deferred: catalog busy".into()
        }));
        self.queued_artist_extras.push_back(QueuedArtistExtras {
            request,
            deadline,
            page: Box::new(page),
            plain,
        });
    }

    /// Starts queued optional artist reads once the catalog and browse scheduler have room, and lets expired ones go
    /// out as their core page alone.
    pub(super) fn drive_artist_extras(&mut self, out: &mut Vec<WorkerOut>) {
        loop {
            let Some(front) = self.queued_artist_extras.front() else {
                return;
            };
            if Instant::now() >= front.deadline {
                let Some(queued) = self.queued_artist_extras.pop_front() else {
                    return;
                };
                out.push(WorkerOut::Log(
                    "apple artist extras gave up: out of time".into(),
                ));
                self.emit_artist_page(queued.request, *queued.page, out);
                continue;
            }
            if self.catalog.in_flight() >= 2 || self.browse_in_flight() >= 2 {
                return;
            }
            let Some(queued) = self.queued_artist_extras.pop_front() else {
                return;
            };
            let Some(storefront) = self.storefront.clone() else {
                self.emit_artist_page(queued.request, *queued.page, out);
                continue;
            };
            let read = if queued.plain {
                self.catalog
                    .artist_extras_plain(&storefront, &queued.page.id)
            } else {
                self.catalog.artist_extras(&storefront, &queued.page.id)
            };
            match read {
                Ok(pending) => self.waiting.push(Waiting::ArtistExtras(
                    queued.request,
                    queued.deadline,
                    queued.page,
                    pending,
                    queued.plain,
                )),
                Err(error) => {
                    out.push(WorkerOut::Log(format!(
                        "apple artist extras not sent: {}",
                        error_name(&error)
                    )));
                    self.emit_artist_page(queued.request, *queued.page, out);
                }
            }
        }
    }
    /// Reports one artist page, the artists of its songs and the request for its pictures.
    pub(super) fn emit_artist_page(
        &mut self,
        request: u32,
        page: AppleArtist,
        out: &mut Vec<WorkerOut>,
    ) {
        self.register_artist_page(&page);
        let mut recordings = ArtistRecordings::default();
        let mut selected = HashSet::new();
        let mut play_excluded = Vec::new();
        for song in &page.songs {
            if (song.artists.is_empty() || credit_matches(song, &page.id))
                && recordings.insert(song)
            {
                selected.insert(song.track.identity.clone());
            } else if let TrackIdentity::Catalog(id) = &song.track.identity
                && !selected.contains(&song.track.identity)
            {
                play_excluded.push(id.clone());
            }
        }
        self.artist_play_seeds
            .retain(|(artist, ..)| artist != &page.id);
        self.artist_play_seeds
            .push_back((page.id.clone(), recordings, selected.len()));
        if self.artist_play_seeds.len() > 16 {
            self.artist_play_seeds.pop_front();
        }
        let songs: Vec<TrackMeta> = page.songs.iter().map(|song| song.track.clone()).collect();
        // One reference per album of this page, so the latest release and its entry among the albums open the same page.
        let (owner, scope) = self.browse.start_artist_refs(page.id.as_str());
        let mut refs: HashMap<CatalogId, Option<ResourceRef>> = HashMap::new();
        let mut wire_album = |album: &apple_json::AppleAlbum| AppleAlbum {
            id: album.id.clone(),
            name: album.name.clone(),
            year: album.year,
            released: album.released.map(|date| date.iso()),
            track_count: album.track_count,
            reference: refs
                .entry(album.id.clone())
                .or_insert_with(|| {
                    let target = DetailTarget::CatalogAlbum(album.id.as_str().to_owned());
                    self.browse.artist_page_ref(&owner, scope, target)
                })
                .clone(),
        };
        let albums: Vec<AppleAlbum> = page.albums.iter().map(&mut wire_album).collect();
        let latest = page
            .latest
            .as_ref()
            .map(|album| Box::new(wire_album(album)));
        let singles = self.browse.artist_page_ref(
            &owner,
            scope,
            DetailTarget::ArtistSingles(page.id.as_str().to_owned()),
        );
        let appears_on = self.browse.artist_page_ref(
            &owner,
            scope,
            DetailTarget::ArtistAppearsOn(page.id.as_str().to_owned()),
        );
        let similar: Vec<AppleSimilarArtist> = page
            .similar
            .iter()
            .map(|other| AppleSimilarArtist {
                id: other.id.clone(),
                name: other.name.clone(),
            })
            .collect();
        let years: Vec<AppleSongYear> = page
            .songs
            .iter()
            .filter_map(|song| match (&song.track.identity, song.year) {
                (TrackIdentity::Catalog(id), Some(year)) => Some(AppleSongYear {
                    id: id.clone(),
                    year,
                }),
                _ => None,
            })
            .collect();
        out.push(WorkerOut::Event(AppleEvent::ArtistPage {
            request,
            artist: page.id.clone(),
            name: page.name.clone(),
            songs,
            albums,
            latest,
            similar,
            years,
            play_excluded,
            motion: self.remember_motion(&page),
            banner: editorial_source(page.banner.as_ref(), EDITORIAL_BANNER_BOX, false).is_some(),
            singles: singles.map(Box::new),
            appears_on: appears_on.map(Box::new),
        }));
        self.remember_albums(&page.songs);
        self.remember_artists(&artist_pairs(&page.songs));
        // Apple's top songs come without their artists, so the whole list is asked for them at once.
        self.artist_links_for(catalog_ids(page.songs.iter().map(|song| &song.track)), out);
        let pictures = self.artist_pictures(&page);
        self.tell_pictures(ArtPage::Artist { request }, pictures, out);
    }

    pub(super) fn artist_failed(request: u32, error: &CatalogError) -> WorkerOut {
        WorkerOut::Event(AppleEvent::ArtistFailed {
            request,
            failure: match error {
                _ if is_busy(error) => AppleArtistFailure::AppleBusy,
                CatalogError::NotFound => AppleArtistFailure::NotFound,
                _ => AppleArtistFailure::AppleUnavailable,
            },
        })
    }

    /// Asks Apple for the artists of the results that did not come with one. Only a lookup that fits the catalog's limits
    /// is sent; one that cannot be sent (too many requests waiting) is simply not made, the links just stay off.
    pub(super) fn request_artist_refs(&mut self, songs: &[AppleSong]) {
        self.remember_albums(songs);
        self.remember_artists(&artist_pairs(songs));
        self.ask_artists(catalog_ids(songs.iter().map(|song| &song.track)));
    }

    /// Whether there is nothing left to ask about a song's artists: every one is named, or the lookup that names them
    /// was already sent.
    pub(super) fn artists_settled(&self, id: &CatalogId) -> bool {
        self.artist_asked.contains(id) || self.artist_of.get(id).is_some_and(|c| all_named(c))
    }

    /// Looks up the artists of catalog songs that are not settled yet (see `artists_settled`), a chunk at a time.
    pub(super) fn ask_artists(&mut self, ids: Vec<CatalogId>) {
        self.ask_artists_and(ids, &[]);
    }

    /// [`Self::ask_artists`], where songs that come next fill up the last lookup. They never cause one of their own.
    fn ask_artists_and(&mut self, ids: Vec<CatalogId>, next: &[CatalogId]) {
        let Some(storefront) = self.storefront.clone() else {
            return;
        };
        let mut ids: Vec<CatalogId> = ids
            .into_iter()
            .filter(|id| !self.artists_settled(id))
            .collect();
        ids.sort_unstable();
        ids.dedup();
        let full = ids.len().next_multiple_of(MAX_LOOKUP_IDS);
        for id in next {
            if ids.len() < full && !self.artists_settled(id) && !ids.contains(id) {
                ids.push(id.clone());
            }
        }
        for (n, chunk) in ids.chunks(MAX_LOOKUP_IDS).enumerate() {
            // The links are a convenience: they leave two of the catalog's slots free for a search, a queue lookup or an
            // artist page, which the user is waiting for. The rest of a long list waits for room.
            if self.catalog.in_flight() + ARTIST_REF_RESERVE >= MAX_IN_FLIGHT {
                self.artist_backlog
                    .extend_from_slice(&ids[n * MAX_LOOKUP_IDS..]);
                self.artist_backlog.sort_unstable();
                self.artist_backlog.dedup();
                self.artist_backlog.truncate(MAX_ARTIST_LINKS);
                break;
            }
            match self.catalog.songs_with_artists(&storefront, chunk) {
                Ok(pending) => {
                    if self.artist_asked.len() + chunk.len() > MAX_ARTIST_LINKS {
                        self.artist_asked.clear();
                    }
                    self.artist_asked.extend(chunk.iter().cloned());
                    self.waiting.push(Waiting::Artists(chunk.to_vec(), pending));
                }
                Err(_) => break,
            }
        }
    }

    /// Names the artists of songs, and the pictures of their first artists where an answer gave one.
    pub(super) fn tell_track_artists(
        &mut self,
        pairs: Vec<(CatalogId, Vec<AppleArtistCredit>)>,
        out: &mut Vec<WorkerOut>,
    ) {
        let pictures: Vec<(CatalogId, String)> = pairs
            .iter()
            .filter_map(|(song, credits)| {
                let url = self.artist_pictures.get(&credits.first()?.id)?;
                Some((song.clone(), url.as_str().to_owned()))
            })
            .collect();
        // Before the artists: the host sends each song's album along with them.
        let albums: Vec<(CatalogId, ResourceRef)> = pairs
            .iter()
            .filter_map(|(song, _)| {
                let album = self.album_of.get(song)?;
                Some((song.clone(), self.browse.song_album_ref(album.as_str())?))
            })
            .collect();
        if !albums.is_empty() {
            out.push(WorkerOut::Event(AppleEvent::SongAlbums(albums)));
        }
        out.push(WorkerOut::Event(AppleEvent::TrackArtists(pairs)));
        if !pictures.is_empty() {
            out.push(WorkerOut::Event(AppleEvent::ArtistPictures(pictures)));
        }
    }

    /// Keeps the picture an answer gave for an artist.
    pub(super) fn remember_artist_picture(
        &mut self,
        id: &CatalogId,
        artwork: Option<&ArtworkTemplate>,
    ) {
        if let Some(url) = thumb_source(artwork) {
            if self.artist_pictures.len() >= MAX_ARTIST_LINKS {
                self.artist_pictures.clear();
            }
            self.artist_pictures.insert(id.clone(), url);
        }
    }

    /// Keeps the albums the songs of an answer named.
    pub(super) fn remember_albums(&mut self, songs: &[AppleSong]) {
        if self.album_of.len() + songs.len() > MAX_ARTIST_LINKS {
            self.album_of.clear();
        }
        for song in songs {
            if let (TrackIdentity::Catalog(id), Some(album)) =
                (&song.track.identity, &song.album_id)
            {
                self.album_of.insert(id.clone(), album.clone());
            }
        }
    }

    /// Keeps the artist links a lookup, a search or an artist page named.
    pub(super) fn remember_artists(&mut self, pairs: &[(CatalogId, Vec<AppleArtistCredit>)]) {
        if self.artist_of.len() + pairs.len() > MAX_ARTIST_LINKS {
            self.artist_of.clear();
        }
        for (song, artist) in pairs {
            // A later plain lookup of the song must not take away the names already learned.
            if all_named(artist) || !self.artist_of.get(song).is_some_and(|c| all_named(c)) {
                self.artist_of.insert(song.clone(), artist.clone());
            }
        }
    }

    /// The artist links for the playable catalog rows of a browse page: the known ones go out right after the page, so
    /// its songs link to their artist pages, and the rest are looked up. The host forwards a link only for a song it gave
    /// the page, so unplayable and upload-only rows are left out here as well.
    pub(super) fn browse_artist_links(
        &mut self,
        items: &[AppleBrowseItem],
        behind: &[CatalogId],
        out: &mut Vec<WorkerOut>,
    ) {
        let ids = row_songs(items);
        self.tell_known_artists(&ids, out);
        self.ask_artists_and(ids, behind);
    }

    /// The artist links of catalog songs the page already holds: the credits known so far go out now and the songs with
    /// names still missing are looked up. Used for browse rows and for songs that start playing or are about to, however they were queued.
    pub(super) fn artist_links_for(&mut self, ids: Vec<CatalogId>, out: &mut Vec<WorkerOut>) {
        self.tell_known_artists(&ids, out);
        self.ask_artists(ids);
    }

    fn tell_known_artists(&mut self, ids: &[CatalogId], out: &mut Vec<WorkerOut>) {
        let known: Vec<(CatalogId, Vec<AppleArtistCredit>)> = ids
            .iter()
            .filter_map(|id| Some((id.clone(), self.artist_of.get(id)?.clone())))
            .collect();
        if !known.is_empty() {
            self.tell_track_artists(known, out);
        }
    }
}
