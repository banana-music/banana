//! The Similar artists mix: seed songs, similar artists and their bands, interleaved.

use super::*;

/// One Banana Similar artists mix being built: the seed artist's top songs and, after each similar artist's top songs
/// answer, that artist's songs as one band. One mix runs at a time and reads only documented artist views.
pub(super) struct MixJob {
    pub(super) request: u32,
    pub(super) deadline: Instant,
    pub(super) seed_songs: Vec<TrackMeta>,
    pub(super) similar: VecDeque<CatalogId>,
    pub(super) bands: Vec<Vec<TrackMeta>>,
}

/// The read a mix job is waiting for.
pub(super) enum MixPhase {
    Extras,
    SeedSongs,
    Similar(CatalogId),
}

/// How long one mix may take before it goes out with the bands already gathered.
pub(super) const MIX_BUDGET: Duration = Duration::from_secs(12);

/// The credited artists of each song that names any, as `(song, artists)` in Apple's order, each with its name when the
/// answer carried one.
/// Whether the active mix holds at least one track to send, including a seed band whose songs arrived.
pub(super) fn job_has_tracks(job: &MixJob) -> bool {
    !job.seed_songs.is_empty() || job.bands.iter().any(|band| !band.is_empty())
}

/// Interleaves the seed artist's top songs with each similar artist's band, deduplicated, up to the mix cap. A band that
/// runs out stops adding; other bands keep contributing until every band is spent.
pub(super) fn interleave_mix(job: &MixJob) -> Vec<TrackMeta> {
    let mut bands: Vec<&[TrackMeta]> = Vec::new();
    if !job.seed_songs.is_empty() {
        bands.push(&job.seed_songs);
    }
    for band in &job.bands {
        if !band.is_empty() {
            bands.push(band);
        }
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut index = 0usize;
    loop {
        let mut any = false;
        for band in &bands {
            let Some(track) = band.get(index) else {
                continue;
            };
            any = true;
            if seen.insert(track.identity.clone()) {
                out.push(track.clone());
                if out.len() >= MAX_APPLE_MIX_TRACKS {
                    return out;
                }
            }
        }
        if !any {
            return out;
        }
        index += 1;
    }
}

impl<P: HelperPort> Worker<P> {
    /// Settles one read of the active Similar artists mix: its bands are interleaved as they settle, and a read past
    /// the mix's budget sends what was gathered rather than holding the page any longer.
    pub(super) fn settle_mix(
        &mut self,
        phase: MixPhase,
        pending: Pending<AppleArtist>,
        out: &mut Vec<WorkerOut>,
    ) {
        let Some(job) = self.mix.as_ref() else {
            return;
        };
        let deadline = job.deadline;
        match pending.try_result() {
            None if Instant::now() >= deadline => {
                out.push(WorkerOut::Log("apple mix gave up: out of time".into()));
                if job_has_tracks(job) {
                    self.finish_mix(out);
                } else {
                    self.fail_mix(&CatalogError::Timeout, out);
                }
            }
            None => self.waiting.push(Waiting::Mix(phase, pending)),
            Some(Ok(page)) => self.advance_mix(phase, page, out),
            Some(Err(error)) => {
                out.push(WorkerOut::Log(format!(
                    "apple mix failed: {}",
                    error_name(&error)
                )));
                self.fail_mix(&error, out);
            }
        }
    }

    pub(super) fn advance_mix(
        &mut self,
        phase: MixPhase,
        page: AppleArtist,
        out: &mut Vec<WorkerOut>,
    ) {
        if self.mix.is_none() {
            return;
        }
        self.register_artist_page(&page);
        let pairs = artist_pairs(&page.songs);
        self.remember_artists(&pairs);
        match phase {
            MixPhase::Extras => {
                let mut similar = VecDeque::new();
                if let Some(job) = self.mix.as_mut() {
                    for other in &page.similar {
                        if other.id != page.id && !similar.contains(&other.id) {
                            similar.push_back(other.id.clone());
                            if similar.len() >= MAX_APPLE_MIX_SIMILAR {
                                break;
                            }
                        }
                    }
                    job.similar = similar;
                }
                let Some(storefront) = self.storefront.clone() else {
                    self.fail_mix(&CatalogError::Stopped, out);
                    return;
                };
                match self.catalog.artist_songs_only(&storefront, &page.id) {
                    Ok(pending) => self
                        .waiting
                        .push(Waiting::Mix(MixPhase::SeedSongs, pending)),
                    Err(error) => {
                        out.push(WorkerOut::Log(format!(
                            "apple mix not sent: {}",
                            error_name(&error)
                        )));
                        self.fail_mix(&error, out);
                    }
                }
            }
            MixPhase::SeedSongs => {
                let tracks: Vec<TrackMeta> =
                    page.songs.into_iter().map(|song| song.track).collect();
                let next = if let Some(job) = self.mix.as_mut() {
                    job.seed_songs = tracks;
                    job.similar.pop_front()
                } else {
                    None
                };
                match next {
                    Some(id) => self.start_similar_mix(id, out),
                    None => self.finish_mix(out),
                }
            }
            MixPhase::Similar(_) => {
                let tracks: Vec<TrackMeta> =
                    page.songs.into_iter().map(|song| song.track).collect();
                let next = if let Some(job) = self.mix.as_mut() {
                    job.bands.push(tracks);
                    job.similar.pop_front()
                } else {
                    None
                };
                match next {
                    Some(id) => self.start_similar_mix(id, out),
                    None => self.finish_mix(out),
                }
            }
        }
    }

    /// Starts the next similar artist's top songs; when that read cannot start, sends the bands already held instead.
    pub(super) fn start_similar_mix(&mut self, id: CatalogId, out: &mut Vec<WorkerOut>) {
        let Some(storefront) = self.storefront.clone() else {
            self.finish_or_fail_mix(&CatalogError::Stopped, out);
            return;
        };
        match self.catalog.artist_songs_only(&storefront, &id) {
            Ok(pending) => self
                .waiting
                .push(Waiting::Mix(MixPhase::Similar(id), pending)),
            Err(error) => {
                out.push(WorkerOut::Log(format!(
                    "apple mix similar read not sent: {}",
                    error_name(&error)
                )));
                self.finish_or_fail_mix(&error, out);
            }
        }
    }

    pub(super) fn finish_or_fail_mix(&mut self, error: &CatalogError, out: &mut Vec<WorkerOut>) {
        if self.mix.as_ref().is_some_and(job_has_tracks) {
            self.finish_mix(out);
        } else {
            self.fail_mix(error, out);
        }
    }

    pub(super) fn finish_mix(&mut self, out: &mut Vec<WorkerOut>) {
        let Some(job) = self.mix.take() else {
            return;
        };
        let tracks = interleave_mix(&job);
        if tracks.is_empty() {
            out.push(WorkerOut::Event(AppleEvent::MixFailed {
                request: job.request,
                failure: AppleMixFailure::Empty,
            }));
            return;
        }
        let pairs: Vec<(CatalogId, Vec<AppleArtistCredit>)> = tracks
            .iter()
            .filter_map(|track| match &track.identity {
                TrackIdentity::Catalog(id) => self
                    .artist_of
                    .get(id)
                    .map(|credits| (id.clone(), credits.clone())),
                _ => None,
            })
            .collect();
        out.push(WorkerOut::Event(AppleEvent::MixReady {
            request: job.request,
            tracks,
        }));
        // After the tracks so the page has made its songs before their credited artists arrive, letting a later
        // autoplay batch start from one of these Apple songs.
        if !pairs.is_empty() {
            out.push(WorkerOut::Event(AppleEvent::TrackArtists(pairs)));
        }
    }

    pub(super) fn fail_mix(&mut self, error: &CatalogError, out: &mut Vec<WorkerOut>) {
        let Some(job) = self.mix.take() else {
            return;
        };
        let failure = match error {
            CatalogError::TooManyInFlight | CatalogError::Busy => AppleMixFailure::AppleBusy,
            CatalogError::NotFound => AppleMixFailure::NotFound,
            _ => AppleMixFailure::AppleUnavailable,
        };
        out.push(WorkerOut::Event(AppleEvent::MixFailed {
            request: job.request,
            failure,
        }));
    }
}
