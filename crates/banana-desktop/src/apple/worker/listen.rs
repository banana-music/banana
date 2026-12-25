//! Listen together: one song another listener plays, looked up by its catalog id alone in this listener's own storefront.
//! The answer is the song as Apple offers it here, another version of it, or that there is none. The router keeps who
//! waits for it, and answers a lookup itself when the account goes.

use super::*;
use banana_host::AppleListenFound;

/// Which read a Listen together lookup waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ListenRead {
    /// The song under its own id.
    Song,
    /// The versions Apple offers here for that id, once the song itself was missing or doesn't play here.
    Equivalents,
}

impl<P: HelperPort> Worker<P> {
    /// Sends one read of a lookup, in the storefront of this account.
    pub(super) fn listen_lookup(
        &mut self,
        storefront: &StorefrontId,
        lookup: u32,
        song: CatalogId,
        read: ListenRead,
        out: &mut Vec<WorkerOut>,
    ) {
        let pending = match read {
            ListenRead::Song => self.catalog.songs(storefront, std::slice::from_ref(&song)),
            ListenRead::Equivalents => self.catalog.equivalents(storefront, &song),
        };
        match pending {
            Ok(pending) => self.waiting.push(Waiting::ListenLookup(
                self.account_gen,
                lookup,
                song,
                read,
                pending,
            )),
            Err(error) => Self::listen_failed(lookup, &error, out),
        }
    }

    /// Apple did not answer. A slow-down holds for the session and a refused sign-in reads as signed out; anything else may
    /// be asked again.
    pub(super) fn listen_failed(lookup: u32, error: &CatalogError, out: &mut Vec<WorkerOut>) {
        out.push(WorkerOut::Log(format!(
            "apple listen lookup failed: {}",
            error_name(error)
        )));
        let found = match error {
            CatalogError::RateLimited => AppleListenFound::Limited,
            CatalogError::Unauthorized => AppleListenFound::NotConnected,
            _ => AppleListenFound::Failed,
        };
        out.push(WorkerOut::Event(AppleEvent::ListenLooked { lookup, found }));
    }

    pub(super) fn settle_listen(
        &mut self,
        generation: u32,
        lookup: u32,
        song: CatalogId,
        read: ListenRead,
        pending: Pending<SongList>,
        out: &mut Vec<WorkerOut>,
    ) {
        match pending.try_result() {
            None => self.waiting.push(Waiting::ListenLookup(
                generation, lookup, song, read, pending,
            )),
            // The answer of an earlier account names nothing; the router has answered this lookup already.
            Some(_) if generation != self.account_gen => {}
            Some(Ok(list)) => {
                // Only songs that play here come back; Apple may give one under another id than the one asked.
                let found = list
                    .songs
                    .into_iter()
                    .find(|found| matches!(found.track.identity, TrackIdentity::Catalog(_)));
                match (found, read) {
                    (Some(found), _) => {
                        self.register_songs(std::slice::from_ref(&found));
                        out.push(WorkerOut::Event(AppleEvent::ListenLooked {
                            lookup,
                            found: AppleListenFound::Song(Box::new(found.track)),
                        }));
                    }
                    (None, ListenRead::Song) => match self.storefront.clone() {
                        Some(storefront) => self.listen_lookup(
                            &storefront,
                            lookup,
                            song,
                            ListenRead::Equivalents,
                            out,
                        ),
                        None => Self::listen_failed(lookup, &CatalogError::Stopped, out),
                    },
                    (None, ListenRead::Equivalents) => {
                        out.push(WorkerOut::Event(AppleEvent::ListenLooked {
                            lookup,
                            found: AppleListenFound::NotHere,
                        }));
                    }
                }
            }
            Some(Err(error)) => Self::listen_failed(lookup, &error, out),
        }
    }
}
