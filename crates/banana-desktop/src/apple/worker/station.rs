//! The next songs of a station, queued by the page like any other Apple songs.

use super::*;

/// How long a station waits for a free request.
const PATIENCE: Duration = Duration::from_secs(5);

/// One question to a station. Apple counts the songs it names as handed out, so it is sent once and never repeated.
pub(super) struct StationJob {
    request: u32,
    station: SourceId,
    since: Instant,
    /// The read, once it is sent.
    pending: Option<Pending<SongList>>,
}

impl<P: HelperPort> Worker<P> {
    pub(super) fn start_station(
        &mut self,
        request: u32,
        reference: &ResourceRef,
        out: &mut Vec<WorkerOut>,
    ) {
        if self.station.is_some() {
            out.push(station_failed(request, AppleMixFailure::AppleBusy));
            return;
        }
        let station = self
            .browse
            .detail_refs
            .get(&reference.id)
            .filter(|record| record.generation == self.browse.generation)
            .and_then(|record| match &record.target {
                DetailTarget::Station(id) => SourceId::new(id.clone()).ok(),
                _ => None,
            });
        let Some(station) = station else {
            out.push(station_failed(request, AppleMixFailure::NotFound));
            return;
        };
        self.station = Some(StationJob {
            request,
            station,
            since: Instant::now(),
            pending: None,
        });
        self.drive_station(out);
    }

    pub(super) fn drive_station(&mut self, out: &mut Vec<WorkerOut>) {
        let Some(mut job) = self.station.take() else {
            return;
        };
        let result = match &job.pending {
            Some(pending) => match pending.try_result() {
                None => {
                    self.station = Some(job);
                    return;
                }
                Some(result) => result,
            },
            None => match self.catalog.station_tracks(&job.station) {
                Ok(pending) => {
                    job.pending = Some(pending);
                    self.station = Some(job);
                    return;
                }
                // Nothing was sent yet, so this one can wait for its turn.
                Err(CatalogError::TooManyInFlight) if job.since.elapsed() < PATIENCE => {
                    self.station = Some(job);
                    return;
                }
                Err(error) => Err(error),
            },
        };
        match result {
            Ok(list) => self.station_answered(job.request, list, out),
            Err(error) => {
                out.push(WorkerOut::Log(format!(
                    "apple station failed: {}",
                    error_name(&error)
                )));
                let failure = match error {
                    CatalogError::TooManyInFlight
                    | CatalogError::Busy
                    | CatalogError::RateLimited => AppleMixFailure::AppleBusy,
                    CatalogError::NotFound => AppleMixFailure::NotFound,
                    _ => AppleMixFailure::AppleUnavailable,
                };
                out.push(station_failed(job.request, failure));
            }
        }
    }

    fn station_answered(&mut self, request: u32, list: SongList, out: &mut Vec<WorkerOut>) {
        self.register_songs(&list.songs);
        self.remember_albums(&list.songs);
        self.remember_artists(&artist_pairs(&list.songs));
        let mut seen = HashSet::new();
        let tracks: Vec<TrackMeta> = list
            .songs
            .into_iter()
            .map(|song| song.track)
            .filter(|track| seen.insert(track.identity.clone()))
            .take(MAX_APPLE_STATION_TRACKS)
            .collect();
        if tracks.is_empty() {
            out.push(station_failed(request, AppleMixFailure::Empty));
            return;
        }
        let ids = catalog_ids(&tracks);
        out.push(WorkerOut::Event(AppleEvent::StationReady {
            request,
            tracks,
        }));
        // After the tracks, so the host lists the songs when their artists arrive.
        self.artist_links_for(ids, out);
    }
}

fn station_failed(request: u32, failure: AppleMixFailure) -> WorkerOut {
    WorkerOut::Event(AppleEvent::StationFailed { request, failure })
}
