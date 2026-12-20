//! Playing an artist: reading their albums and songs into one bounded queue.

use super::*;

pub(super) const ARTIST_PLAY_MAX_ALBUM_PAGES: usize = 8;
pub(super) const ARTIST_PLAY_MAX_TRACK_PAGES: usize = 60;
pub(super) const ARTIST_PLAY_MAX_SONGS: usize = 1000;
pub(super) const ARTIST_PLAY_GAP: Duration = Duration::from_millis(250);
pub(super) const ARTIST_PLAY_BUDGET: Duration = Duration::from_secs(120);

#[derive(Clone, Default)]
pub(super) struct ArtistRecordings {
    pub(super) ids: HashSet<TrackIdentity>,
    pub(super) isrcs: HashSet<String>,
    pub(super) durations: HashMap<String, Vec<u32>>,
}

impl ArtistRecordings {
    pub(super) fn insert(&mut self, song: &AppleSong) -> bool {
        let id_seen = !self.ids.insert(song.track.identity.clone());
        let isrc_seen = song
            .isrc
            .as_ref()
            .is_some_and(|code| !self.isrcs.insert(code.clone()));
        if id_seen || isrc_seen {
            return false;
        }
        if let Some(ms) = song.track.duration_ms.filter(|ms| *ms > 0) {
            let name = song
                .track
                .title
                .as_str()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase();
            let durations = self.durations.entry(name).or_default();
            if durations.iter().any(|prev| prev.abs_diff(ms) <= 2000) {
                return false;
            }
            durations.push(ms);
        }
        true
    }
}

pub(super) struct ArtistPlayJob {
    pub(super) request: u32,
    pub(super) artist: CatalogId,
    pub(super) deadline: Duration,
    pub(super) album_offset: Option<u32>,
    pub(super) album_pages: usize,
    pub(super) album_limit: u8,
    pub(super) albums: VecDeque<apple_json::ArtistRelease>,
    pub(super) track_offset: u32,
    pub(super) track_pages: usize,
    pub(super) unverified: Vec<AppleSong>,
    pub(super) recordings: ArtistRecordings,
    pub(super) count: usize,
    pub(super) retries: u32,
}

pub(super) enum ArtistPlayRead {
    Albums(Pending<apple_json::ArtistAlbumsPage>),
    Tracks(Pending<TrackPage>),
    Credits(Pending<SongList>),
}

pub(super) enum ArtistPlayPage {
    Albums(apple_json::ArtistAlbumsPage),
    Tracks(TrackPage),
    Credits(SongList),
}

impl ArtistPlayRead {
    pub(super) fn result(&self) -> Option<Result<ArtistPlayPage, CatalogError>> {
        match self {
            Self::Albums(pending) => pending.try_result().map(|r| r.map(ArtistPlayPage::Albums)),
            Self::Tracks(pending) => pending.try_result().map(|r| r.map(ArtistPlayPage::Tracks)),
            Self::Credits(pending) => pending.try_result().map(|r| r.map(ArtistPlayPage::Credits)),
        }
    }
}

pub(super) fn credit_matches(song: &AppleSong, artist: &CatalogId) -> bool {
    song.artists.iter().any(|credit| &credit.id == artist)
}

impl<P: HelperPort> Worker<P> {
    pub(super) fn start_artist_play(
        &mut self,
        request: u32,
        artist: CatalogId,
        out: &mut Vec<WorkerOut>,
    ) {
        self.artist_play = None;
        let Some((_, recordings, count)) =
            self.artist_play_seeds.iter().find(|(id, ..)| id == &artist)
        else {
            Self::emit_artist_play(request, Vec::new(), true, out);
            return;
        };
        self.artist_play = Some(ArtistPlayJob {
            request,
            artist,
            deadline: self.now() + ARTIST_PLAY_BUDGET,
            album_offset: Some(0),
            album_pages: 0,
            album_limit: 100,
            albums: VecDeque::new(),
            track_offset: 0,
            track_pages: 0,
            unverified: Vec::new(),
            recordings: recordings.clone(),
            count: *count,
            retries: 0,
        });
    }

    pub(super) fn emit_artist_play(
        request: u32,
        tracks: Vec<TrackMeta>,
        done: bool,
        out: &mut Vec<WorkerOut>,
    ) {
        out.push(WorkerOut::Event(AppleEvent::ArtistPlay {
            request,
            tracks,
            done,
        }));
    }

    pub(super) fn drive_artist_play(&mut self, out: &mut Vec<WorkerOut>) {
        let now = self.now();
        if let Some((request, read)) = self.artist_play_read.take() {
            let Some(result) = read.result() else {
                self.artist_play_read = Some((request, read));
                return;
            };
            self.artist_play_ready = self.artist_play_ready.max(now + ARTIST_PLAY_GAP);
            if let Some(mut job) = self.artist_play.take() {
                if job.request == request && now < job.deadline {
                    self.settle_artist_play(&mut job, result, out);
                }
                self.artist_play = Some(job);
            }
        }
        let Some(mut job) = self.artist_play.take() else {
            return;
        };
        if now >= job.deadline || job.count >= ARTIST_PLAY_MAX_SONGS {
            Self::emit_artist_play(job.request, Vec::new(), true, out);
            return;
        }
        let Some(storefront) = &self.storefront else {
            Self::emit_artist_play(job.request, Vec::new(), true, out);
            return;
        };
        if now < self.artist_play_ready
            || self.catalog.in_flight() >= MAX_IN_FLIGHT - ARTIST_REF_RESERVE
        {
            self.artist_play = Some(job);
            return;
        }
        let read = if !job.unverified.is_empty() {
            let ids: Vec<_> = job
                .unverified
                .iter()
                .filter_map(|song| match &song.track.identity {
                    TrackIdentity::Catalog(id) if song.artists.is_empty() => Some(id.clone()),
                    _ => None,
                })
                .collect();
            self.catalog
                .songs_with_artists(storefront, &ids)
                .map(ArtistPlayRead::Credits)
        } else if let Some(offset) = job.album_offset {
            self.catalog
                .catalog_artist_albums(storefront, &job.artist, job.album_limit, offset)
                .map(ArtistPlayRead::Albums)
        } else if let Some(album) = job
            .albums
            .front()
            .filter(|_| job.track_pages < ARTIST_PLAY_MAX_TRACK_PAGES)
        {
            self.catalog
                .catalog_album_tracks(
                    storefront,
                    &album.id,
                    MAX_LOOKUP_IDS as u8,
                    job.track_offset,
                    None,
                )
                .map(ArtistPlayRead::Tracks)
        } else {
            Self::emit_artist_play(job.request, Vec::new(), true, out);
            return;
        };
        match read {
            Ok(read) => self.artist_play_read = Some((job.request, read)),
            Err(CatalogError::TooManyInFlight | CatalogError::Busy) => {
                self.artist_play_ready = now + ARTIST_PLAY_GAP
            }
            Err(error) => {
                self.artist_play_ready = now + ARTIST_PLAY_GAP;
                self.settle_artist_play(&mut job, Err(error), out);
            }
        }
        self.artist_play = Some(job);
    }

    pub(super) fn settle_artist_play(
        &mut self,
        job: &mut ArtistPlayJob,
        result: Result<ArtistPlayPage, CatalogError>,
        out: &mut Vec<WorkerOut>,
    ) {
        if matches!(result, Err(CatalogError::RateLimited)) {
            self.artist_play_ready = self.now() + Duration::from_secs(1 << job.retries.min(2));
            if job.retries < 3 {
                job.retries += 1;
                return;
            }
            job.deadline = self.now();
            return;
        }
        job.retries = 0;
        match result {
            Ok(ArtistPlayPage::Albums(page)) => {
                job.albums.extend(page.albums);
                job.album_pages += 1;
                job.album_offset = page
                    .next_offset
                    .filter(|_| job.album_pages < ARTIST_PLAY_MAX_ALBUM_PAGES);
                if job.album_offset.is_none() {
                    Self::order_artist_albums(job);
                }
            }
            Ok(ArtistPlayPage::Tracks(page)) => {
                job.track_pages += 1;
                Self::advance_artist_album(job, page.next_offset);
                let songs: Vec<_> = page
                    .tracks
                    .into_iter()
                    .filter_map(|row| match row {
                        BrowseTrack::Catalog(song)
                            if song.artists.is_empty() || credit_matches(&song, &job.artist) =>
                        {
                            Some(song)
                        }
                        _ => None,
                    })
                    .take(MAX_LOOKUP_IDS)
                    .collect();
                if songs.iter().any(|song| song.artists.is_empty()) {
                    job.unverified = songs;
                } else {
                    self.append_artist_songs(job, songs, out);
                }
            }
            Ok(ArtistPlayPage::Credits(list)) => {
                let verified: HashSet<_> = list
                    .songs
                    .into_iter()
                    .filter(|song| credit_matches(song, &job.artist))
                    .map(|song| song.track.identity)
                    .collect();
                let songs = std::mem::take(&mut job.unverified)
                    .into_iter()
                    .filter(|song| {
                        !song.artists.is_empty() || verified.contains(&song.track.identity)
                    });
                self.append_artist_songs(job, songs, out);
            }
            Err(_) if !job.unverified.is_empty() => {
                let songs = std::mem::take(&mut job.unverified)
                    .into_iter()
                    .filter(|song| !song.artists.is_empty());
                self.append_artist_songs(job, songs, out);
            }
            Err(CatalogError::ResponseTooLarge)
                if job.album_offset.is_some() && job.album_limit > 25 =>
            {
                job.album_limit = 25;
            }
            Err(_) if job.album_offset.take().is_some() => Self::order_artist_albums(job),
            Err(_) => {
                job.track_pages += 1;
                Self::advance_artist_album(job, None);
            }
        }
    }

    pub(super) fn order_artist_albums(job: &mut ArtistPlayJob) {
        let mut ids = HashSet::new();
        job.albums.retain(|album| ids.insert(album.id.clone()));
        job.albums
            .make_contiguous()
            .sort_by_key(|album| (album.single, std::cmp::Reverse(album.released)));
    }

    pub(super) fn advance_artist_album(job: &mut ArtistPlayJob, offset: Option<u32>) {
        if offset.is_none() {
            job.albums.pop_front();
        }
        job.track_offset = offset.unwrap_or(0);
    }

    pub(super) fn append_artist_songs(
        &mut self,
        job: &mut ArtistPlayJob,
        songs: impl IntoIterator<Item = AppleSong>,
        out: &mut Vec<WorkerOut>,
    ) {
        let songs: Vec<_> = songs
            .into_iter()
            .filter(|song| job.recordings.insert(song))
            .take(ARTIST_PLAY_MAX_SONGS - job.count)
            .collect();
        self.register_songs(&songs);
        let tracks: Vec<_> = songs.into_iter().map(|song| song.track).collect();
        job.count += tracks.len();
        if !tracks.is_empty() {
            Self::emit_artist_play(job.request, tracks, false, out);
        }
    }
}
