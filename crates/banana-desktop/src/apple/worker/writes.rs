//! The changes in the listener's Apple Music account: likes, other favorites, songs into and out of a playlist, new, renamed,
//! reordered and deleted playlists, and saved songs and albums.
//!
//! One is sent at a time, in the order of the clicks, and each once. Nothing else in the worker sends any. When Apple's answer
//! does not come, or says nothing certain, a like, an unlike and an addition to a playlist are looked up once; the page is
//! told that nobody knows when that does not settle it either.

use super::*;
use banana_api::apple_json::LibraryPlaylistDetails;
use banana_apple::protocol::{FavoriteKind, LibraryKind};
use banana_ipc::AppleLibraryWrite;

/// How long after the click a change may still be sent. Later the page is told that Apple Music is busy. With the time a change
/// and its check take, this stays below the time the page itself waits (60 s for a like, 90 s for a library change).
pub(super) const WRITE_WAIT: Duration = Duration::from_secs(35);
/// How long the pages of a playlist may be read to find its end. No further page starts after this.
const CHECK_TIME: Duration = Duration::from_secs(30);

#[derive(Clone, Debug)]
pub(super) enum Write {
    Favorite(CatalogId),
    /// An album, a playlist or an artist. A song is a like, which has its own message.
    FavoriteItem(FavoriteKind, CatalogId),
    /// A song, an album, a playlist or an artist that the listener no longer wants as a favorite.
    Unfavorite(FavoriteKind, CatalogId),
    AddToPlaylist {
        playlist: LibraryId,
        songs: Vec<CatalogId>,
    },
    NewPlaylist {
        name: String,
        songs: Vec<CatalogId>,
    },
    Save(LibraryKind, Vec<CatalogId>),
    RemoveSong {
        playlist: LibraryId,
        song: LibraryId,
    },
    /// Read first, then sent: see [`WriteCheck::BeforeRename`].
    Rename {
        playlist: LibraryId,
        name: String,
    },
    DeletePlaylist(LibraryId),
    /// One row right behind another, or to the start. Read first, then sent: see [`OrderRead`].
    Reorder {
        playlist: LibraryId,
        row: String,
        after: Option<String>,
        /// Everything that went to Apple. Empty until then.
        sent: Vec<LibraryId>,
    },
}

/// A change that has not been sent: its request id and when it was clicked.
pub(super) struct QueuedWrite {
    request: u32,
    write: Write,
    asked: Instant,
}

pub(super) enum WriteCheck {
    Favorite(Pending<Option<bool>>),
    Unfavorite(Pending<Option<bool>>),
    PlaylistEnd(PlaylistEnd),
    /// The description and visibility of a playlist, read before its new name is sent. Nothing has been sent yet.
    BeforeRename {
        playlist: LibraryId,
        name: String,
        pending: Pending<LibraryPlaylistDetails>,
    },
    /// Everything a playlist holds, read before its new order is sent. Nothing has been sent yet.
    BeforeReorder(OrderRead),
}

/// Reads a playlist to its end, to see whether the songs sent stand there.
pub(super) struct PlaylistEnd {
    playlist: LibraryId,
    songs: Vec<CatalogId>,
    began: Instant,
    offset: u32,
    pages: u8,
    /// The last rows read so far, as many as songs were sent. A row without a catalog id is `None`.
    last: VecDeque<Option<CatalogId>>,
    pending: Pending<TrackPage>,
}

impl<P: HelperPort> Worker<P> {
    /// Resolves the reference of a library change and queues it. Only a playlist Apple says the listener may edit is taken.
    pub(super) fn library_write(
        &mut self,
        request: u32,
        write: AppleLibraryWrite,
        out: &mut Vec<WorkerOut>,
    ) {
        let songs: Vec<_> = write
            .songs()
            .iter()
            .filter_map(|song| CatalogId::new(song.as_str()).ok())
            .collect();
        let resolved = match write {
            AppleLibraryWrite::AddToPlaylist { playlist, .. } => self
                .own_playlist(&playlist, &self.browse.editable)
                .map(|playlist| Write::AddToPlaylist { playlist, songs }),
            AppleLibraryWrite::RemoveFromPlaylist { playlist, row } => self
                .own_playlist(&playlist, &self.browse.editable)
                .and_then(|playlist| {
                    let song = self
                        .playlist_row(&playlist, &row)
                        .ok_or(AppleFavoriteResult::NotListed)?;
                    Ok(Write::RemoveSong { playlist, song })
                }),
            AppleLibraryWrite::RenamePlaylist { playlist, name } => self
                .own_playlist(&playlist, &self.browse.editable)
                .map(|playlist| Write::Rename { playlist, name }),
            AppleLibraryWrite::DeletePlaylist { playlist } => self
                .own_playlist(&playlist, &self.browse.deletable)
                .map(Write::DeletePlaylist),
            AppleLibraryWrite::ReorderPlaylist {
                playlist,
                row,
                after,
            } => self
                .own_playlist(&playlist, &self.browse.editable)
                .map(|playlist| Write::Reorder {
                    playlist,
                    row,
                    after,
                    sent: Vec::new(),
                }),
            AppleLibraryWrite::NewPlaylist { name, .. } => Ok(Write::NewPlaylist { name, songs }),
            AppleLibraryWrite::SaveSongs { .. } => Ok(Write::Save(LibraryKind::Songs, songs)),
            AppleLibraryWrite::SaveAlbum { album } => match self.write_target(&album) {
                Some(DetailTarget::CatalogAlbum(id)) => CatalogId::new(id.clone())
                    .map(|id| Write::Save(LibraryKind::Albums, vec![id]))
                    .map_err(|_| AppleFavoriteResult::Refused),
                Some(_) => Err(AppleFavoriteResult::Refused),
                None => Err(AppleFavoriteResult::NotListed),
            },
            AppleLibraryWrite::Favorite { item } => self
                .favorite_target(&item)
                .map(|(kind, id)| Write::FavoriteItem(kind, id)),
            AppleLibraryWrite::Unfavorite { item } => self
                .favorite_target(&item)
                .map(|(kind, id)| Write::Unfavorite(kind, id)),
            // The host has checked that it gave the page this artist or song.
            AppleLibraryWrite::FavoriteArtist { artist } => {
                favorite_id(&artist).map(|id| Write::FavoriteItem(FavoriteKind::Artist, id))
            }
            AppleLibraryWrite::UnfavoriteArtist { artist } => {
                favorite_id(&artist).map(|id| Write::Unfavorite(FavoriteKind::Artist, id))
            }
            AppleLibraryWrite::UnfavoriteSong { song } => {
                favorite_id(&song).map(|id| Write::Unfavorite(FavoriteKind::Song, id))
            }
        };
        match resolved {
            Ok(write) => self.queue_write(request, write, out),
            Err(result) => out.push(WorkerOut::Event(AppleEvent::LibraryWrite {
                request,
                result,
            })),
        }
    }

    /// What a reference of this account points at, when the worker issued exactly that reference and still holds it.
    fn write_target(&self, reference: &ResourceRef) -> Option<&DetailTarget> {
        let record = self.browse.detail_refs.get(&reference.id)?;
        (record.generation == self.browse.generation
            && record.target.reference(&reference.id) == *reference)
            .then_some(&record.target)
    }

    /// The library playlist a card's reference points at, when Apple said that the listener may do this to it.
    fn own_playlist(
        &self,
        playlist: &ResourceRef,
        allowed: &HashSet<String>,
    ) -> Result<LibraryId, AppleFavoriteResult> {
        match self.write_target(playlist) {
            Some(DetailTarget::LibraryPlaylist(id)) if allowed.contains(id) => {
                LibraryId::new(id.clone()).map_err(|_| AppleFavoriteResult::Refused)
            }
            Some(_) => Err(AppleFavoriteResult::Refused),
            None => Err(AppleFavoriteResult::NotListed),
        }
    }

    /// The library id of the song in this row of the playlist's own page. The page names only the row it shows.
    fn playlist_row(&self, playlist: &LibraryId, row: &str) -> Option<LibraryId> {
        let target = DetailTarget::LibraryPlaylist(playlist.as_str().to_owned());
        self.browse
            .collections
            .get(&BrowseCollectionKey::Tracks(target))?
            .pages
            .iter()
            .flat_map(|page| &page.items)
            .find_map(|item| match item {
                AppleBrowseItem::Song(song) if song.occurrence_key == row => {
                    song.track.library_id.clone()
                }
                _ => None,
            })
    }

    /// The catalog album or playlist a card's reference points at.
    fn favorite_target(
        &self,
        item: &ResourceRef,
    ) -> Result<(FavoriteKind, CatalogId), AppleFavoriteResult> {
        let (kind, id) = match self.write_target(item) {
            Some(DetailTarget::CatalogAlbum(id)) => (FavoriteKind::Album, id),
            Some(DetailTarget::CatalogPlaylist(id)) => (FavoriteKind::Playlist, id),
            Some(_) => return Err(AppleFavoriteResult::Refused),
            None => return Err(AppleFavoriteResult::NotListed),
        };
        favorite_id(id).map(|id| (kind, id))
    }

    pub(super) fn queue_write(&mut self, request: u32, write: Write, out: &mut Vec<WorkerOut>) {
        if !self.signed_in {
            out.push(told(request, &write, AppleFavoriteResult::AppleUnavailable));
            return;
        }
        // The router keeps the number of waiting changes small.
        self.writes.push_back(QueuedWrite {
            request,
            write,
            asked: Instant::now(),
        });
        self.drive_writes(out);
    }

    /// Sends the next change once the one before it has settled and the catalog has room. The long look at the end of a playlist
    /// holds back only further changes to playlists, because those would change the end it looks at.
    pub(super) fn drive_writes(&mut self, out: &mut Vec<WorkerOut>) {
        self.writes.retain(|queued| {
            let late = queued.asked.elapsed() >= WRITE_WAIT;
            if late {
                let busy = AppleFavoriteResult::AppleBusy;
                out.push(told(queued.request, &queued.write, busy));
            }
            !late
        });
        loop {
            let mut reading_end = false;
            for waiting in &self.waiting {
                match waiting {
                    Waiting::WriteCheck(_, WriteCheck::PlaylistEnd(_)) => reading_end = true,
                    Waiting::Write(..) | Waiting::WriteCheck(..) => return,
                    _ => {}
                }
            }
            let next = self.writes.iter().position(|queued| {
                !(reading_end
                    && matches!(
                        queued.write,
                        Write::AddToPlaylist { .. }
                            | Write::RemoveSong { .. }
                            | Write::Rename { .. }
                            | Write::DeletePlaylist(_)
                            | Write::Reorder { .. }
                    ))
            });
            let Some(at) = next else { return };
            let next = &self.writes[at];
            if let Write::Rename { playlist, name } = &next.write {
                match self.catalog.library_playlist_details(playlist) {
                    Ok(pending) => {
                        let check = WriteCheck::BeforeRename {
                            playlist: playlist.clone(),
                            name: name.clone(),
                            pending,
                        };
                        self.waiting.push(Waiting::WriteCheck(next.request, check));
                    }
                    Err(CatalogError::TooManyInFlight) => return,
                    Err(error) => out.extend(failed(next.request, &next.write, &error)),
                }
                self.writes.remove(at);
                continue;
            }
            if let Write::Reorder {
                playlist,
                row,
                after,
                ..
            } = &next.write
            {
                let request = next.request;
                let read = OrderRead::new(playlist.clone(), row.clone(), after.clone());
                self.writes.remove(at);
                self.read_order(request, read, out);
                continue;
            }
            let sent = match &next.write {
                Write::Favorite(song) => self.catalog.favorite_song(song),
                Write::FavoriteItem(kind, id) => self.catalog.favorite(*kind, id),
                Write::Unfavorite(kind, id) => self.catalog.unfavorite(*kind, id),
                Write::AddToPlaylist { playlist, songs } => {
                    self.catalog.add_to_playlist(playlist, songs)
                }
                Write::NewPlaylist { name, songs } => self.catalog.new_playlist(name, songs),
                Write::Save(kind, ids) => self.catalog.save_to_library(*kind, ids),
                Write::RemoveSong { playlist, song } => {
                    self.catalog.remove_from_playlist(playlist, song)
                }
                Write::DeletePlaylist(playlist) => self.catalog.delete_playlist(playlist),
                Write::Rename { .. } | Write::Reorder { .. } => unreachable!("handled above"),
            };
            match sent {
                Ok(pending) => {
                    let (request, write) = (next.request, next.write.clone());
                    self.note_new_playlist(&write);
                    self.waiting.push(Waiting::Write(request, write, pending));
                }
                // Background reads fill the catalog for a moment. Nothing was sent, so it waits for a slot.
                Err(CatalogError::TooManyInFlight) => return,
                Err(error) => out.extend(failed(next.request, &next.write, &error)),
            }
            self.writes.remove(at);
        }
    }

    pub(super) fn settle_write(
        &mut self,
        request: u32,
        write: Write,
        pending: Pending<()>,
        out: &mut Vec<WorkerOut>,
    ) {
        match pending.try_result() {
            None => self.waiting.push(Waiting::Write(request, write, pending)),
            Some(Ok(())) => {
                self.mark_changed(&write);
                self.note_edit(&write, true);
                self.note_new_playlist(&write);
                let done = match write {
                    Write::Unfavorite(..) | Write::RemoveSong { .. } | Write::DeletePlaylist(_) => {
                        AppleFavoriteResult::Removed
                    }
                    Write::Rename { .. } => AppleFavoriteResult::Renamed,
                    Write::Reorder { .. } => AppleFavoriteResult::Moved,
                    _ => AppleFavoriteResult::Added,
                };
                out.push(told(request, &write, done));
            }
            Some(Err(error)) if outcome(&error) == AppleFavoriteResult::Unconfirmed => {
                out.push(WorkerOut::Log(format!(
                    "apple {} not answered: {}",
                    write.name(),
                    error_name(&error)
                )));
                self.mark_changed(&write);
                self.note_edit(&write, false);
                self.note_new_playlist(&write);
                match self.check(&write) {
                    Some(check) => self.waiting.push(Waiting::WriteCheck(request, check)),
                    None => out.push(told(request, &write, AppleFavoriteResult::Unconfirmed)),
                }
            }
            Some(Err(error)) => out.extend(failed(request, &write, &error)),
        }
    }

    /// Starts the look at whether Apple made a change. A new playlist has none, because two playlists can share a name, and a
    /// saved song or a favorite album needs none, because asking for it again changes nothing. After an edit of a playlist the
    /// page reads the list again and shows what is there.
    fn check(&self, write: &Write) -> Option<WriteCheck> {
        match write {
            Write::Favorite(song) => self.look_up_favorite(song).map(WriteCheck::Favorite),
            Write::Unfavorite(FavoriteKind::Song, song) => {
                self.look_up_favorite(song).map(WriteCheck::Unfavorite)
            }
            Write::AddToPlaylist { playlist, songs } => {
                Some(WriteCheck::PlaylistEnd(PlaylistEnd {
                    pending: self.playlist_page(playlist, 0)?,
                    playlist: playlist.clone(),
                    songs: songs.clone(),
                    began: Instant::now(),
                    offset: 0,
                    pages: 1,
                    last: VecDeque::new(),
                }))
            }
            Write::FavoriteItem(..)
            | Write::Unfavorite(..)
            | Write::NewPlaylist { .. }
            | Write::Save(..)
            | Write::RemoveSong { .. }
            | Write::Rename { .. }
            | Write::DeletePlaylist(_)
            | Write::Reorder { .. } => None,
        }
    }

    fn look_up_favorite(&self, song: &CatalogId) -> Option<Pending<Option<bool>>> {
        let storefront = self.storefront.as_ref()?;
        self.catalog.song_in_favorites(storefront, song).ok()
    }

    fn playlist_page(&self, playlist: &LibraryId, offset: u32) -> Option<Pending<TrackPage>> {
        self.catalog
            .library_playlist_tracks(playlist, PLAYLIST_COUNT_PAGE_LIMIT, offset, None)
            .ok()
    }

    pub(super) fn settle_write_check(
        &mut self,
        request: u32,
        check: WriteCheck,
        out: &mut Vec<WorkerOut>,
    ) {
        match check {
            WriteCheck::Favorite(pending) => {
                let result = match pending.try_result() {
                    None => {
                        let check = WriteCheck::Favorite(pending);
                        self.waiting.push(Waiting::WriteCheck(request, check));
                        return;
                    }
                    Some(Ok(Some(true))) => AppleFavoriteResult::Added,
                    // "Not a favorite" can also mean that Apple is still working on it, so it stays unknown.
                    Some(_) => AppleFavoriteResult::Unconfirmed,
                };
                out.push(WorkerOut::Event(AppleEvent::Favorite { request, result }));
            }
            WriteCheck::Unfavorite(pending) => {
                let result = match pending.try_result() {
                    None => {
                        let check = WriteCheck::Unfavorite(pending);
                        self.waiting.push(Waiting::WriteCheck(request, check));
                        return;
                    }
                    Some(Ok(Some(false))) => AppleFavoriteResult::Removed,
                    // "Still a favorite" can also mean that Apple is still working on it, so it stays unknown.
                    Some(_) => AppleFavoriteResult::Unconfirmed,
                };
                out.push(WorkerOut::Event(AppleEvent::LibraryWrite {
                    request,
                    result,
                }));
            }
            WriteCheck::BeforeRename {
                playlist,
                name,
                pending,
            } => {
                let write = Write::Rename {
                    playlist: playlist.clone(),
                    name: name.clone(),
                };
                let result = match pending.try_result() {
                    None => {
                        let check = WriteCheck::BeforeRename {
                            playlist,
                            name,
                            pending,
                        };
                        self.waiting.push(Waiting::WriteCheck(request, check));
                        return;
                    }
                    Some(Ok(details)) if details.can_edit == Some(false) => {
                        Err(CatalogError::Forbidden)
                    }
                    Some(Ok(details)) => self.catalog.rename_playlist(&playlist, &name, details),
                    // Nothing was sent, so a missing answer here is not an unknown outcome.
                    Some(Err(error)) if outcome(&error) == AppleFavoriteResult::Unconfirmed => {
                        Err(CatalogError::Busy)
                    }
                    Some(Err(error)) => Err(error),
                };
                match result {
                    Ok(pending) => self.waiting.push(Waiting::Write(request, write, pending)),
                    Err(error) => out.extend(failed(request, &write, &error)),
                }
            }
            WriteCheck::BeforeReorder(read) => self.read_order(request, read, out),
            WriteCheck::PlaylistEnd(mut end) => {
                let result = match end.pending.try_result() {
                    None => {
                        let check = WriteCheck::PlaylistEnd(end);
                        self.waiting.push(Waiting::WriteCheck(request, check));
                        return;
                    }
                    Some(Ok(page)) => {
                        let next = page.next_offset.filter(|next| *next > end.offset);
                        end.read(page);
                        let more = next.filter(|_| {
                            end.pages < PLAYLIST_COUNT_MAX_PAGES && end.began.elapsed() < CHECK_TIME
                        });
                        if let Some(offset) = more
                            && let Some(pending) = self.playlist_page(&end.playlist, offset)
                        {
                            end.pending = pending;
                            end.offset = offset;
                            end.pages += 1;
                            let check = WriteCheck::PlaylistEnd(end);
                            self.waiting.push(Waiting::WriteCheck(request, check));
                            return;
                        }
                        // Not at the end can also mean that Apple is still working on it.
                        if next.is_none() && end.holds_the_songs() {
                            AppleFavoriteResult::AtEnd
                        } else {
                            AppleFavoriteResult::Unconfirmed
                        }
                    }
                    Some(Err(_)) => AppleFavoriteResult::Unconfirmed,
                };
                out.push(WorkerOut::Event(AppleEvent::LibraryWrite {
                    request,
                    result,
                }));
            }
        }
    }

    /// The lists this change shows up in are read from Apple again the next time the page asks for them.
    fn mark_changed(&mut self, write: &Write) {
        // Most changes can add songs to the library, some only with a setting in Apple Music that Banana does not know.
        self.refresh.library_changed(self.now());
        let keys = match write {
            Write::Favorite(_) => vec![BrowseCollectionKey::Favorites],
            // Apple can put a favorite into the library too.
            Write::FavoriteItem(kind, _) | Write::Unfavorite(kind, _) => match kind {
                FavoriteKind::Song => vec![BrowseCollectionKey::Favorites],
                FavoriteKind::Album => vec![BrowseCollectionKey::LibraryAlbums],
                FavoriteKind::Playlist => vec![BrowseCollectionKey::LibraryPlaylists],
                FavoriteKind::Artist => vec![BrowseCollectionKey::LibraryArtists],
            },
            Write::AddToPlaylist { playlist, .. }
            | Write::RemoveSong { playlist, .. }
            | Write::DeletePlaylist(playlist) => {
                let id = playlist.as_str();
                let count = playlist_count_key(self.browse.generation, id);
                self.browse.count_values.remove(&count);
                self.browse.count_seen.remove(&count);
                vec![
                    BrowseCollectionKey::Tracks(DetailTarget::LibraryPlaylist(id.to_owned())),
                    BrowseCollectionKey::LibraryPlaylists,
                ]
            }
            Write::NewPlaylist { .. } | Write::Rename { .. } => {
                vec![BrowseCollectionKey::LibraryPlaylists]
            }
            Write::Reorder { playlist, .. } => {
                vec![BrowseCollectionKey::Tracks(DetailTarget::LibraryPlaylist(
                    playlist.as_str().to_owned(),
                ))]
            }
            Write::Save(..) => vec![
                BrowseCollectionKey::LibrarySongs,
                BrowseCollectionKey::LibraryAlbums,
                BrowseCollectionKey::LibraryArtists,
            ],
        };
        for key in keys {
            if let Some(collection) = self.browse.collections.get_mut(&key) {
                collection.stale = true;
            }
        }
    }
}

impl PlaylistEnd {
    fn read(&mut self, page: TrackPage) {
        let skipped = page.unplayable + page.unsupported + page.malformed;
        for track in page.tracks {
            let identity = match track {
                BrowseTrack::Catalog(song) => song.track.identity,
                BrowseTrack::Library(song) => song.track.identity,
            };
            self.last.push_back(match identity {
                TrackIdentity::Catalog(id) => Some(id),
                _ => None,
            });
        }
        // The parser does not say where a row it left out stood, so this page cannot prove anything about the end.
        if skipped > 0 {
            self.last.push_back(None);
        }
        while self.last.len() > self.songs.len() {
            self.last.pop_front();
        }
    }

    /// The same songs may have stood at the end before, so this does not prove that Apple took the addition.
    fn holds_the_songs(&self) -> bool {
        self.last.len() == self.songs.len()
            && self
                .last
                .iter()
                .zip(&self.songs)
                .all(|(row, song)| row.as_ref() == Some(song))
    }
}

impl Write {
    /// For the log. No name, id or count of the listener's.
    fn name(&self) -> &'static str {
        match self {
            Self::Favorite(_) => "favorite",
            Self::FavoriteItem(..) => "favorite item",
            Self::Unfavorite(..) => "favorite removal",
            Self::AddToPlaylist { .. } => "playlist add",
            Self::NewPlaylist { .. } => "new playlist",
            Self::Save(..) => "library save",
            Self::RemoveSong { .. } => "playlist removal",
            Self::Rename { .. } => "playlist rename",
            Self::DeletePlaylist(_) => "playlist deletion",
            Self::Reorder { .. } => "playlist order",
        }
    }
}

fn favorite_id(id: &str) -> Result<CatalogId, AppleFavoriteResult> {
    CatalogId::new(id).map_err(|_| AppleFavoriteResult::Refused)
}

pub(super) fn told(request: u32, write: &Write, result: AppleFavoriteResult) -> WorkerOut {
    WorkerOut::Event(match write {
        Write::Favorite(_) => AppleEvent::Favorite { request, result },
        _ => AppleEvent::LibraryWrite { request, result },
    })
}

pub(super) fn failed(request: u32, write: &Write, error: &CatalogError) -> [WorkerOut; 2] {
    [
        WorkerOut::Log(format!(
            "apple {} failed: {}",
            write.name(),
            error_name(error)
        )),
        told(request, write, outcome(error)),
    ]
}

/// What a failed change means for the listener. Only an answer that shows Apple did not do it counts as a refusal.
pub(super) fn outcome(error: &CatalogError) -> AppleFavoriteResult {
    match error {
        // Apple gave up waiting for the request, which does not show that it did nothing.
        CatalogError::Status(408) => AppleFavoriteResult::Unconfirmed,
        CatalogError::Unauthorized
        | CatalogError::Forbidden
        | CatalogError::NotFound
        | CatalogError::Status(_)
        | CatalogError::InvalidRequest => AppleFavoriteResult::Refused,
        CatalogError::TooManyInFlight | CatalogError::Busy | CatalogError::RateLimited => {
            AppleFavoriteResult::AppleBusy
        }
        CatalogError::NotReady | CatalogError::Unwritable => AppleFavoriteResult::AppleUnavailable,
        CatalogError::Timeout
        | CatalogError::Stopped
        | CatalogError::ResponseFiltered
        | CatalogError::ResponseTooLarge
        | CatalogError::RequestBlocked
        | CatalogError::Server
        | CatalogError::Failed
        | CatalogError::Helper(_)
        | CatalogError::Decode => AppleFavoriteResult::Unconfirmed,
    }
}
