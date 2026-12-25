//! Apple Music's look for Spotify and SoundCloud artist pages: the video, logo and banner Apple shows for the same artist
//! (docs/ipc.md, Artist look). The router does no I/O. It checks the listener's choice and queues the page's requests
//! for the desktop, which asks Apple, and answers with nothing when it may not ask.

use crate::Router;
use banana_ipc::{ArtistLookAsk, Inbound, Outbound};

/// Turns the whole feature off: no setting, no question on the page and no request to Apple. For the day Apple asks
/// Banana to stop (docs/FEASIBILITY-AND-RIGHTS.md).
pub const APPLE_ARTIST_LOOK: bool = true;
/// Requests the desktop has not taken yet, which it does at every step. One more is answered with nothing at once. The
/// desktop itself asks only for the newest of the looks that wait there.
const MAX_WAITING: usize = 8;

/// What the desktop is asked to do, taken with [`Router::take_artist_look_requests`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArtistLookRequest {
    /// Find the artist of `ask` at Apple Music and answer `artistLook` with `request`.
    Look { request: u32, ask: ArtistLookAsk },
    /// The video of the look answered to `look`, answered with `artistLookMotion` and `request`.
    Motion {
        request: u32,
        look: u32,
        wide: bool,
        still_only: bool,
    },
    /// The page shows no video any more: drop the clip.
    CancelMotion,
    /// The listener turned it off: ask for nothing more, and drop every answer kept and the video. The pictures leave
    /// memory like any other cover.
    Forget,
}

#[derive(Debug, Default)]
pub(crate) struct ArtistLooks {
    /// The desktop can ask Apple. Without it every look is answered with nothing.
    enabled: bool,
    requests: Vec<ArtistLookRequest>,
}

fn nothing(request: u32) -> Outbound {
    Outbound::ArtistLook {
        request,
        banner: None,
        logo: None,
        motion: false,
    }
}

impl Router {
    /// The desktop can ask Apple Music for artist looks. Without this every `artistLook` is answered with nothing.
    pub fn enable_artist_look(&mut self) {
        self.artist_looks.enabled = true;
    }

    /// The requests queued since the last call, oldest first.
    pub fn take_artist_look_requests(&mut self) -> Vec<ArtistLookRequest> {
        std::mem::take(&mut self.artist_looks.requests)
    }

    /// Whether Banana may ask Apple now: the build has the feature and the listener said yes.
    fn artist_look_on(&self) -> bool {
        APPLE_ARTIST_LOOK && self.artist_looks.enabled && self.prefs.apple_artist_look == Some(true)
    }

    /// What the settings message says: left out without the feature, else the listener's choice or `null`.
    pub(crate) fn artist_look_setting(&self) -> Option<Option<bool>> {
        APPLE_ARTIST_LOOK.then_some(self.prefs.apple_artist_look)
    }

    /// The listener's yes or no, from the question or Settings.
    pub(crate) fn set_artist_look(&mut self, on: bool) -> Vec<Outbound> {
        if APPLE_ARTIST_LOOK && self.prefs.apple_artist_look != Some(on) {
            self.prefs.apple_artist_look = Some(on);
            self.prefs_dirty = true;
            if !on {
                self.artist_looks.requests.clear();
                if self.artist_looks.enabled {
                    self.artist_looks.requests.push(ArtistLookRequest::Forget);
                }
            }
        }
        vec![Outbound::Settings(self.settings_snapshot())]
    }

    pub(crate) fn artist_look_inbound(
        &mut self,
        id: u32,
        message: &Inbound,
    ) -> Option<Vec<Outbound>> {
        let on = self.artist_look_on();
        let room = self.artist_looks.requests.len() < MAX_WAITING;
        Some(match message {
            Inbound::ArtistLook(ask) if on && room => {
                self.artist_looks.requests.push(ArtistLookRequest::Look {
                    request: id,
                    ask: ask.clone(),
                });
                Vec::new()
            }
            Inbound::ArtistLook(_) => vec![nothing(id)],
            Inbound::ArtistLookMotion {
                look: Some(look),
                wide,
                still,
            } if on && room => {
                self.artist_looks.requests.push(ArtistLookRequest::Motion {
                    request: id,
                    look: *look,
                    wide: *wide,
                    still_only: *still,
                });
                Vec::new()
            }
            Inbound::ArtistLookMotion { look, .. } => {
                if self.artist_looks.enabled {
                    self.artist_looks
                        .requests
                        .retain(|r| !matches!(r, ArtistLookRequest::CancelMotion));
                    self.artist_looks
                        .requests
                        .push(ArtistLookRequest::CancelMotion);
                }
                // Leaving a page needs no answer.
                look.map(|_| Outbound::ArtistLookMotion {
                    request: id,
                    still: None,
                    video: None,
                })
                .into_iter()
                .collect()
            }
            _ => return None,
        })
    }
}
