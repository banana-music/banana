//! Catalog answers the worker waits for, and what each one does when it settles.

use super::*;

/// A catalog request waiting for its answer.
pub(super) enum Waiting {
    /// A storefront read, with the account generation it was asked in.
    Storefront(u32, Pending<StorefrontId>, AfterStorefront),
    Search(u32, Pending<SongList>),
    /// The core page of an artist (top songs and albums, or only the top songs when that is all the helper could carry), for
    /// the `Artist` request with this id. The last read is the one of the optional views, when it was sent along.
    Artist(
        u32,
        ArtistRead,
        CatalogId,
        Instant,
        Pending<AppleArtist>,
        Option<Pending<AppleArtist>>,
    ),
    /// The optional views of a page whose core arrived: the latest release and the similar artists. The page goes out when
    /// this read settles, with them or, when it fails, without them. The flag marks a plain retry after Apple refused
    /// the editorial artwork extension.
    ArtistExtras(u32, Instant, Box<AppleArtist>, Pending<AppleArtist>, bool),
    /// One read of the active Similar artists mix: extras first, then the seed artist's songs, then each similar artist's.
    Mix(MixPhase, Pending<AppleArtist>),
    /// A change sent to Apple, for the request with this id.
    Write(u32, Write, Pending<()>),
    /// The look at whether Apple made a change whose answer never came.
    WriteCheck(u32, WriteCheck),
    /// Songs asked for with their artists, to name the artist of search results and browse rows. Holds the ids asked,
    /// so a failed lookup can be asked again later.
    Artists(Vec<CatalogId>, Pending<SongList>),
    /// A playback lookup, with the account generation it was asked in.
    Lookup(u32, WindowRev, Vec<(EntryId, String)>, Pending<SongList>),
    /// The library read for the evidence of a sign-in in this storefront.
    Library(StorefrontId, Pending<Option<String>>),
    /// A Listen together lookup, with the account generation it was asked in: its number, the song asked and which read.
    ListenLookup(u32, u32, CatalogId, ListenRead, Pending<SongList>),
    /// A Listen together find, with the account generation it was asked in: its number, what it looks for and which read.
    ListenFind(u32, u32, Box<ListenFindAsk>, FindRead, Pending<SongList>),
}

/// Which core read an artist page waits for: the full one, or the smaller one that follows a read the helper found too large.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ArtistRead {
    Full,
    SongsOnly,
}

impl<P: HelperPort> Worker<P> {
    pub(super) fn search_failed(query_id: u32, error: &CatalogError) -> WorkerOut {
        WorkerOut::Event(AppleEvent::SearchFailed {
            query_id,
            busy: is_busy(error),
        })
    }

    pub(super) fn settle(&mut self, waiting: Waiting, out: &mut Vec<WorkerOut>) {
        match waiting {
            Waiting::Storefront(generation, pending, then) => match pending.try_result() {
                None => self
                    .waiting
                    .push(Waiting::Storefront(generation, pending, then)),
                // The read of an earlier account: its storefront is not kept, and nothing is asked or said for it.
                Some(_) if generation != self.account_gen => self.stale_storefront(then, out),
                Some(Ok(storefront)) => {
                    self.storefront = Some(storefront.clone());
                    self.after_storefront(&storefront, then, out);
                }
                Some(Err(error)) => self.storefront_failed(generation, then, &error, out),
            },
            Waiting::Library(storefront, pending) => match pending.try_result() {
                None => self.waiting.push(Waiting::Library(storefront, pending)),
                Some(Ok(fingerprint)) => self.evidence(&storefront, fingerprint, None, out),
                Some(Err(error)) => self.evidence(&storefront, None, Some(&error), out),
            },
            Waiting::Search(query_id, pending) => match pending.try_result() {
                None => self.waiting.push(Waiting::Search(query_id, pending)),
                Some(Ok(list)) => {
                    self.register_songs(&list.songs);
                    // The tracks go out first, without art; the page then asks for the covers it shows.
                    out.push(WorkerOut::Event(AppleEvent::SearchResults {
                        query_id,
                        tracks: list.songs.iter().map(|song| song.track.clone()).collect(),
                    }));
                    let pictures = self.song_pictures(&list.songs);
                    self.tell_pictures(ArtPage::Search { query: query_id }, pictures, out);
                    // The artists the results came with, and the ones learned before, go out now; the rest are asked.
                    self.remember_albums(&list.songs);
                    self.remember_artists(&artist_pairs(&list.songs));
                    let pairs: Vec<(CatalogId, Vec<AppleArtistCredit>)> = list
                        .songs
                        .iter()
                        .filter_map(|song| match &song.track.identity {
                            TrackIdentity::Catalog(id) => {
                                Some((id.clone(), self.artist_of.get(id)?.clone()))
                            }
                            _ => None,
                        })
                        .collect();
                    if !pairs.is_empty() {
                        self.tell_track_artists(pairs, out);
                    }
                    self.request_artist_refs(&list.songs);
                }
                Some(Err(error)) => {
                    out.push(WorkerOut::Log(format!(
                        "apple search failed: {}",
                        error_name(&error)
                    )));
                    out.push(Self::search_failed(query_id, &error));
                }
            },
            Waiting::Artist(request, read, artist, started, pending, extras) => {
                match pending.try_result() {
                    None => self.waiting.push(Waiting::Artist(
                        request, read, artist, started, pending, extras,
                    )),
                    Some(Ok(page)) => self.artist_core_ready(request, started, page, extras, out),
                    // Too large for the helper: the top songs alone are asked for, so the page still opens.
                    Some(Err(CatalogError::ResponseTooLarge))
                        if read == ArtistRead::Full
                            && started.elapsed() < self.artist_policy.page_budget =>
                    {
                        out.push(WorkerOut::Log(
                        "apple artist failed: response too large, asking for the top songs only"
                            .into(),
                    ));
                        let smaller = self
                            .storefront
                            .clone()
                            .ok_or(CatalogError::Stopped)
                            .and_then(|storefront| {
                                self.catalog.artist_songs_only(&storefront, &artist)
                            });
                        match smaller {
                            Ok(pending) => self.waiting.push(Waiting::Artist(
                                request,
                                ArtistRead::SongsOnly,
                                artist,
                                started,
                                pending,
                                extras,
                            )),
                            Err(error) => out.push(Self::artist_failed(request, &error)),
                        }
                    }
                    Some(Err(error)) => {
                        out.push(WorkerOut::Log(format!(
                            "apple artist failed: {}",
                            error_name(&error)
                        )));
                        out.push(Self::artist_failed(request, &error));
                    }
                }
            }
            Waiting::Mix(phase, pending) => self.settle_mix(phase, pending, out),
            Waiting::ListenLookup(generation, lookup, song, read, pending) => {
                self.settle_listen(generation, lookup, song, read, pending, out);
            }
            Waiting::ListenFind(generation, lookup, ask, read, pending) => {
                self.settle_listen_find(generation, lookup, *ask, read, pending, out);
            }
            Waiting::Write(request, write, pending) => {
                self.settle_write(request, write, pending, out);
            }
            Waiting::WriteCheck(request, check) => self.settle_write_check(request, check, out),
            Waiting::ArtistExtras(request, deadline, core, pending, plain) => {
                match pending.try_result() {
                    // Out of time: the core page goes now, and a late answer of the optional read has no one waiting for it.
                    None if Instant::now() >= deadline => {
                        out.push(WorkerOut::Log(
                            "apple artist extras gave up: out of time".into(),
                        ));
                        self.emit_artist_page(request, *core, out);
                    }
                    None => self.waiting.push(Waiting::ArtistExtras(
                        request, deadline, core, pending, plain,
                    )),
                    Some(Ok(extras)) => {
                        let mut page = *core;
                        if extras.latest.is_some() {
                            page.latest = extras.latest;
                        }
                        if extras.banner.is_some() {
                            page.banner = extras.banner;
                        }
                        if extras.logo.is_some() {
                            page.logo = extras.logo;
                        }
                        if extras.motion.is_some() {
                            page.motion = extras.motion;
                        }
                        page.similar = extras.similar;
                        page.settle_latest_art();
                        self.emit_artist_page(request, page, out);
                    }
                    // The optional views are only extras: the page opens without them. If Apple refused the editorial
                    // artwork extension, retry the same extras once without it so only the banner and wordmark are lost,
                    // never the latest release or the similar artists. A plain `Failed` counts as a refusal too.
                    Some(Err(error)) => {
                        out.push(WorkerOut::Log(format!(
                            "apple artist extras failed: {}",
                            error_name(&error)
                        )));
                        if !plain
                            && matches!(
                                error,
                                CatalogError::Forbidden
                                    | CatalogError::InvalidRequest
                                    | CatalogError::Failed
                                    | CatalogError::Status(_)
                            )
                            && Instant::now() < deadline
                        {
                            self.defer_artist_extras(request, deadline, *core, true, out);
                        } else {
                            self.emit_artist_page(request, *core, out);
                        }
                    }
                }
            }
            Waiting::Artists(asked, pending) => match pending.try_result() {
                None => self.waiting.push(Waiting::Artists(asked, pending)),
                Some(Ok(list)) => {
                    self.register_songs(&list.songs);
                    self.remember_albums(&list.songs);
                    let pairs = artist_pairs(&list.songs);
                    self.remember_artists(&pairs);
                    if !pairs.is_empty() {
                        self.tell_track_artists(pairs, out);
                    }
                }
                Some(Err(error)) => {
                    // Not answered: each song is tried once more after a pause, so a song that is playing does not keep
                    // dead names for one busy moment. After that, the next time these rows show they are asked again.
                    for id in &asked {
                        self.artist_asked.remove(id);
                        if self.artist_retried.len() < MAX_ARTIST_LINKS
                            && self.artist_retried.insert(id.clone())
                        {
                            self.artist_backlog.push(id.clone());
                            self.artist_retry_at = Some(Instant::now() + ARTIST_RETRY_PAUSE);
                        }
                    }
                    out.push(WorkerOut::Log(format!(
                        "apple artist references failed: {}",
                        error_name(&error)
                    )));
                }
            },
            Waiting::Lookup(generation, rev, items, pending) => match pending.try_result() {
                None => self
                    .waiting
                    .push(Waiting::Lookup(generation, rev, items, pending)),
                // The answer of an earlier account says nothing to the router: no tracks, no artist links, no confirmation.
                Some(Ok(_)) if generation != self.account_gen => self.lookup_failed(&items),
                Some(Ok(list)) => {
                    self.register_songs(&list.songs);
                    let unplayable = list.unplayable_ids.clone();
                    let playable: HashSet<String> = list
                        .songs
                        .iter()
                        .filter_map(|song| match &song.track.identity {
                            banana_core::ids::TrackIdentity::Catalog(id) => {
                                Some(id.as_str().to_owned())
                            }
                            _ => None,
                        })
                        .collect();
                    // An item Banana could not read, or a song under another id than it asked for, may be the one that seems
                    // to be missing.
                    let unclear = list.malformed > 0
                        || playable
                            .iter()
                            .any(|id| !items.iter().any(|(_, asked)| asked == id));
                    let answer = |id: &str| {
                        if playable.contains(id) {
                            CatalogAnswer::Playable
                        } else if unplayable.iter().any(|listed| listed == id) {
                            CatalogAnswer::NotPlayable
                        } else if unclear {
                            CatalogAnswer::Unclear
                        } else {
                            CatalogAnswer::Missing
                        }
                    };
                    // The playable ones may be queued from the page as well: the router learns them first.
                    self.remember_albums(&list.songs);
                    self.remember_artists(&artist_pairs(&list.songs));
                    // A plain lookup gives the artists without their names: those are asked below, so a queued song
                    // links to every artist whichever way it got into the queue.
                    let looked_up = catalog_ids(list.songs.iter().map(|song| &song.track));
                    out.push(WorkerOut::Event(AppleEvent::Tracks(
                        list.songs.into_iter().map(|song| song.track).collect(),
                    )));
                    self.artist_links_for(looked_up, out);
                    for (entry, id) in items {
                        match answer(&id) {
                            CatalogAnswer::Playable => {
                                let playable = CatalogAnswer::Playable;
                                let engine_out = self.engine.confirmed(rev, entry, playable);
                                self.engine_out(engine_out, out);
                            }
                            // Apple may have the song under another id.
                            other => self.not_under_this_id(rev, entry, id, other, out),
                        }
                    }
                }
                Some(Err(error)) => {
                    out.push(WorkerOut::Log(format!(
                        "apple lookup failed: {}",
                        error_name(&error)
                    )));
                    self.lookup_failed(&items);
                }
            },
        }
    }
}
