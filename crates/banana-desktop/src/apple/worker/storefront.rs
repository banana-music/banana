//! Work that needs the storefront first, and the account evidence read with it.

use super::browse_jobs::{browse_retryable, is_refusal, map_browse_error};
use super::*;

/// One playback lookup waiting for a shared catalog slot: account generation, window revision and entry/queries.
pub(super) type DeferredLookup = (u32, WindowRev, Vec<(EntryId, String)>);

/// What a storefront read was for.
pub(super) enum AfterStorefront {
    Account,
    /// Whether the sign-in still works, asked after a refused read. No account is compared.
    Recheck,
    Search(u32, String),
    Artist(u32, CatalogId, Instant),
    Mix {
        request: u32,
        artist: CatalogId,
        started: Instant,
    },
    Lookup(u32, WindowRev, Vec<(EntryId, String)>),
    Browse(u32, AppleBrowseRequest),
    /// A Listen together lookup: its number and the song's catalog id.
    ListenLookup(u32, CatalogId),
    /// A Listen together find: its number, the recording's ISRC when known, and the search term.
    ListenFind(u32, Option<String>, String),
}

impl<P: HelperPort> Worker<P> {
    /// Runs `then` now when the storefront is known, or after a storefront read. Storefront reads are tagged with
    /// the account generation they were asked in so a read overtaken by a sign-out, account change, expired
    /// authorization or helper replacement is retired.
    pub(super) fn with_storefront(&mut self, then: AfterStorefront, out: &mut Vec<WorkerOut>) {
        let generation = self.account_gen;
        let storefront = match (&then, &self.storefront) {
            (AfterStorefront::Account | AfterStorefront::Recheck, _) | (_, None) => None,
            (_, Some(storefront)) => Some(storefront.clone()),
        };
        match storefront {
            Some(storefront) => self.after_storefront(&storefront, then, out),
            None => match self.catalog.storefront() {
                Ok(pending) => {
                    self.waiting
                        .push(Waiting::Storefront(generation, pending, then));
                }
                Err(error) => self.storefront_failed(generation, then, &error, out),
            },
        }
    }

    pub(super) fn after_storefront(
        &mut self,
        storefront: &StorefrontId,
        then: AfterStorefront,
        out: &mut Vec<WorkerOut>,
    ) {
        match then {
            AfterStorefront::Account => match self.catalog.library_fingerprint() {
                Ok(pending) => self
                    .waiting
                    .push(Waiting::Library(storefront.clone(), pending)),
                Err(error) => self.evidence(storefront, None, Some(&error), out),
            },
            AfterStorefront::Recheck => self.recheck = None,
            AfterStorefront::Search(query_id, query) => {
                match self
                    .catalog
                    .search_songs(storefront, &query, MAX_SEARCH_LIMIT, 0)
                {
                    Ok(pending) => self.waiting.push(Waiting::Search(query_id, pending)),
                    Err(error) => out.push(Self::search_failed(query_id, &error)),
                }
            }
            AfterStorefront::Artist(request, artist, started) => {
                match self.catalog.artist(storefront, &artist) {
                    Ok(pending) => {
                        // The optional views are read at the same time: the page waits for both, so this saves a whole round
                        // trip. One background read, such as the count of a playlist, may be under way too. That is no more
                        // at once than this read next to two of those, and one catalog slot stays free for Play.
                        let extras = (started.elapsed() < self.artist_policy.page_budget
                            && self.catalog.in_flight() < 3
                            && self.browse_in_flight() < 2)
                            .then(|| self.catalog.artist_extras(storefront, &artist).ok())
                            .flatten();
                        self.waiting.push(Waiting::Artist(
                            request,
                            ArtistRead::Full,
                            artist,
                            started,
                            pending,
                            extras,
                        ));
                    }
                    Err(error) => out.push(Self::artist_failed(request, &error)),
                }
            }
            AfterStorefront::Mix {
                request,
                artist,
                started: _,
            } => {
                if self.mix.as_ref().map(|job| job.request) != Some(request) {
                    return;
                }
                match self.catalog.artist_extras_plain(storefront, &artist) {
                    Ok(pending) => {
                        self.waiting.push(Waiting::Mix(MixPhase::Extras, pending));
                    }
                    Err(error) => {
                        out.push(WorkerOut::Log(format!(
                            "apple mix not sent: {}",
                            error_name(&error)
                        )));
                        self.fail_mix(&error, out);
                    }
                }
            }
            AfterStorefront::Lookup(generation, rev, items) => {
                // Asked in an earlier account: nothing is read for it. The engine may ask again for what it still waits for.
                if generation != self.account_gen {
                    self.lookup_failed(&items);
                    return;
                }
                let ids: Vec<CatalogId> = items
                    .iter()
                    .filter_map(|(_, id)| CatalogId::new(id.as_str()).ok())
                    .collect();
                if ids.is_empty() {
                    self.lookup_failed(&items);
                    return;
                }
                match self.catalog.songs(storefront, &ids) {
                    Ok(pending) => {
                        self.waiting
                            .push(Waiting::Lookup(generation, rev, items, pending));
                    }
                    Err(error)
                        if error == CatalogError::TooManyInFlight
                            && self.deferred_lookups.len() < 8 =>
                    {
                        // Background pages and artist links fill the catalog briefly: wait for a slot without using up
                        // the engine's retry budget or dropping the upcoming-item confirmation.
                        self.deferred_lookups.push_back((generation, rev, items));
                    }
                    Err(error) => {
                        out.push(WorkerOut::Log(format!(
                            "apple lookup not sent: {}",
                            error_name(&error)
                        )));
                        self.lookup_failed(&items);
                    }
                }
            }
            AfterStorefront::Browse(id, request) => {
                self.browse_start(id, request, out);
            }
            AfterStorefront::ListenLookup(lookup, song) => {
                self.listen_lookup(storefront, lookup, song, ListenRead::Song, out);
            }
            AfterStorefront::ListenFind(lookup, isrc, term) => {
                let read = if isrc.is_some() {
                    FindRead::Isrc
                } else {
                    FindRead::Search
                };
                self.listen_find(storefront, lookup, isrc, term, read, out);
            }
        }
    }

    /// A storefront read overtaken by an account change. Its answer is not cached and no account evidence comes
    /// from it. A playback lookup is sent back to the engine to retry; a browse read of the old account is closed
    /// calmly. Searches and artist pages were already dropped with the account.
    pub(super) fn stale_storefront(&mut self, then: AfterStorefront, out: &mut Vec<WorkerOut>) {
        match then {
            AfterStorefront::Account
            | AfterStorefront::Recheck
            | AfterStorefront::Search(_, _)
            | AfterStorefront::Artist(..)
            | AfterStorefront::Mix { .. }
            // The router answered it when the account went.
            | AfterStorefront::ListenLookup(..)
            | AfterStorefront::ListenFind(..) => {}
            AfterStorefront::Lookup(_, _, items) => self.lookup_failed(&items),
            AfterStorefront::Browse(id, request) => {
                let code = if self.browse.connected {
                    AppleBrowseFailure::Stale
                } else {
                    AppleBrowseFailure::NotConnected
                };
                out.push(self.browse_failed(id, request.view, request.detail, code));
            }
        }
    }

    pub(super) fn storefront_failed(
        &mut self,
        generation: u32,
        then: AfterStorefront,
        error: &CatalogError,
        out: &mut Vec<WorkerOut>,
    ) {
        if generation != self.account_gen {
            self.stale_storefront(then, out);
            return;
        }
        out.push(WorkerOut::Log(format!(
            "apple storefront read failed: {}",
            error_name(error)
        )));
        match then {
            AfterStorefront::Account if self.ask_evidence_again(error) => {}
            // Apple goes on refusing the sign-in itself: `drive_evidence` ends it once every waiting answer is settled.
            AfterStorefront::Account if is_refusal(error) => self.sign_in_refused = true,
            // Unknown evidence: the router fails closed on a later sign-in.
            AfterStorefront::Account => {
                out.push(WorkerOut::Event(AppleEvent::Account(
                    AppleAccount::SignedIn(None),
                )));
            }
            AfterStorefront::Recheck => self.recheck_failed(error),
            AfterStorefront::Search(query_id, _) => out.push(Self::search_failed(query_id, error)),
            AfterStorefront::Artist(request, ..) => out.push(Self::artist_failed(request, error)),
            AfterStorefront::Mix { .. } => self.fail_mix(error, out),
            AfterStorefront::Lookup(_, _, items) => self.lookup_failed(&items),
            AfterStorefront::ListenLookup(lookup, _) | AfterStorefront::ListenFind(lookup, ..) => {
                Self::listen_failed(lookup, error, out);
            }
            AfterStorefront::Browse(id, request) => {
                let code = map_browse_error(error);
                out.push(self.browse_failed(id, request.view, request.detail, code));
            }
        }
    }

    /// Whether the evidence of this sign-in is asked for again. The router clears the whole queue when it cannot tell that
    /// the account is still the same, so a read that failed or was refused in passing must not decide that. The last try does.
    pub(super) fn ask_evidence_again(&mut self, error: &CatalogError) -> bool {
        let at = self.now() + self.evidence_retry * (1 << self.evidence_retries);
        if !(browse_retryable(error) || is_refusal(error))
            || self.evidence_retries >= EVIDENCE_RETRIES
            || at > self.evidence_since + EVIDENCE_WINDOW
        {
            return false;
        }
        self.evidence_retry_at = Some(at);
        self.evidence_retries += 1;
        true
    }

    /// A read of the account stayed refused, as after the sign-in expired while Banana is open: the storefront is read
    /// again to see whether the sign-in itself is refused. No account is compared, so the queue is never cleared by it.
    pub(super) fn recheck_sign_in(&mut self, out: &mut Vec<WorkerOut>) {
        if self.signed_in && self.browse.connected && self.recheck.is_none() {
            self.recheck = Some(0);
            self.with_storefront(AfterStorefront::Recheck, out);
        }
    }

    /// Asks again as often as the evidence read does. Only a refusal that lasts ends the sign-in.
    fn recheck_failed(&mut self, error: &CatalogError) {
        let Some(tries) = self.recheck else {
            return;
        };
        if (browse_retryable(error) || is_refusal(error)) && tries < EVIDENCE_RETRIES {
            self.recheck = Some(tries + 1);
            self.recheck_at = Some(self.now() + self.evidence_retry * (1 << tries));
            return;
        }
        self.recheck = None;
        self.sign_in_refused |= is_refusal(error);
    }

    /// Sends the next try of the evidence read once its wait is over. After a refused last try the account is set aside: its
    /// songs come back when the same account signs in again.
    pub(super) fn drive_evidence(&mut self, out: &mut Vec<WorkerOut>) {
        if std::mem::take(&mut self.sign_in_refused) {
            let engine_out = self.engine.sign_in_refused();
            self.engine_out(engine_out, out);
        }
        if self.evidence_retry_at.is_some_and(|at| self.now() >= at) {
            self.evidence_retry_at = None;
            self.with_storefront(AfterStorefront::Account, out);
        }
        if self.recheck_at.is_some_and(|at| self.now() >= at) {
            self.recheck_at = None;
            self.with_storefront(AfterStorefront::Recheck, out);
        }
    }

    /// The engine may ask again for these items later.
    pub(super) fn lookup_failed(&mut self, items: &[(EntryId, String)]) {
        let entries: Vec<EntryId> = items.iter().map(|(entry, _)| *entry).collect();
        self.engine.lookup_failed(self.now(), &entries);
    }

    /// The evidence of a sign-in. A library that still could not be read after the retries leaves the fingerprint unknown, and
    /// the router treats an unknown as a possible switch of account (it fails closed).
    pub(super) fn evidence(
        &mut self,
        storefront: &StorefrontId,
        library_fingerprint: Option<String>,
        error: Option<&CatalogError>,
        out: &mut Vec<WorkerOut>,
    ) {
        if let Some(error) = error {
            out.push(WorkerOut::Log(format!(
                "apple library read failed: {}",
                error_name(error)
            )));
            if self.ask_evidence_again(error) {
                return;
            }
        }
        let evidence = AccountEvidence {
            storefront: storefront.clone(),
            library_fingerprint,
        };
        // A fresh authorization always starts a new browse account generation: it may be another account, another
        // storefront, or the same account after an authorization loss or helper replacement. Old reads are retired.
        let cancelled = self.reset_browse();
        self.browse.evidence = Some(evidence.clone());
        self.refresh.compared(&evidence);
        self.browse.connected = true;
        out.push(WorkerOut::Event(AppleEvent::Account(
            AppleAccount::SignedIn(Some(evidence)),
        )));
        out.push(self.browse_state_event());
        for job in cancelled {
            self.emit_browse_failures(job, AppleBrowseFailure::Stale, out);
        }
    }
}
