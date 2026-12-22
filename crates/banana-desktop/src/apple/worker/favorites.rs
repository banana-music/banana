//! Likes sent to Apple Music, one at a time and once each.
//!
//! A like is written only for a `Favorite` request, which the router queues for a click on a heart. It is never sent again
//! from here. When Apple's answer does not come, or says nothing certain, the worker reads once whether Apple kept it, and
//! tells the page that it does not know when that read does not settle it either.

use super::*;

/// How long a like may wait for its turn before the page is told that Apple Music is busy.
const FAVORITE_WAIT: Duration = Duration::from_secs(15);

/// A like that has not been sent: the `Favorite` request id, the song and when it was clicked.
pub(super) struct QueuedFavorite {
    request: u32,
    song: CatalogId,
    asked: Instant,
}

impl<P: HelperPort> Worker<P> {
    pub(super) fn favorite(&mut self, request: u32, song: CatalogId, out: &mut Vec<WorkerOut>) {
        if !self.signed_in {
            out.push(told(request, AppleFavoriteResult::AppleUnavailable));
            return;
        }
        // The router keeps the number of waiting likes small.
        self.favorites.push_back(QueuedFavorite {
            request,
            song,
            asked: Instant::now(),
        });
        self.drive_favorites(out);
    }

    /// Sends the next like once the one before it has settled and the catalog has room.
    pub(super) fn drive_favorites(&mut self, out: &mut Vec<WorkerOut>) {
        while let Some(next) = self.favorites.front() {
            let busy = self.waiting.iter().any(|waiting| {
                matches!(waiting, Waiting::Favorite(..) | Waiting::FavoriteCheck(..))
            });
            if next.asked.elapsed() >= FAVORITE_WAIT {
                out.push(told(next.request, AppleFavoriteResult::AppleBusy));
                self.favorites.pop_front();
                continue;
            }
            if busy {
                return;
            }
            match self.catalog.favorite_song(&next.song) {
                Ok(pending) => {
                    self.waiting
                        .push(Waiting::Favorite(next.request, next.song.clone(), pending));
                }
                // Background reads fill the catalog for a moment. Nothing was sent, so it waits for a slot.
                Err(CatalogError::TooManyInFlight) => return,
                Err(error) => out.extend(failed(next.request, &error)),
            }
            self.favorites.pop_front();
        }
    }

    pub(super) fn settle_favorite(
        &mut self,
        request: u32,
        song: CatalogId,
        pending: Pending<()>,
        out: &mut Vec<WorkerOut>,
    ) {
        match pending.try_result() {
            None => self.waiting.push(Waiting::Favorite(request, song, pending)),
            Some(Ok(())) => out.push(told(request, AppleFavoriteResult::Added)),
            Some(Err(error)) if outcome(&error) == AppleFavoriteResult::Unconfirmed => {
                out.push(WorkerOut::Log(format!(
                    "apple favorite not answered: {}",
                    error_name(&error)
                )));
                let check = self
                    .storefront
                    .as_ref()
                    .and_then(|storefront| self.catalog.song_in_favorites(storefront, &song).ok());
                match check {
                    Some(pending) => self.waiting.push(Waiting::FavoriteCheck(request, pending)),
                    None => out.push(told(request, AppleFavoriteResult::Unconfirmed)),
                }
            }
            Some(Err(error)) => out.extend(failed(request, &error)),
        }
    }

    pub(super) fn settle_favorite_check(
        &mut self,
        request: u32,
        pending: Pending<Option<bool>>,
        out: &mut Vec<WorkerOut>,
    ) {
        match pending.try_result() {
            None => self.waiting.push(Waiting::FavoriteCheck(request, pending)),
            Some(Ok(Some(true))) => out.push(told(request, AppleFavoriteResult::Added)),
            // "Not a favorite" can also mean that Apple is still working on it, so it stays unknown.
            Some(_) => out.push(told(request, AppleFavoriteResult::Unconfirmed)),
        }
    }
}

fn told(request: u32, result: AppleFavoriteResult) -> WorkerOut {
    WorkerOut::Event(AppleEvent::Favorite { request, result })
}

fn failed(request: u32, error: &CatalogError) -> [WorkerOut; 2] {
    [
        WorkerOut::Log(format!("apple favorite failed: {}", error_name(error))),
        told(request, outcome(error)),
    ]
}

/// What a failed like means for the listener. Only an answer that shows Apple did not do it counts as a refusal.
fn outcome(error: &CatalogError) -> AppleFavoriteResult {
    match error {
        // Apple gave up waiting for the request, which does not show that it did nothing.
        CatalogError::Status(408) => AppleFavoriteResult::Unconfirmed,
        CatalogError::Unauthorized
        | CatalogError::Forbidden
        | CatalogError::NotFound
        | CatalogError::Status(_)
        | CatalogError::InvalidRequest => AppleFavoriteResult::Refused,
        CatalogError::TooManyInFlight | CatalogError::Busy | CatalogError::RateLimited => {
            AppleFavoriteResult::AppleBusy
        }
        CatalogError::NotReady | CatalogError::Unwritable => AppleFavoriteResult::AppleUnavailable,
        CatalogError::Timeout
        | CatalogError::Stopped
        | CatalogError::ResponseFiltered
        | CatalogError::ResponseTooLarge
        | CatalogError::RequestBlocked
        | CatalogError::Server
        | CatalogError::Failed
        | CatalogError::Helper(_)
        | CatalogError::Decode => AppleFavoriteResult::Unconfirmed,
    }
}
