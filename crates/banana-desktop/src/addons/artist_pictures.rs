//! Small Discord pictures: keep answers by artist, and learn a Spotify track's first artist when needed.

use super::{Addons, LIMIT_REST, Request, Running, SPOTIFY_SOURCE, listed};
use banana_addon::{AddonArtist, AddonTrack, Capability, ErrorCode, HostMessage, to_artist_view};
use banana_api::{ApiError, covers, soundcloud};
use banana_core::{
    discord::SmallImage,
    ids::{EntryId, TrackIdentity},
    session::QueueSnapshot,
    soundcloud::Permalink,
};
use std::{
    collections::{BTreeMap, VecDeque},
    time::{Duration, Instant},
};

const ARTISTS: usize = 256;
const TRACKS: usize = 2048;
const RETRY: Duration = Duration::from_secs(60);
const PLAYING_FOR: Duration = Duration::from_secs(3);
const SOUNDCLOUD: &str = "soundcloud";

struct Listening {
    entry: EntryId,
    since: Instant,
    start_ms: u32,
    last_ms: u32,
}

#[derive(Default)]
pub(crate) struct ArtistListening(Option<Listening>);

/// A running add-on and the account generation that supplied an artist picture.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ArtistPictureScope(pub u64, pub u32);

impl ArtistListening {
    /// Wait for real playback, even when the track starts at a restored or sought position.
    pub(crate) fn ready<'a>(
        &mut self,
        snapshot: &'a QueueSnapshot,
        enabled: bool,
        image: SmallImage,
        now: Instant,
    ) -> Option<&'a TrackIdentity> {
        let QueueSnapshot::Open {
            current: Some(entry),
            playing: true,
            play_pending: false,
            held: false,
            position_ms,
            ..
        } = snapshot
        else {
            self.0 = None;
            return None;
        };
        if self.0.as_ref().is_none_or(|listening| {
            listening.entry != entry.entry.id || *position_ms < listening.last_ms
        }) {
            self.0 = Some(Listening {
                entry: entry.entry.id,
                since: now,
                start_ms: *position_ms,
                last_ms: *position_ms,
            });
        }
        let listening = self.0.as_mut()?;
        listening.last_ms = *position_ms;
        (enabled
            && image == SmallImage::Artist
            && now >= listening.since + PLAYING_FOR
            && *position_ms > listening.start_ms)
            .then_some(&entry.entry.track.identity)
    }
}

enum Answer {
    Kept(Option<String>),
    RetryAt(Instant),
}

/// Keep misses as well as pictures. Evict individual older names without dropping the rest.
struct Memo<const LIMIT: usize> {
    values: BTreeMap<String, Answer>,
    order: VecDeque<String>,
}

impl<const LIMIT: usize> Default for Memo<LIMIT> {
    fn default() -> Self {
        Self {
            values: BTreeMap::new(),
            order: VecDeque::new(),
        }
    }
}

impl<const LIMIT: usize> Memo<LIMIT> {
    fn keep(&mut self, key: String, answer: Answer) {
        if let Some(value) = self.values.get_mut(&key) {
            *value = answer;
            return;
        }
        if self.order.len() == LIMIT
            && let Some(first) = self.order.pop_front()
        {
            self.values.remove(&first);
        }
        self.order.push_back(key.clone());
        self.values.insert(key, answer);
    }

    fn named(&self, key: &str) -> Option<&str> {
        match self.values.get(key)? {
            Answer::Kept(answer) => answer.as_deref(),
            Answer::RetryAt(_) => None,
        }
    }

    fn attempt(&self, key: &str, now: Instant) -> Option<Attempt> {
        let retried = match self.values.get(key) {
            None => false,
            Some(Answer::RetryAt(when)) if now >= *when => true,
            _ => return None,
        };
        Some(Attempt {
            key: key.to_owned(),
            retried,
        })
    }

    fn failed(&mut self, attempt: Attempt, now: Instant) {
        let answer = if attempt.retried {
            Answer::Kept(None)
        } else {
            Answer::RetryAt(now + RETRY)
        };
        self.keep(attempt.key, answer);
    }
}

struct Attempt {
    key: String,
    retried: bool,
}

#[derive(Default)]
pub(super) struct AddonPictures {
    epoch: u32,
    tracks: Memo<TRACKS>,
    pictures: Memo<ARTISTS>,
    pending: Option<(Request, Attempt)>,
}

impl AddonPictures {
    pub(super) fn clear(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.tracks = Memo::default();
        self.pictures = Memo::default();
        // Keep the slot until the reply or timeout, so two requests never share it.
    }

    pub(super) fn epoch(&self) -> u32 {
        self.epoch
    }

    pub(super) fn tracks(&mut self, named: &[AddonTrack], plays: bool) {
        for track in named {
            if let Some(artist) = listed::first_spotify_artist(track, plays) {
                self.tracks
                    .keep(track.id.clone(), Answer::Kept(Some(artist)));
            }
        }
    }

    pub(super) fn page(
        &mut self,
        source: &str,
        artist: &banana_addon::ProviderArtistView,
        url: Option<&str>,
    ) {
        let (key, picture) = match source {
            SPOTIFY_SOURCE => (
                artist.id.clone(),
                url.and_then(|url| covers::cover_url(source, url)),
            ),
            SOUNDCLOUD => (
                artist.permalink.clone(),
                url.and_then(soundcloud::artist_picture_url),
            ),
            _ => return,
        };
        self.pictures.keep(key, Answer::Kept(picture));
    }

    fn take(&mut self, epoch: u32) -> Option<(Request, Attempt)> {
        self.pending.take().filter(|_| epoch == self.epoch)
    }

    pub(super) fn finished(&mut self, epoch: u32, reply: super::Reply<'_>, now: Instant) {
        let Some((request, attempt)) = self.take(epoch) else {
            return;
        };
        let memo_picture = matches!(request, Request::DiscordArtist);
        match reply {
            super::Reply::Artist { artist, .. } if memo_picture => {
                self.artist_answer(attempt, artist);
            }
            super::Reply::Tracks(tracks) if !memo_picture => {
                let credit = tracks
                    .iter()
                    .find(|track| track.id == attempt.key)
                    .and_then(|track| listed::first_spotify_artist(track, true));
                // A search may have learned this track while Resolve was on its way.
                if self.tracks.named(&attempt.key).is_none() {
                    self.tracks.keep(attempt.key, Answer::Kept(credit));
                }
            }
            super::Reply::Error(ErrorCode::NotFound | ErrorCode::SignedOut) => {
                self.keep_failure(request, attempt, None);
            }
            _ => self.keep_failure(request, attempt, Some(now)),
        }
    }

    fn artist_answer(&mut self, attempt: Attempt, artist: &AddonArtist) {
        // Never use a picture of a different profile, or replace a page's picture with a late miss.
        if self.pictures.named(&attempt.key).is_some() {
            return;
        }
        let picture = to_artist_view(SPOTIFY_SOURCE, artist)
            .filter(|view| view.id == attempt.key)
            .and_then(|_| covers::cover_url(SPOTIFY_SOURCE, artist.avatar_url.as_deref()?));
        self.pictures.keep(attempt.key, Answer::Kept(picture));
    }

    fn keep_failure(&mut self, request: Request, attempt: Attempt, retry: Option<Instant>) {
        fn keep<const LIMIT: usize>(
            memo: &mut Memo<LIMIT>,
            attempt: Attempt,
            retry: Option<Instant>,
        ) {
            if memo.named(&attempt.key).is_some() {
                return;
            }
            match retry {
                Some(now) => memo.failed(attempt, now),
                None => memo.keep(attempt.key, Answer::Kept(None)),
            }
        }
        match request {
            Request::DiscordArtist => keep(&mut self.pictures, attempt, retry),
            _ => keep(&mut self.tracks, attempt, retry),
        }
    }

    pub(super) fn timed_out(&mut self, epoch: u32, now: Instant) {
        self.finished(epoch, super::Reply::Error(ErrorCode::Offline), now);
    }
}

impl Running {
    fn start_artist_picture(&mut self, track: &str, now: Instant) {
        if !self.ready()
            || self.library_epoch().is_none()
            || self
                .account
                .as_ref()
                .is_some_and(|account| account.wait.is_some() || account.doubted)
            || self.is_limited(now)
            || !self.pending.is_empty()
            || self.waiting.is_some()
            || self.waiting_catalog.is_some()
        {
            return;
        }
        let (request, attempt) = match self.artist.tracks.named(track) {
            Some(artist) if self.capabilities.contains(&Capability::Browse) => (
                Request::DiscordArtist,
                self.artist.pictures.attempt(artist, now),
            ),
            None if self.capabilities.contains(&Capability::Resolve) => (
                Request::DiscordTrack,
                self.artist.tracks.attempt(track, now),
            ),
            _ => return,
        };
        let Some(attempt) = attempt else {
            return;
        };
        self.artist.pending = if self.send(
            request,
            |id| match request {
                Request::DiscordArtist => HostMessage::Artist {
                    id,
                    target: attempt.key.clone(),
                },
                _ => HostMessage::Resolve {
                    id,
                    url: attempt.key.clone(),
                },
            },
            now,
        ) {
            Some((request, attempt))
        } else {
            self.artist.keep_failure(request, attempt, Some(now));
            None
        };
    }
}

#[derive(Default)]
pub(super) struct PublicPictures {
    pictures: Memo<ARTISTS>,
    pending: Option<Attempt>,
    limited_until: Option<Instant>,
}

impl Addons {
    fn artist_source(&self, source: &str) -> Option<&Running> {
        self.slots
            .values()
            .filter_map(|slot| slot.running.as_ref())
            .find(|running| running.source == source)
    }

    /// The address both the card and its preview use for this song.
    pub fn artist_picture(&self, song: &TrackIdentity) -> Option<&str> {
        match song {
            TrackIdentity::SoundCloud(track) => {
                let profile = soundcloud::artist_profile(track)?;
                self.artist_source(SOUNDCLOUD)
                    .and_then(|running| running.artist.pictures.named(profile))
                    .or_else(|| self.soundcloud_artists.pictures.named(profile))
            }
            TrackIdentity::Addon(track) if track.source() == SPOTIFY_SOURCE => {
                let running = self.artist_source(SPOTIFY_SOURCE)?;
                let id = running.artist.tracks.named(track.id())?;
                running.artist.pictures.named(id)
            }
            _ => None,
        }
    }

    /// Stays the same on cache eviction, but changes when the add-on stops or clears its account.
    pub(crate) fn artist_picture_scope(&self, song: &TrackIdentity) -> Option<ArtistPictureScope> {
        let running = match song {
            TrackIdentity::Addon(track) if track.source() == SPOTIFY_SOURCE => {
                self.artist_source(SPOTIFY_SOURCE)?
            }
            TrackIdentity::SoundCloud(track) => {
                let profile = soundcloud::artist_profile(track)?;
                let running = self.artist_source(SOUNDCLOUD)?;
                // A public oEmbed picture does not belong to the add-on's account.
                if running.artist.pictures.named(profile).is_none()
                    && self.soundcloud_artists.pictures.named(profile).is_some()
                {
                    return None;
                }
                running
            }
            _ => return None,
        };
        Some(ArtistPictureScope(running.run, running.artist.epoch()))
    }

    /// Reserves the single background slot. A public SoundCloud lookup is returned for the caller's worker.
    pub fn request_artist_picture(
        &mut self,
        song: &TrackIdentity,
        now: Instant,
    ) -> Option<Permalink> {
        if self.soundcloud_artists.pending.is_some()
            || self
                .artist_source(SPOTIFY_SOURCE)
                .is_some_and(|running| running.artist.pending.is_some())
            || self.artist_picture(song).is_some()
        {
            return None;
        }
        match song {
            TrackIdentity::SoundCloud(track) => {
                if self
                    .soundcloud_artists
                    .limited_until
                    .is_some_and(|until| now < until)
                    || self.artist_source(SOUNDCLOUD).is_some_and(|running| {
                        running.is_limited(now)
                            || !running.pending.is_empty()
                            || running.waiting.is_some()
                            || running.waiting_catalog.is_some()
                    })
                {
                    return None;
                }
                let profile = soundcloud::artist_profile(track)?;
                if self.artist_source(SOUNDCLOUD).is_some_and(|running| {
                    matches!(
                        running.artist.pictures.values.get(profile),
                        Some(Answer::Kept(_))
                    )
                }) {
                    return None;
                }
                let attempt = self.soundcloud_artists.pictures.attempt(profile, now)?;
                self.soundcloud_artists.pending = Some(attempt);
                Some(track.clone())
            }
            TrackIdentity::Addon(track) if track.source() == SPOTIFY_SOURCE => {
                if let Some(running) = self
                    .slots
                    .values_mut()
                    .filter_map(|slot| slot.running.as_mut())
                    .find(|running| running.source == SPOTIFY_SOURCE)
                {
                    running.start_artist_picture(track.id(), now);
                }
                None
            }
            _ => None,
        }
    }

    /// The profile is public and independent of an add-on account.
    pub fn soundcloud_artist_picture(
        &mut self,
        track: &Permalink,
        result: Result<Option<String>, ApiError>,
        now: Instant,
    ) {
        let public = &mut self.soundcloud_artists;
        if !public
            .pending
            .as_ref()
            .is_some_and(|attempt| Some(attempt.key.as_str()) == soundcloud::artist_profile(track))
        {
            return;
        }
        let Some(attempt) = public.pending.take() else {
            return;
        };
        match result {
            Ok(picture) => {
                let picture = picture.as_deref().and_then(soundcloud::artist_picture_url);
                public.pictures.keep(attempt.key, Answer::Kept(picture));
            }
            Err(ApiError::NotFound) => public.pictures.keep(attempt.key, Answer::Kept(None)),
            Err(ApiError::RateLimited { retry_after_ms }) => {
                let rest = retry_after_ms.map_or(LIMIT_REST, Duration::from_millis);
                public.limited_until = now
                    .checked_add(rest)
                    .or_else(|| now.checked_add(LIMIT_REST));
                public.pictures.failed(attempt, now);
            }
            Err(_) => public.pictures.failed(attempt, now),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discord_artist_memo_keeps_misses_and_evicts_only_the_oldest() {
        let mut memo = Memo::<2>::default();
        let now = Instant::now();
        memo.keep("old".into(), Answer::Kept(Some("picture".into())));
        memo.keep("miss".into(), Answer::Kept(None));
        memo.keep("miss".into(), Answer::Kept(None));
        assert!(memo.attempt("old", now).is_none());
        memo.keep("new".into(), Answer::Kept(Some("picture".into())));
        assert_eq!(memo.values.len(), 2);
        assert!(memo.attempt("old", now).is_some());
        assert!(memo.attempt("miss", now).is_none());
        assert_eq!(memo.named("new"), Some("picture"));
    }
}
