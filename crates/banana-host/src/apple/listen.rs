//! Listen together's Apple Music lookups. The router asks the worker for one song by its catalog id, in this listener's
//! own storefront, and keeps the answer for the Listen session, which the desktop shell takes.

use super::*;

/// Listen together lookups that may wait for an answer at once. The oldest is forgotten first, and its answer is then
/// dropped. A session keeps one out at a time.
pub const APPLE_LISTEN_REQUESTS: usize = 4;

impl Router {
    /// Asks Apple Music for a song Listen together needs; the answer comes later. Nothing is asked, and the answer is given
    /// at once, when Apple Music is off, nobody is signed in, or the account's songs are set aside.
    pub fn ask_apple_listen(&mut self, lookup: u32, song: CatalogId) -> Option<AppleListenFound> {
        if !self.apple.enabled {
            return Some(AppleListenFound::Off);
        }
        if !self.apple.signed_in || self.session.apple_set_aside() {
            return Some(AppleListenFound::NotConnected);
        }
        if self.apple.listen_asks.len() == APPLE_LISTEN_REQUESTS {
            self.apple.listen_asks.pop_front();
        }
        self.apple.listen_asks.push_back(lookup);
        self.apple
            .requests
            .push(AppleRequest::ListenLookup { lookup, song });
        None
    }

    /// The answers of Apple lookups for Listen together since the last call.
    pub fn take_apple_listen_looked(&mut self) -> Vec<(u32, AppleListenFound)> {
        std::mem::take(&mut self.apple.listen_looked)
    }

    /// One answer from the worker. A song found may play like a search result. An answer nobody waits for is dropped.
    pub(super) fn apple_listen_looked(&mut self, lookup: u32, found: AppleListenFound) {
        let Some(at) = self
            .apple
            .listen_asks
            .iter()
            .position(|asked| *asked == lookup)
        else {
            return;
        };
        self.apple.listen_asks.remove(at);
        let found = match found {
            AppleListenFound::Song(track)
                if matches!(track.identity, TrackIdentity::Catalog(_)) =>
            {
                self.allow_apple_tracks([(*track).clone()]);
                AppleListenFound::Song(track)
            }
            // Only a catalog song plays for Listen together, never a library upload.
            AppleListenFound::Song(_) => AppleListenFound::NotHere,
            other => other,
        };
        self.apple.listen_looked.push((lookup, found));
    }

    /// The account went: the lookups still waiting are answered as not connected.
    pub(super) fn end_apple_listen(&mut self) {
        let asks = std::mem::take(&mut self.apple.listen_asks);
        self.apple.listen_looked.extend(
            asks.into_iter()
                .map(|lookup| (lookup, AppleListenFound::NotConnected)),
        );
    }
}
