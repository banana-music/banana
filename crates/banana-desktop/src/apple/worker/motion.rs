//! The motion header of an artist page: the still frame and the clip, downloaded on their own thread when the page asks
//! and held in memory only while it is wanted.

use super::*;
use crate::art::ArtKind;
use apple_json::AppleArtistMotion;
use banana_apple::motion::fetch_clip;

/// The artists whose motion header the worker can still fetch: a few more than the pages the page keeps.
pub(super) const MAX_MOTION_ARTISTS: usize = 16;
/// The still frame asked for. It fills the header until the clip plays, and instead of it with reduced motion.
const STILL_WIDE: (u16, u16) = (1920, 1080);
const STILL_NARROW: (u16, u16) = (1280, 720);

impl<P: HelperPort> Worker<P> {
    /// Keeps the motion header of a page that goes out, and says whether it has one Banana can show.
    pub(super) fn remember_motion(&mut self, page: &AppleArtist) -> bool {
        self.artist_motion.retain(|(artist, _)| artist != &page.id);
        let Some(motion) = page
            .motion
            .as_ref()
            .filter(|motion| editorial_source(Some(&motion.still), STILL_WIDE, false).is_some())
        else {
            return false;
        };
        self.artist_motion
            .push_back((page.id.clone(), motion.clone()));
        while self.artist_motion.len() > MAX_MOTION_ARTISTS {
            self.artist_motion.pop_front();
        }
        true
    }

    /// Starts the download the page asked for. The header held before is dropped first, which also stops its download.
    pub(super) fn start_artist_motion(
        &mut self,
        request: u32,
        artist: CatalogId,
        wide: bool,
        still_only: bool,
        out: &mut Vec<WorkerOut>,
    ) {
        let ticket = self.art.store.begin_motion();
        let none = || {
            WorkerOut::Event(AppleEvent::ArtistMotion {
                request,
                still: None,
                video: None,
            })
        };
        let Some(motion) = self
            .artist_motion
            .iter()
            .find(|(known, _)| known == &artist)
            .map(|(_, motion)| motion.clone())
        else {
            out.push(none());
            return;
        };
        let pipe = Arc::clone(&self.art);
        let tx = self.tx.clone();
        let spawned = std::thread::Builder::new()
            .name("apple-motion".into())
            .spawn(move || {
                pipe.fetch_motion_header(&motion, ticket, wide, still_only, |still, video| {
                    let _ = tx.send(WorkerMsg::Motion {
                        request,
                        ticket,
                        still,
                        video,
                    });
                });
            });
        if spawned.is_err() {
            out.push(none());
        }
    }
}

impl ArtPipe {
    /// Downloads the still frame and then, unless only the still is wanted, the clip, telling `done` after each. A still
    /// that cannot be had ends it with neither; a clip that cannot leaves the still.
    pub(super) fn fetch_motion_header(
        &self,
        motion: &AppleArtistMotion,
        ticket: u64,
        wide: bool,
        still_only: bool,
        mut done: impl FnMut(Option<String>, Option<String>),
    ) {
        let size = if wide { STILL_WIDE } else { STILL_NARROW };
        let still = editorial_source(Some(&motion.still), size, false)
            .and_then(|url| self.fetcher.fetch(&url).ok())
            .filter(|bytes| bytes.len() as u64 <= MAX_ART_BYTES)
            .and_then(|bytes| {
                let kind = match sniff(&bytes)? {
                    banana_apple::art::ArtKind::Jpeg => ArtKind::Jpeg,
                    banana_apple::art::ArtKind::Png => ArtKind::Png,
                };
                self.store.put_motion_still(ticket, kind, bytes)
            });
        done(still.clone(), None);
        if still.is_none() || still_only {
            return;
        }
        let wanted = || self.store.motion_wanted(ticket);
        let Ok(clip) = fetch_clip(&*self.fetcher, &motion.playlist, wide, &wanted) else {
            return;
        };
        if let Some(video) = self.store.put_motion_clip(ticket, clip) {
            done(still, Some(video));
        }
    }
}
