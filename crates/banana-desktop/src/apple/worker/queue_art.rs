//! Covers of the host queue: binding queued songs to their covers and looking up songs no answer named.

use super::*;

/// How often the picture of a queued song is looked up quickly. After that it rests for [`ART_COOLDOWN`] between further
/// tries.
pub(super) const ART_LOOKUP_TRIES: u8 = 3;
/// The wait after a failed lookup, twice as long after the second.
pub(super) const ART_LOOKUP_BACKOFF: Duration = Duration::from_secs(2);

impl<P: HelperPort> Worker<P> {
    /// The record of a track: its catalog id, or its library id when that is the one with a picture. A track carries both
    /// only when Apple itself named the pair.
    pub(super) fn track_token(&self, track: &TrackMeta) -> Option<ArtToken> {
        let catalog = match &track.identity {
            TrackIdentity::Catalog(id) => Some((ArtNamespace::Catalog, id.as_str())),
            _ => None,
        };
        let library = match (&track.library_id, &track.identity) {
            (Some(id), _) | (None, TrackIdentity::LibraryUpload(id)) => {
                Some((ArtNamespace::Library, id.as_str()))
            }
            _ => None,
        };
        let tokens: Vec<ArtToken> = [catalog, library]
            .into_iter()
            .flatten()
            .filter_map(|(namespace, id)| {
                let item = self.art_item(namespace, ArtResource::Song, id, ArtRole::Cover);
                self.art_registry.token_of(&item)
            })
            .collect();
        tokens
            .iter()
            .find(|token| self.art_registry.has_image(**token))
            .or(tokens.first())
            .copied()
    }

    /// What is known about the cover of each track, in order. `None` for a track no answer has named yet.
    pub(crate) fn bindings_for_tracks(&self, tracks: &[TrackMeta]) -> Vec<Option<ArtBinding>> {
        let now = self.now();
        tracks
            .iter()
            .map(|track| {
                self.track_token(track)
                    .map(|token| self.art_registry.binding(token, now))
            })
            .collect()
    }

    /// Keeps the covers of the playing song and the first songs after it, and downloads the missing ones, whether or not a
    /// page shows them. The call replaces the one before. Returns the bindings of the tracks it took, in order; a `None`
    /// one is pinned by itself once a lookup of that song answers.
    pub(crate) fn pin_queue_tracks(
        &mut self,
        current: Option<&TrackMeta>,
        upcoming: &[TrackMeta],
        out: &mut Vec<WorkerOut>,
    ) -> Vec<Option<ArtBinding>> {
        self.art_queue_tracks = current
            .map(|track| (track.clone(), true))
            .into_iter()
            .chain(upcoming.iter().map(|track| (track.clone(), false)))
            .take(MAX_QUEUE_LEASES)
            .collect();
        let now = self.now();
        self.pin_known_queue_tracks(now);
        self.drive_art_demand(None, out);
        let tracks: Vec<TrackMeta> = self
            .art_queue_tracks
            .iter()
            .map(|(track, _)| track.clone())
            .collect();
        self.bindings_for_tracks(&tracks)
    }

    pub(super) fn pin_known_queue_tracks(&mut self, now: Duration) {
        let pins: Vec<(ArtToken, ArtPriority)> = self
            .art_queue_tracks
            .iter()
            .filter_map(|(track, current)| {
                let priority = if *current {
                    ArtPriority::Current
                } else {
                    ArtPriority::QueueNext
                };
                Some((self.track_token(track)?, priority))
            })
            .collect();
        self.art_registry.pin_queue(&pins, now);
    }

    /// Gives every Apple song of the queue a token, also one no answer has named a picture for, and pins the playing one and
    /// the first ones after it.
    pub(super) fn bind_queue_rows(&mut self, now: Duration) {
        let unnamed: Vec<ArtItem> = self
            .art_rows
            .iter()
            .filter(|(row, _)| self.track_token(&row.track).is_none())
            .filter_map(|(row, _)| match &row.track.identity {
                TrackIdentity::Catalog(id) => Some(self.art_item(
                    ArtNamespace::Catalog,
                    ArtResource::Song,
                    id.as_str(),
                    ArtRole::Cover,
                )),
                _ => None,
            })
            .collect();
        for item in unnamed {
            self.art_registry.register_unknown(item);
        }
        self.art_queue_tracks = self
            .art_rows
            .iter()
            .filter(|(row, _)| row.place != QueueArtPlace::Later)
            .map(|(row, _)| (row.track.clone(), row.place == QueueArtPlace::Current))
            .take(MAX_QUEUE_LEASES)
            .collect();
        self.pin_known_queue_tracks(now);
        self.art_registry.rearm_pins(now);
    }

    /// Tells the host the cover of each queue entry: of all of them, or of those that are another record's now.
    pub(super) fn tell_queue_art(&mut self, all: bool, out: &mut Vec<WorkerOut>) {
        let Some(account) = self.art_account.filter(|_| !self.art_rows_due) else {
            return;
        };
        let now = self.now();
        let mut items = Vec::new();
        for index in 0..self.art_rows.len() {
            let (row, known) = &self.art_rows[index];
            let token = self.track_token(&row.track);
            if let Some(token) = token
                && (all || *known != Some(token))
            {
                items.push(QueueArtBinding {
                    entry: row.entry,
                    art: art_record(self.art_registry.binding(token, now)),
                });
            }
            self.art_rows[index].1 = token;
        }
        if !items.is_empty() {
            out.push(WorkerOut::Event(AppleEvent::QueueArt { account, items }));
        }
    }

    /// Looks up the needed songs no answer has named a picture for: one lookup at a time, at most [`MAX_LOOKUP_IDS`] songs,
    /// and only while two catalog slots stay free for what the user waits for. A song another lookup already asks for is
    /// left to that one.
    pub(super) fn drive_art_lookup(&mut self, out: &mut Vec<WorkerOut>) {
        let now = self.now();
        if let Some((asked, pending)) = self.art_lookup.take() {
            match pending.try_result() {
                None => {
                    self.art_lookup = Some((asked, pending));
                    return;
                }
                Some(Ok(list)) => {
                    self.register_songs(&list.songs);
                    // The page is told a song's artists when it plays.
                    self.remember_albums(&list.songs);
                    self.remember_artists(&artist_pairs(&list.songs));
                    for id in asked {
                        self.art_lookup_failed.remove(&id);
                        let item = self.art_item(
                            ArtNamespace::Catalog,
                            ArtResource::Song,
                            id.as_str(),
                            ArtRole::Cover,
                        );
                        // Apple does not have the song: it has no picture either.
                        if self
                            .art_registry
                            .token_of(&item)
                            .is_some_and(|token| self.art_registry.is_unknown(token))
                        {
                            self.art_registry.register(item, Err(ArtState::Absent));
                        }
                    }
                }
                Some(Err(error)) => {
                    out.push(WorkerOut::Log(format!(
                        "apple cover lookup failed: {}",
                        error_name(&error)
                    )));
                    for id in asked {
                        let (tries, at) = self.art_lookup_failed.entry(id).or_default();
                        *tries = tries.saturating_add(1);
                        *at = now
                            + if *tries < ART_LOOKUP_TRIES {
                                ART_LOOKUP_BACKOFF * u32::from(*tries)
                            } else {
                                ART_COOLDOWN
                            };
                    }
                }
            }
        }
        let Some(storefront) = self
            .storefront
            .clone()
            .filter(|_| !self.art_rows.is_empty())
        else {
            return;
        };
        if self.catalog.in_flight() + ARTIST_REF_RESERVE >= MAX_IN_FLIGHT {
            return;
        }
        let running: HashSet<&str> = self
            .waiting
            .iter()
            .flat_map(|waiting| match waiting {
                Waiting::Lookup(_, _, items, _) => {
                    items.iter().map(|(_, id)| id.as_str()).collect()
                }
                Waiting::Artists(ids, _) => ids.iter().map(CatalogId::as_str).collect(),
                _ => Vec::new(),
            })
            .chain(
                self.deferred_lookups
                    .iter()
                    .flat_map(|(_, _, items)| items.iter().map(|(_, id)| id.as_str())),
            )
            .collect();
        let ids: Vec<CatalogId> = self
            .art_registry
            .unknown()
            .into_iter()
            .filter(|id| !running.contains(id))
            .filter_map(|id| CatalogId::new(id).ok())
            .filter(|id| {
                self.art_lookup_failed
                    .get(id)
                    .is_none_or(|(_, at)| *at <= now)
            })
            .take(MAX_LOOKUP_IDS)
            .collect();
        if ids.is_empty() {
            return;
        }
        // With their artists, so none of these songs needs a lookup for them when its turn comes. After a failure without:
        // the picture matters more.
        let failed = ids
            .iter()
            .any(|id| (self.art_lookup_failed.get(id)).is_some_and(|(tries, _)| *tries > 0));
        let lookup = if failed {
            self.catalog.songs(&storefront, &ids)
        } else {
            self.catalog.songs_with_artists(&storefront, &ids)
        };
        match lookup {
            Ok(pending) => self.art_lookup = Some((ids, pending)),
            // No room right now is not the songs' fault; they are asked for again in a moment.
            Err(_) => {
                for id in ids {
                    self.art_lookup_failed.entry(id).or_default().1 = now + ART_LOOKUP_BACKOFF;
                }
            }
        }
    }
}
