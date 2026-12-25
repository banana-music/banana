//! Apple account changes: sign in, a different account, sign out and expiry.

use super::*;
use banana_core::account::WipeReason;

impl Router {
    pub(super) fn apple_account(&mut self, account: AppleAccount) -> Vec<Outbound> {
        match account {
            AppleAccount::SignedIn(evidence) => {
                self.queue_art_due();
                let first = !self.apple.signed_in && self.apple.evidence.is_none();
                self.apple.signed_in = true;
                if first {
                    // The first sign-in of this run has nothing to compare with.
                    self.apple.evidence = evidence;
                    // The status before this had no store country yet.
                    return self.apple_status().into_iter().collect();
                }
                let result = match (&self.apple.evidence, &evidence) {
                    (Some(known), Some(newer)) => known.compare(newer),
                    _ => AccountMatch::Unknown,
                };
                let mut outbound = if result != AccountMatch::Confirmed {
                    self.forget_apple_account()
                } else {
                    Vec::new()
                };
                self.apple.evidence = evidence;
                // Another account, or one that cannot be confirmed, takes the Apple songs away as a sign-out does.
                let event = match result {
                    AccountMatch::Confirmed => AccountEvent::AppleConfirmed,
                    AccountMatch::Different => AccountEvent::AppleRemoved {
                        reason: WipeReason::AccountChanged,
                    },
                    AccountMatch::Unknown => AccountEvent::AppleRemoved {
                        reason: WipeReason::AccountUnmatched,
                    },
                };
                outbound.extend(self.apply(Input::Account(event)).0);
                outbound.push(self.snapshot_message(self.session.snapshot()));
                outbound.extend(self.apple_status());
                outbound
            }
            AppleAccount::SignedOut => {
                if !std::mem::take(&mut self.apple.signed_in) {
                    return Vec::new();
                }
                self.apple_wipe()
            }
            AppleAccount::Expired => {
                if !self.apple.signed_in {
                    return Vec::new();
                }
                let mut outbound = self.end_writes();
                outbound.extend(self.apply(Input::Account(AccountEvent::AppleExpired)).0);
                outbound.push(self.snapshot_message(self.session.snapshot()));
                outbound
            }
        }
    }

    /// Swaps the remembered evidence and does nothing else: no compare, no resume, no wipe. Without a sign-in, or without
    /// complete evidence of the same storefront to replace, it is ignored. Also while songs are set aside: they come back only
    /// for the account they were taken from.
    pub(super) fn refresh_apple_evidence(&mut self, newer: AccountEvidence) {
        if self.apple.signed_in
            && !self.session.apple_set_aside()
            && newer.library_fingerprint.is_some()
            && let Some(known) = &mut self.apple.evidence
            && known.library_fingerprint.is_some()
            && known.storefront == newer.storefront
        {
            *known = newer;
        }
    }

    /// Account data the route holds: the remembered tracks and artists. The evidence stays, to compare the next sign-in with.
    /// The searches and artist requests still waiting end with a calm failure each, so a page does not wait for an answer that
    /// is dropped.
    pub(super) fn forget_apple_account(&mut self) -> Vec<Outbound> {
        let artist_play = self.apple.artist_play;
        self.cancel_artist_play();
        self.apple.allowed.clear();
        self.apple.allowed_order.clear();
        // Covers of an earlier account's searches are not sent on, and its artists can no longer be opened.
        self.apple.search_art.clear();
        self.apple.artists.clear();
        self.apple.artist_order.clear();
        self.apple.artist_pictures.clear();
        self.apple.song_albums.clear();
        self.apple.artist_art.clear();
        // The worker drops the clip itself; a late answer for it is not passed on.
        self.apple.artist_motion = None;
        self.apple.browse_art.clear();
        // A large cover the old account asked for is never answered: the page keeps the cover it shows.
        self.apple.hires_requests.clear();
        // A Listen together lookup of the old account is answered here: the next account is never asked for it.
        self.end_apple_listen();
        self.apple.browse_enabled = AppleBrowseEnabled::NONE;
        let covers = self.forget_queue_art();
        let writes = self.end_writes();
        let searches =
            self.apple
                .search_requests
                .drain(..)
                .map(|query_id| Outbound::AppleSearchFailed {
                    query_id,
                    code: AppleSearchFailure::AppleUnavailable,
                });
        let artists =
            self.apple
                .artist_requests
                .drain(..)
                .map(|(request, _)| Outbound::AppleArtistFailed {
                    request,
                    code: AppleArtistFailure::AppleUnavailable,
                });
        let mixes =
            self.apple
                .mix_requests
                .drain(..)
                .map(|(request, _, _)| Outbound::AppleMixFailed {
                    request,
                    code: AppleMixFailure::AppleUnavailable,
                });
        let stations =
            self.apple
                .station_requests
                .drain(..)
                .map(|request| Outbound::AppleStationFailed {
                    request,
                    code: AppleMixFailure::AppleUnavailable,
                });
        covers
            .into_iter()
            .chain(searches)
            .chain(artists)
            .chain(mixes)
            .chain(stations)
            .chain(writes)
            .chain(artist_play.map(|request| Outbound::AppleArtistPlay {
                request,
                tracks: Vec::new(),
                done: true,
            }))
            .collect()
    }

    /// Ends every like and library change still waiting, because the worker drops them with the connection or the account.
    /// One that is still in the router is taken back and was never sent. The worker had the others, so Apple may have kept
    /// them.
    pub(super) fn end_writes(&mut self) -> Vec<Outbound> {
        let mut unsent = HashSet::new();
        self.apple.requests.retain(|request| match request {
            AppleRequest::Favorite { request, .. } | AppleRequest::LibraryWrite { request, .. } => {
                unsent.insert(*request);
                false
            }
            _ => true,
        });
        let result = |request: u32| {
            if unsent.contains(&request) {
                AppleFavoriteResult::AppleUnavailable
            } else {
                AppleFavoriteResult::Unconfirmed
            }
        };
        let favorites = self.apple.favorite_requests.drain(..);
        let library = self.apple.library_requests.drain(..);
        favorites
            .map(|request| Outbound::AppleFavorite {
                request,
                result: result(request),
            })
            .chain(library.map(|request| Outbound::AppleLibraryWrite {
                request,
                result: result(request),
            }))
            .collect()
    }

    /// A sign-out: the route forgets the account, then its songs leave the queue. The songs of other sources stay.
    pub(super) fn apple_wipe(&mut self) -> Vec<Outbound> {
        let mut outbound = self.forget_apple_account();
        self.apple.signed_in = false;
        self.apple.evidence = None;
        outbound.extend(
            self.apply(Input::Account(AccountEvent::AppleRemoved {
                reason: WipeReason::SignOut,
            }))
            .0,
        );
        outbound.push(self.snapshot_message(self.session.snapshot()));
        outbound
    }

    pub(crate) fn cancel_artist_play(&mut self) {
        if self.apple.artist_play.take().is_some() {
            self.apple.requests.push(AppleRequest::CancelArtistPlay);
        }
    }
}
