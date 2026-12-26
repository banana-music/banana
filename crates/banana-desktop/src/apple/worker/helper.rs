//! Helper commands and notices, account resets and supervisor diagnostics.

use super::*;
use banana_apple::supervisor::is_supervisor_id;

impl<P: HelperPort> Worker<P> {
    /// Asks for the playing song's artists once the catalog has a free request. The song may play for minutes, and nothing
    /// else would ask again while it does. A request that fails is not repeated until the song plays again.
    pub(super) fn drive_playing_artists(&mut self) {
        let Some(id) = self.playing_artists.clone() else {
            return;
        };
        self.ask_artists(vec![id.clone()]);
        if self.artists_settled(&id) {
            self.playing_artists = None;
        }
    }

    /// Gets the cover and the artists of the song the player named, once it is the current one. The player names a song it
    /// ran into by itself while the queue still has the one before it.
    pub(super) fn show_named(&mut self, out: &mut Vec<WorkerOut>) {
        let Some((id, artwork)) = self.named.take() else {
            return;
        };
        let Some((entry, current)) = self.engine.current_item() else {
            return;
        };
        if current != id {
            self.named = Some((id, artwork));
            return;
        }
        if let Some(url) = artwork {
            self.register_playing(&id, &url);
            self.fetch_art(entry, url, out);
        }
        // The song now playing links to its artist even when no page of Banana showed it before: a restored queue, a
        // library or playlist row, a song started from Home.
        if let Ok(id) = CatalogId::new(&id) {
            self.playing_artists = Some(id.clone());
            self.artist_links_for(vec![id], out);
        }
    }

    /// Goes on with the songs of a long list, so that every row gets its artist links and not only the first ones.
    pub(super) fn drive_artist_backlog(&mut self) {
        if self.artist_retry_at.is_some_and(|at| Instant::now() < at) {
            return;
        }
        if !self.artist_backlog.is_empty()
            && self.catalog.in_flight() + ARTIST_REF_RESERVE < MAX_IN_FLIGHT
        {
            let ids = std::mem::take(&mut self.artist_backlog);
            self.ask_artists(ids);
        }
    }

    /// Everything the worker holds for the account that is signing out: its storefront, its work in flight and the images that
    /// its searches were waiting for. Run for the page's Sign out and for a sign-out the helper reports, before any answer is
    /// settled.
    pub(super) fn forget_account_work(&mut self) {
        self.storefront = None;
        self.drop_old_account_work();
        // Nothing of the signed out account is waiting for an image any more; downloads already running fail the new store
        // epoch when they finish, so they neither insert nor report.
        self.art_queue.clear();
        self.play_after_thumb.clear();
    }

    /// Searches, artist pages and artist lookups of an earlier account are not answered: the host forgot them with that
    /// account, and a late answer must not give its songs or artists to the next one. Work for the player (the engine's
    /// lookups) and the account's own reads go on.
    pub(super) fn drop_old_account_work(&mut self) {
        // Playback lookups in flight (or waiting for their storefront) belong to the account that asked: their answers are
        // told apart by this number, since the engine may still be waiting for the item and asks again. Browse state
        // reports the same generation, so old browse pages, cursors and allowlist entries retire with the account.
        self.evidence_retries = 0;
        self.evidence_retry_at = None;
        self.sign_in_refused = false;
        self.recheck = None;
        self.recheck_at = None;
        self.evidence_since = self.now();
        self.refresh.new_sign_in();
        self.artist_play = None;
        self.artist_play_seeds.clear();
        self.artist_motion.clear();
        self.lyrics.forget_account();
        self.forget_moved();
        self.account_gen = self.account_gen.wrapping_add(1);
        self.browse.generation = u64::from(self.account_gen);
        // Covers and in-flight artwork fetches of the retiring account do not survive the generation change: the
        // shared cover list is dropped and the store epoch moves atomically, so downloads started before this point
        // cannot insert their bytes when they finish.
        self.art.store.clear_thumbs();
        self.art_registry.reset();
        self.art_queue_tracks.clear();
        // The host sends its queue again once the sign-in is confirmed.
        self.art_account = None;
        self.art_rows.clear();
        self.art_rows_due = false;
        self.art_subscription = None;
        self.art_lookup = None;
        self.art_lookup_failed.clear();
        self.picture_pages.clear();
        self.waiting.retain(|waiting| {
            !matches!(
                waiting,
                Waiting::Search(..)
                    | Waiting::Artist(..)
                    | Waiting::ArtistExtras(..)
                    | Waiting::Mix(..)
                    | Waiting::Write(..)
                    | Waiting::WriteCheck(..)
                    | Waiting::Artists(..)
                    | Waiting::Storefront(_, _, AfterStorefront::Search(..))
                    | Waiting::Storefront(_, _, AfterStorefront::Artist(..))
                    | Waiting::Storefront(_, _, AfterStorefront::Mix { .. })
                    | Waiting::Library(..)
                    | Waiting::ListenLookup(..)
                    | Waiting::ListenFind(..)
            )
        });
        self.queued_artist_extras.clear();
        self.mix = None;
        // The host answers a waiting station itself, like a mix.
        self.station = None;
        // What was clicked in the old account must not reach the next one. The host answers these itself when it hears of
        // the lost connection or account.
        self.writes.clear();
        self.artist_of.clear();
        self.album_of.clear();
        self.artist_asked.clear();
        self.playing_artists = None;
        self.named = None;
        self.artist_backlog.clear();
        self.artist_retried.clear();
        self.artist_retry_at = None;
        self.artist_pictures.clear();
        // Large covers asked by the old account: nobody waits for them any more and none is started. A download already
        // running finishes and is dropped by its generation.
        self.hires_queued = None;
        self.hires_waiters.clear();
        self.hires_failed.clear();
    }

    pub(super) fn send(&mut self, command: &HelperCommand, out: &mut Vec<WorkerOut>) {
        if self.port.send(command).is_err() {
            out.push(WorkerOut::Log("apple command not sent".into()));
        }
    }

    pub(super) fn notice(&mut self, notice: Notice, out: &mut Vec<WorkerOut>) {
        if let Notice::Status(status) = &notice {
            self.rest.awaiting_auth = *status == Status::Resting;
        }
        match &notice {
            Notice::Status(Status::Recovering | Status::Unavailable(_)) => {
                self.drain_diagnostics(out);
                // The helper is being replaced or restarted: nothing read from the previous one may be reused. The
                // account generation rises and old evidence reads, searches, artist pages, lookups and browse state
                // are retired together.
                self.forget_account_work();
                self.refresh.helper_lost();
                self.signed_in = false;
                self.invalidate_browse(AppleBrowseFailure::Expired, out);
            }
            Notice::Event(received) => match &received.event {
                Event::SignInWindow(window) => self.refresh.window(*window),
                Event::AuthStatus(auth) => {
                    // The first configure report after a rest is unsolicited. Recovery on a
                    // token-source change has already cleared the old account and this flag.
                    let resumed = auth.configured
                        && received.reply_to.is_none()
                        && std::mem::take(&mut self.rest.awaiting_auth);
                    let repeats = (resumed || received.reply_to.is_some_and(is_supervisor_id))
                        && auth.state == AuthState::SignedIn
                        && self.signed_in;
                    if !repeats {
                        self.refresh.account_reported();
                    }
                    // A restarted helper can report the account signed in before the sign out reaches it. Its refusal of
                    // the sign out answers a command, and then the account is in use again.
                    let signed_in = auth.state == AuthState::SignedIn
                        && (!self.engine.owes_sign_out()
                            || self.engine.answers_sign_out(received.reply_to));
                    // The helper names no account. Another account's sign-in is always preceded by a sign-out or a restart of
                    // the helper, so a repeated "signed in" keeps everything; covers rely on that like the rest of this worker.
                    if signed_in && !self.signed_in {
                        // A new sign-in may be another account: read its storefront for the evidence.
                        self.storefront = None;
                        self.drop_old_account_work();
                        self.invalidate_browse(AppleBrowseFailure::Stale, out);
                        self.with_storefront(AfterStorefront::Account, out);
                    }
                    // A sign-out the helper reports ends the account as much as the page's Sign out does. Also when the worker
                    // took the account for signed out already (an expired authorization), since the router wipes it either way.
                    if auth.state == AuthState::SignedOut {
                        self.forget_account_work();
                        self.signed_in = false;
                        self.invalidate_browse(AppleBrowseFailure::NotConnected, out);
                    }
                    if signed_in || auth.state == AuthState::SignedOut {
                        self.signed_in = signed_in;
                    }
                }
                Event::NowPlaying(NowPlaying::Item(track)) => {
                    self.named = Some((track.id.clone(), track.artwork.clone()));
                    self.show_named(out);
                }
                _ => {}
            },
            Notice::RestartSoon => self.refresh_evidence(out),
            Notice::Status(_) | Notice::Dropped { .. } => {}
        }
        let engine_out = self.engine.notice(self.now(), notice, &mut self.port);
        self.engine_out(engine_out, out);
    }

    pub(super) fn drain_diagnostics(&mut self, out: &mut Vec<WorkerOut>) {
        let lines = (self.diagnostics)();
        out.extend(
            unseen(&self.logged_diagnostics, &lines)
                .iter()
                .map(|line| WorkerOut::Log(line.clone())),
        );
        self.logged_diagnostics = lines;
    }

    /// Starts a download thread. `false` when it did not start.
    pub(super) fn spawn(&self, name: &'static str, job: impl FnOnce() + Send + 'static) -> bool {
        #[cfg(test)]
        if self.fail_spawn.contains(&name) {
            return false;
        }
        std::thread::Builder::new()
            .name(name.into())
            .spawn(job)
            .is_ok()
    }
}
