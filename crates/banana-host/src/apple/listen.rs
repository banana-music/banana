//! Listen together's Apple Music lookups. The router asks the worker for one song by its catalog id, in this listener's
//! own storefront, and keeps the answer for the Listen session, which the desktop shell takes.

use super::*;

/// Listen together lookups that may wait for an answer at once. The oldest is forgotten first, and its answer is then
/// dropped. A session follows one at a time, but a host that changes songs can leave a few unanswered here, all within
/// the session's cap of lookups a minute.
pub const APPLE_LISTEN_REQUESTS: usize = 4;

impl Router {
    /// Asks Apple Music for a song Listen together needs; the answer comes later. Nothing is asked, and the answer is given
    /// at once, when Apple Music is off or can't play, still starting, signed out, or the account's songs are set aside.
    pub fn ask_apple_listen(&mut self, lookup: u32, song: CatalogId) -> Option<AppleListenFound> {
        self.ask_apple_listen_with(lookup, AppleRequest::ListenLookup { lookup, song })
    }

    /// Asks Apple Music to find a song another listener plays from another service, by `isrc` or else a song search for
    /// `term`. The same gates as [`Router::ask_apple_listen`]; the answer is [`AppleListenFound::Candidates`].
    pub fn ask_apple_listen_find(
        &mut self,
        lookup: u32,
        isrc: Option<String>,
        term: String,
    ) -> Option<AppleListenFound> {
        self.ask_apple_listen_with(lookup, AppleRequest::ListenFind { lookup, isrc, term })
    }

    /// The song Listen picked among the candidates of a find: it may play like a search result.
    pub fn allow_apple_listen_track(&mut self, track: &TrackMeta) {
        if matches!(track.identity, TrackIdentity::Catalog(_)) {
            self.allow_apple_tracks([track.clone()]);
        }
    }

    fn ask_apple_listen_with(
        &mut self,
        lookup: u32,
        request: AppleRequest,
    ) -> Option<AppleListenFound> {
        if !self.apple.enabled {
            return Some(AppleListenFound::Off);
        }
        if self.session.apple_set_aside() {
            return Some(AppleListenFound::NotConnected);
        }
        if !self.apple.signed_in {
            return Some(match self.apple.state.map(|(state, _)| state) {
                Some(AppleState::SignedOut) => AppleListenFound::NotConnected,
                // Not set up, not installed or failed: Apple Music can't play here.
                Some(
                    AppleState::NotSetUp
                    | AppleState::NotInstalled
                    | AppleState::CdmUnavailable
                    | AppleState::Unavailable,
                ) => AppleListenFound::Off,
                // Still starting, or the sign-in is not confirmed yet: it is asked again in a moment, not given up.
                None
                | Some(AppleState::Starting | AppleState::Recovering | AppleState::Connected) => {
                    AppleListenFound::Failed
                }
            });
        }
        if self.apple.listen_asks.len() == APPLE_LISTEN_REQUESTS {
            self.apple.listen_asks.pop_front();
        }
        self.apple.listen_asks.push_back(lookup);
        self.apple.requests.push(request);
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
            AppleListenFound::Candidates(songs) => AppleListenFound::Candidates(
                songs
                    .into_iter()
                    .filter(|(track, _)| matches!(track.identity, TrackIdentity::Catalog(_)))
                    .collect(),
            ),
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
