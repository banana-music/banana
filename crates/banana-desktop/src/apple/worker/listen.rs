//! Listen together: one song another listener plays, looked up by its catalog id alone in this listener's own storefront.
//! The answer is the song as Apple offers it here, another version of it, or that there is none. The router keeps who
//! waits for it, and answers a lookup itself when the account goes.
//!
//! A song the other listener plays from another service is found instead: by its ISRC when it has one, and by a song
//! search when that finds nothing. The songs found go back as they are; Listen picks the recording among them.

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

/// Which read a Listen together find waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FindRead {
    /// The songs of the recording's ISRC.
    Isrc,
    /// A song search for "artist title".
    Search,
}

/// What a find looks for.
#[derive(Debug)]
pub(super) struct ListenFindAsk {
    pub(super) isrc: Option<String>,
    pub(super) term: String,
}

/// The most songs a find's search reads. The same recording is often on an album, a single and a compilation.
const FIND_LIMIT: u8 = 10;

impl<P: HelperPort> Worker<P> {
    /// Sends one read of a find, in the storefront of this account.
    pub(super) fn listen_find(
        &mut self,
        storefront: &StorefrontId,
        lookup: u32,
        isrc: Option<String>,
        term: String,
        read: FindRead,
        out: &mut Vec<WorkerOut>,
    ) {
        let pending = match (read, isrc.as_deref()) {
            (FindRead::Isrc, Some(code)) => self.catalog.songs_by_isrc(storefront, code),
            _ => self.catalog.search_songs(storefront, &term, FIND_LIMIT, 0),
        };
        match pending {
            Ok(pending) => self.waiting.push(Waiting::ListenFind(
                self.account_gen,
                lookup,
                Box::new(ListenFindAsk { isrc, term }),
                read,
                pending,
            )),
            Err(error) => Self::listen_failed(lookup, &error, out),
        }
    }

    pub(super) fn settle_listen_find(
        &mut self,
        generation: u32,
        lookup: u32,
        ask: ListenFindAsk,
        read: FindRead,
        pending: Pending<SongList>,
        out: &mut Vec<WorkerOut>,
    ) {
        match pending.try_result() {
            None => self.waiting.push(Waiting::ListenFind(
                generation,
                lookup,
                Box::new(ask),
                read,
                pending,
            )),
            // The answer of an earlier account names nothing; the router has answered this find already.
            Some(_) if generation != self.account_gen => {}
            Some(Ok(list)) => {
                let songs: Vec<_> = list
                    .songs
                    .into_iter()
                    .filter(|found| matches!(found.track.identity, TrackIdentity::Catalog(_)))
                    .collect();
                // Nothing under the ISRC here: a search may still find the recording by its name.
                if songs.is_empty() && read == FindRead::Isrc {
                    match self.storefront.clone() {
                        Some(storefront) => self.listen_find(
                            &storefront,
                            lookup,
                            ask.isrc,
                            ask.term,
                            FindRead::Search,
                            out,
                        ),
                        None => Self::listen_failed(lookup, &CatalogError::Stopped, out),
                    }
                    return;
                }
                self.register_songs(&songs);
                let found = AppleListenFound::Candidates(
                    songs
                        .into_iter()
                        .map(|found| (found.track, found.isrc))
                        .collect(),
                );
                out.push(WorkerOut::Event(AppleEvent::ListenLooked { lookup, found }));
            }
            Some(Err(error)) => Self::listen_failed(lookup, &error, out),
        }
    }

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
            // A 404 is an answer too: Apple has no such song.
            Some(answer @ (Ok(_) | Err(CatalogError::NotFound))) => {
                // Only songs that play here come back; Apple may give one under another id than the one asked.
                let found = answer
                    .map_or_else(|_| Vec::new(), |list| list.songs)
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
