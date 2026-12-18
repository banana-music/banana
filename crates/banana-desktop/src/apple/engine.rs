//! The Apple engine (W2): plays the core's one Apple item at a time through the helper and reports back in the core's terms.
//!
//! It is a state machine with no threads and no clock of its own: the worker feeds it the router's player commands, the
//! helper's notices and the time, and carries out what it returns. The helper is reached through [`HelperPort`] (the
//! supervisor's [`Commander`], or a fake in tests).
//!
//! Rules:
//! * One item: a new Apple `current` sends `setQueue` with that one id, then `seek` and `play` when the window asks for them,
//!   in that order. It never sends the helper's `next` or `previous`; the core advances on `Ended`.
//! * The restore target (W11) is set before every `setQueue`, so a helper restart restores the core's item and never falls
//!   back to the supervisor's own mirror for an Apple item. It follows the core's play state, helper-side pauses (W14) and
//!   `Ended` (W15: the next Apple item from its start, or nothing).
//! * W15: scrub seeks are sent at most four times a second, the last one always; a play, pause or volume that matches the
//!   settled reported state is not sent.
//! * Upcoming Apple items are confirmed by a catalog lookup (`Accepted`, or `Rejected { NotInStorefront }`), through the
//!   catalog boundary.
//! * `EngineRestarted` goes to the core only when the supervisor gives up (`Unavailable`), a restore could not resume the
//!   music (the loss is older than the resume age limit), or the user retried after a failure. A restart that restored the
//!   item is invisible to the core.

use super::token::EXPIRY_WARNING;
use banana_apple::machine::{RESUME_MAX_AGE, Status};
use banana_apple::protocol::{
    AuthReason, AuthState, AuthStatus, Command as HelperCommand, ErrorCode, Event, NowPlaying,
    Playback, Received, RestoreTarget,
};
use banana_apple::supervisor::{CommandError, Commander, DropReason, Notice};
use banana_core::ids::{EntryId, TrackIdentity};
use banana_core::player::{
    PlayerCommand, PlayerReport, PlayerWindow, UnavailableReason, WindowRev,
};
use banana_host::{AppleAccount, AppleEvent};
use banana_ipc::{AppleReason, AppleState};
use std::time::Duration;

/// At most four scrub seeks a second.
pub(crate) const SEEK_SPACING: Duration = Duration::from_millis(250);
/// A reported state this soon after a transport command may still be the old one.
pub(crate) const SETTLE: Duration = Duration::from_millis(1_500);
/// After a seek, `time` reports further than [`SEEK_LANDED_MS`] from it are older than the seek, for at most this long.
pub(crate) const SEEK_SETTLE: Duration = Duration::from_secs(10);
/// A `time` report this close to the seek position shows the seek landed.
pub(crate) const SEEK_LANDED_MS: u32 = 2_000;
/// How long after a refused pause the engine sends it again, and how often at most.
pub(crate) const PAUSE_RETRY: Duration = Duration::from_millis(500);
pub(crate) const PAUSE_RETRIES: u8 = 3;
/// How long a first or restored play may stay pending before the engine gives up and reports it paused. Long enough for a
/// cold MusicKit start, short enough that the page never shows Starting for ever.
pub(crate) const START_DEADLINE: Duration = Duration::from_secs(30);
/// Lookups of one upcoming item: the first try and at most two more after a failure, 2 s then 4 s later.
pub(crate) const LOOKUP_TRIES: u8 = 3;
pub(crate) const LOOKUP_BACKOFF: Duration = Duration::from_secs(2);
/// A sign-in that MusicKit has not settled by now ends with a fresh card status, so the button never waits for ever. Long
/// enough for an Apple ID sign-in with a second factor.
pub(crate) const AUTHORIZE_DEADLINE: Duration = Duration::from_secs(5 * 60);

/// Where the catalog check of an upcoming item stands.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Lookup {
    /// Asked; `tries` lookups were sent so far.
    Pending { tries: u8 },
    /// The last try failed; the next one may go out at `retry_at`.
    Failed { tries: u8, retry_at: Duration },
    /// Answered, or out of tries.
    Done,
}

/// Transport commands remembered for matching a refusal to its command.
const SENT_MEMORY: usize = 32;

/// The transport command a helper id was given to.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Sent {
    Play,
    Pause,
    Other,
}

/// The helper as the engine sees it.
pub(crate) trait HelperPort {
    fn send(&mut self, command: &HelperCommand) -> Result<u32, CommandError>;
    fn set_restore_target(&mut self, target: Option<RestoreTarget>) -> Result<(), CommandError>;
    fn retry(&mut self);
}

impl HelperPort for Commander {
    fn send(&mut self, command: &HelperCommand) -> Result<u32, CommandError> {
        Commander::send(self, command)
    }
    fn set_restore_target(&mut self, target: Option<RestoreTarget>) -> Result<(), CommandError> {
        Commander::set_restore_target(self, target)
    }
    fn retry(&mut self) {
        Commander::retry(self);
    }
}

/// What the worker does with the engine's results.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum EngineOut {
    /// For the router.
    Event(AppleEvent),
    /// Check that these upcoming Apple items are playable here; answer with [`AppleEngine::confirmed`].
    Lookup {
        rev: WindowRev,
        items: Vec<(EntryId, String)>,
    },
    /// A log line: names only, never helper text or payloads.
    Log(&'static str),
}

#[derive(Clone, Debug)]
struct Current {
    entry: EntryId,
    id: String,
    rev: WindowRev,
    /// `Accepted` was reported: the helper said it is playing this id.
    accepted: bool,
    /// `Started` was reported: playback actually reached Playing for this occurrence.
    started: bool,
    ended: bool,
    position_ms: u32,
}

#[derive(Debug, Default)]
pub(crate) struct AppleEngine {
    current: Option<Current>,
    /// The Apple ids among the window's next two slots (a non-Apple slot is `None`).
    next: [Option<(EntryId, String)>; 2],
    /// The core wants the current item playing.
    want_playing: bool,
    /// The last state the helper reported and when the last transport command went out.
    reported: Option<Playback>,
    /// The last volume the helper reported for the current page.
    reported_volume: Option<f64>,
    /// The newest volume requested on this page. Dedupe compares against this before the last report, so a quick change
    /// back to the reported level is still sent and the pending level cannot lose.
    requested_volume: Option<f64>,
    /// From when the current play intent has been waiting for its matching Playing report, for the start deadline.
    pending_since: Option<Duration>,
    last_transport: Option<Duration>,
    /// W15 scrub coalescing: when the last seek went out and the latest one still waiting.
    last_seek: Option<Duration>,
    pending_seek: Option<u32>,
    /// The newest seek (position, until when): older `time` reports must not move the position back.
    seek_settle: Option<(u32, Duration)>,
    /// Upcoming entries already looked up for the current window revision.
    lookups: Vec<(EntryId, Lookup)>,
    /// The revision of the window `next` came from, for lookups sent again later.
    next_rev: Option<WindowRev>,
    status: Option<Status>,
    signed_in: Option<bool>,
    /// Since when the helper has been recovering, to tell a restore that could not resume.
    recovering_since: Option<Duration>,
    restarted_reported: bool,
    /// Transport commands sent, newest last, to tell which one a refusal is about.
    sent: std::collections::VecDeque<(u32, Sent)>,
    /// A refused pause is sent again at this time; and how many times it was sent again since the user paused.
    pause_retry_at: Option<Duration>,
    pause_retries: u8,
    /// From when the card warns that the developer token runs out soon, and whether it does now.
    token_warn_at: Option<Duration>,
    token_expiring: bool,
    /// The id of the authorize command of a sign-in attempt that has not ended yet, and its deadline.
    signing_in: Option<(u32, Duration)>,
}

fn seconds(ms: u32) -> f64 {
    f64::from(ms) / 1_000.0
}

fn catalog_id(slot: &banana_core::player::WindowSlot) -> Option<String> {
    match &slot.track.identity {
        TrackIdentity::Catalog(id) => Some(id.as_str().to_owned()),
        _ => None,
    }
}

/// The reason for a `playback-failed`. The helper leads the message with MusicKit's own reason code when it has one
/// (`CONTENT_RESTRICTED: Content restricted [web restrictions flag on]`); that code decides. Only a message without a known
/// code falls back to words in MusicKit's text, which Apple may localise.
pub(crate) fn failure_reason(message: &str) -> UnavailableReason {
    let code = message
        .split(':')
        .next()
        .filter(|code| {
            code.len() >= 2
                && code
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        })
        .unwrap_or("");
    match code {
        "CONTENT_RESTRICTED" => return UnavailableReason::Restricted,
        "SUBSCRIPTION_ERROR" | "STREAM_UPSELL" => return UnavailableReason::SubscriptionInactive,
        "AUTHORIZATION_ERROR" | "TOKEN_EXPIRED" | "UNAUTHORIZED_ERROR" => {
            return UnavailableReason::AuthorizationExpired;
        }
        "GEO_BLOCK" => return UnavailableReason::NotInStorefront,
        "NETWORK_ERROR" | "TIMEOUT" => return UnavailableReason::Connection,
        // MusicKit named a reason this build has no sentence for: an honest unknown, not a guess from its words.
        "" => {}
        _ if code.contains('_') => return UnavailableReason::Unknown,
        _ => {}
    }
    let text = message.to_ascii_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|needle| text.contains(needle));
    if has(&["subscription"]) {
        UnavailableReason::SubscriptionInactive
    } else if has(&["authoriz", "unauthenticated", "not signed in"]) {
        UnavailableReason::AuthorizationExpired
    } else if has(&["restrict", "explicit", "parental"]) {
        UnavailableReason::Restricted
    } else if has(&["network", "connection", "offline", "timed out", "timeout"]) {
        UnavailableReason::Connection
    } else if has(&["not available in", "storefront", "region"]) {
        UnavailableReason::NotInStorefront
    } else {
        UnavailableReason::Unknown
    }
}

impl AppleEngine {
    /// A command from the router's Apple route.
    pub(crate) fn player(
        &mut self,
        now: Duration,
        command: PlayerCommand,
        helper: &mut impl HelperPort,
    ) -> Vec<EngineOut> {
        let mut out = Vec::new();
        match command {
            PlayerCommand::LoadWindow(window) => self.load(now, window, helper, &mut out),
            PlayerCommand::Play => {
                let was_playing = self.want_playing;
                self.want_playing = true;
                self.pause_retry_at = None;
                if !was_playing {
                    // A Playing report from before this play intent belongs to the pause and must not confirm this start.
                    self.reported = None;
                }
                if let Some(current) = &self.current
                    && !current.started
                {
                    self.pending_since = Some(now);
                }
                if self.current.is_some() && !self.settled_as(now, Playback::Playing) {
                    self.transport(now, &HelperCommand::Play, helper, &mut out);
                }
            }
            PlayerCommand::Pause => {
                let was_playing = self.want_playing;
                self.want_playing = false;
                self.pause_retries = 0;
                self.pending_since = None;
                if let Some(current) = &mut self.current {
                    // A pause from the user clears any start confirmation; the next play needs a fresh one.
                    current.started = false;
                }
                // A pending play may be held in the supervisor behind a volume write while the helper already reports
                // Paused (a pre-start pause). Leaving play intent always sends an explicit Pause so held playback is
                // cancelled, even when the last report is Paused and past SETTLE.
                if self.current.is_some()
                    && (was_playing || !self.settled_as(now, Playback::Paused))
                {
                    self.transport(now, &HelperCommand::Pause, helper, &mut out);
                }
                self.feed_target(helper);
            }
            PlayerCommand::Seek { position_ms } => {
                if let Some(current) = &mut self.current {
                    current.position_ms = position_ms;
                    current.ended = false;
                    self.seek_settle = Some((position_ms, now + SEEK_SETTLE));
                    if self
                        .last_seek
                        .is_some_and(|at| now.saturating_sub(at) < SEEK_SPACING)
                    {
                        self.pending_seek = Some(position_ms);
                    } else {
                        // This one is the latest: an older one still waiting must not follow it.
                        self.pending_seek = None;
                        self.send_seek(now, position_ms, helper, &mut out);
                    }
                }
            }
            PlayerCommand::SetVolume { percent, muted } => {
                let level = if muted {
                    0.0
                } else {
                    f64::from(percent.min(100)) / 100.0
                };
                // Dedupe against the newest request while one is pending; only fall back to the page's report when
                // nothing was requested yet. A quick 80% then 25% after a 25% report therefore sends both.
                let same = self
                    .requested_volume
                    .or(self.reported_volume)
                    .is_some_and(|known| (known - level).abs() < 0.005);
                if !same && helper.send(&HelperCommand::Volume { level }).is_ok() {
                    self.requested_volume = Some(level);
                }
            }
            PlayerCommand::ResetSession => self.stop(now, helper, &mut out),
        }
        out
    }

    /// The Apple item the engine plays now: its entry and catalog id.
    pub(crate) fn current_item(&self) -> Option<(EntryId, &str)> {
        self.current
            .as_ref()
            .map(|current| (current.entry, current.id.as_str()))
    }

    /// The time passed: sends the last scrub seek once the spacing allows it.
    pub(crate) fn tick(&mut self, now: Duration, helper: &mut impl HelperPort) -> Vec<EngineOut> {
        let mut out = Vec::new();
        if let Some(position_ms) = self.pending_seek
            && self
                .last_seek
                .is_none_or(|at| now.saturating_sub(at) >= SEEK_SPACING)
        {
            self.pending_seek = None;
            self.send_seek(now, position_ms, helper, &mut out);
        }
        self.send_lookups(now, &mut out);
        if self.pause_retry_at.is_some_and(|at| now >= at) {
            self.pause_retry_at = None;
            if !self.want_playing
                && self.current.is_some()
                && self.reported != Some(Playback::Paused)
            {
                self.pause_retries += 1;
                self.transport(now, &HelperCommand::Pause, helper, &mut out);
            }
        }
        // A play intent that never confirmed a start gives up at its deadline: the page returns to Play instead of
        // showing Starting for ever.
        if self
            .pending_since
            .is_some_and(|since| now.saturating_sub(since) >= START_DEADLINE)
            && self.want_playing
            && self
                .current
                .as_ref()
                .is_some_and(|current| !current.started && !current.ended)
            && let Some((entry, position_ms)) = self
                .current
                .as_ref()
                .map(|current| (current.entry, current.position_ms))
        {
            self.want_playing = false;
            self.pending_since = None;
            if let Some(current) = &mut self.current {
                current.started = false;
            }
            self.transport(now, &HelperCommand::Pause, helper, &mut out);
            self.feed_target(helper);
            out.push(EngineOut::Event(AppleEvent::Report(PlayerReport::Paused {
                entry,
                position_ms,
            })));
        }
        self.check_token(now, &mut out);
        // A sign-in that MusicKit never settled ends here; a late answer to it is only a state report.
        if self.signing_in.is_some_and(|(_, deadline)| now >= deadline) {
            self.signing_in = None;
            out.push(EngineOut::Log("apple sign in timed out"));
            out.push(self.sign_in_ended(Some(AppleReason::SignInFailed)));
        }
        out
    }

    /// The user pressed Sign in: asks the helper to authorize.
    /// Whatever happens next, the attempt ends with a fresh card status (S5: the page's button never stays stuck).
    pub(crate) fn sign_in(
        &mut self,
        now: Duration,
        helper: &mut impl HelperPort,
    ) -> Vec<EngineOut> {
        let mut out = Vec::new();
        // One attempt at a time: a second Sign in while one is under way opens no second sign-in window, and still gets a
        // fresh status. One past its deadline is over, even before the tick has ended it.
        if self.signing_in.is_some_and(|(_, deadline)| now < deadline) {
            out.push(EngineOut::Log("apple sign in already under way"));
            out.push(EngineOut::Event(self.status_event()));
            return out;
        }
        match helper.send(&HelperCommand::Authorize) {
            Ok(id) => self.signing_in = Some((id, now + AUTHORIZE_DEADLINE)),
            Err(_) => {
                self.signing_in = None;
                out.push(EngineOut::Log("apple command not sent: supervisor stopped"));
                out.push(EngineOut::Event(self.status_event()));
            }
        }
        out
    }

    fn signing_in_id(&self) -> Option<u32> {
        self.signing_in.map(|(id, _)| id)
    }

    /// The end of a sign-in attempt: the card status, with why it failed when it did.
    fn sign_in_ended(&self, failure: Option<AppleReason>) -> EngineOut {
        EngineOut::Event(match self.status_event() {
            AppleEvent::Status {
                state: AppleState::SignedOut,
                reason,
            } => AppleEvent::Status {
                state: AppleState::SignedOut,
                reason: failure.or(reason),
            },
            other => other,
        })
    }

    /// The developer token the helper was configured with has `remaining` left at `now`, each time the supervisor mints
    /// one (a rotated token too). Days before it runs out the card says so; a change either way sends a fresh status.
    pub(crate) fn token_lifetime(&mut self, now: Duration, remaining: Duration) -> Vec<EngineOut> {
        self.token_warn_at = Some(now + remaining.saturating_sub(EXPIRY_WARNING));
        let was = std::mem::replace(&mut self.token_expiring, false);
        let mut out = Vec::new();
        self.check_token(now, &mut out);
        if was && !self.token_expiring {
            self.push_card_status(&mut out);
        }
        out
    }

    /// Turns the token warning on once its time came, with a fresh card status when it shows one.
    fn check_token(&mut self, now: Duration, out: &mut Vec<EngineOut>) {
        if self.token_expiring || self.token_warn_at.is_none_or(|at| now < at) {
            return;
        }
        self.token_expiring = true;
        self.push_card_status(out);
    }

    /// The card status, when the card shows the token warning (ready, and the helper said who is signed in).
    fn push_card_status(&self, out: &mut Vec<EngineOut>) {
        if matches!(self.status, Some(Status::Ready)) && self.signed_in.is_some() {
            out.push(EngineOut::Event(self.status_event()));
        }
    }

    /// The user pressed Retry on the Apple card.
    pub(crate) fn retry(&mut self, helper: &mut impl HelperPort) -> Vec<EngineOut> {
        let mut out = Vec::new();
        helper.retry();
        // A retry never resumes music from before the failure: the core starts the item again.
        if matches!(
            self.status,
            Some(Status::Unavailable(_) | Status::CdmUnavailable(_))
        ) {
            self.report_restarted(&mut out);
        }
        out
    }

    /// Sends a lookup for every upcoming item that has none pending, and has not had its answer or used up its tries.
    fn send_lookups(&mut self, now: Duration, out: &mut Vec<EngineOut>) {
        let mut items = Vec::new();
        for (entry, id) in self.next.iter().flatten() {
            let state = self
                .lookups
                .iter()
                .find(|(known, _)| known == entry)
                .map(|(_, state)| *state);
            let tries = match state {
                None => 0,
                Some(Lookup::Failed { tries, retry_at }) if now >= retry_at => tries,
                Some(_) => continue,
            };
            self.lookups.retain(|(known, _)| known != entry);
            self.lookups
                .push((*entry, Lookup::Pending { tries: tries + 1 }));
            items.push((*entry, id.clone()));
        }
        if let (Some(rev), false) = (self.next_rev, items.is_empty()) {
            out.push(EngineOut::Lookup { rev, items });
        }
    }

    /// A lookup could not be answered (the storefront or the song read failed). Each item may be asked again later, up to
    /// [`LOOKUP_TRIES`] times in all.
    pub(crate) fn lookup_failed(&mut self, now: Duration, entries: &[EntryId]) {
        for (entry, state) in &mut self.lookups {
            if let Lookup::Pending { tries } = *state
                && entries.contains(entry)
            {
                *state = if tries >= LOOKUP_TRIES {
                    Lookup::Done
                } else {
                    Lookup::Failed {
                        tries,
                        retry_at: now + LOOKUP_BACKOFF * (1 << (tries - 1)),
                    }
                };
            }
        }
    }

    /// The catalog answered a [`EngineOut::Lookup`].
    pub(crate) fn confirmed(
        &mut self,
        rev: WindowRev,
        entry: EntryId,
        playable: bool,
    ) -> Vec<EngineOut> {
        let upcoming = self.next.iter().flatten().any(|(next, _)| *next == entry);
        if !upcoming {
            return Vec::new();
        }
        for (known, state) in &mut self.lookups {
            if *known == entry {
                *state = Lookup::Done;
            }
        }
        let report = if playable {
            PlayerReport::Accepted { rev, entry }
        } else {
            PlayerReport::Rejected {
                rev,
                entry,
                reason: UnavailableReason::NotInStorefront,
            }
        };
        vec![EngineOut::Event(AppleEvent::Report(report))]
    }

    /// A notice from the supervisor that is not a catalog reply.
    pub(crate) fn notice(
        &mut self,
        now: Duration,
        notice: Notice,
        helper: &mut impl HelperPort,
    ) -> Vec<EngineOut> {
        let mut out = Vec::new();
        match notice {
            Notice::Status(status) => self.on_status(now, status, &mut out),
            // The authorize never reached the helper: the attempt ends here.
            Notice::Dropped { id, .. } if self.signing_in_id() == Some(id) => {
                self.signing_in = None;
                out.push(EngineOut::Log("apple sign in dropped"));
                out.push(self.sign_in_ended(None));
            }
            Notice::Dropped { id, reason } => self.on_dropped(now, id, reason, helper, &mut out),
            // The helper answered the authorize with an error.
            Notice::Event(Received {
                event: Event::Error(_),
                reply_to: Some(id),
            }) if self.signing_in_id() == Some(id) => {
                self.signing_in = None;
                out.push(self.sign_in_ended(Some(AppleReason::SignInFailed)));
            }
            Notice::Event(Received {
                event: Event::AuthStatus(auth),
                reply_to,
            }) => self.on_auth(&auth, reply_to, &mut out),
            Notice::Event(received) => self.on_event(now, received.event, helper, &mut out),
        }
        out
    }

    /// A transport command the helper never got. The page hears about it calmly; a refused play shows the item paused,
    /// since nothing plays; a refused pause is sent again a few times while the helper runs, so the music does stop.
    fn on_dropped(
        &mut self,
        now: Duration,
        id: u32,
        reason: DropReason,
        helper: &mut impl HelperPort,
        out: &mut Vec<EngineOut>,
    ) {
        out.push(EngineOut::Log(match reason {
            DropReason::NotReady => "apple command dropped: not ready",
            DropReason::Unwritable => "apple command dropped: unwritable",
            DropReason::Busy => "apple command dropped: busy",
        }));
        let Some(index) = self.sent.iter().position(|(sent, _)| *sent == id) else {
            return;
        };
        let (_, kind) = self.sent.remove(index).unwrap_or((id, Sent::Other));
        out.push(EngineOut::Event(AppleEvent::CommandFailed {
            busy: reason == DropReason::Busy,
        }));
        match kind {
            // While the helper is not ready the restore already knows about the pause; nothing plays until it is back.
            Sent::Pause if reason != DropReason::NotReady => {
                if !self.want_playing && self.pause_retries < PAUSE_RETRIES {
                    self.pause_retry_at = Some(now + PAUSE_RETRY);
                }
            }
            Sent::Play => {
                if let Some(current) = self.current.as_ref().filter(|c| c.accepted)
                    && self.want_playing
                {
                    let (entry, position_ms) = (current.entry, current.position_ms);
                    self.want_playing = false;
                    self.pending_since = None;
                    if let Some(current) = &mut self.current {
                        current.started = false;
                    }
                    out.push(EngineOut::Event(AppleEvent::Report(PlayerReport::Paused {
                        entry,
                        position_ms,
                    })));
                    self.feed_target(helper);
                }
            }
            Sent::Pause | Sent::Other => {}
        }
    }

    /// Sends a command to the helper and remembers transport commands by id.
    fn send_command(
        &mut self,
        command: &HelperCommand,
        helper: &mut impl HelperPort,
        out: &mut Vec<EngineOut>,
    ) {
        match helper.send(command) {
            Ok(id) => {
                let kind = match command {
                    HelperCommand::Play => Sent::Play,
                    HelperCommand::Pause => Sent::Pause,
                    _ => Sent::Other,
                };
                if self.sent.len() >= SENT_MEMORY {
                    self.sent.pop_front();
                }
                self.sent.push_back((id, kind));
            }
            Err(_) => out.push(EngineOut::Log("apple command not sent: supervisor stopped")),
        }
    }

    fn load(
        &mut self,
        now: Duration,
        window: PlayerWindow,
        helper: &mut impl HelperPort,
        out: &mut Vec<EngineOut>,
    ) {
        self.next = window
            .next
            .clone()
            .map(|slot| slot.and_then(|slot| catalog_id(&slot).map(|id| (slot.entry, id))));
        self.next_rev = Some(window.rev);
        // Remember lookups only for what is still coming up, so this stays at two entries.
        let next = self.next.clone();
        self.lookups
            .retain(|(entry, _)| next.iter().flatten().any(|(upcoming, _)| upcoming == entry));
        self.send_lookups(now, out);
        let Some(slot) = window.current else {
            if self.current.is_some() {
                self.stop(now, helper, out);
            }
            return;
        };
        let Some(id) = catalog_id(&slot) else {
            return;
        };
        if let Some(current) = &mut self.current
            && current.entry == slot.entry
        {
            // The same item in a newer window: follow the play state, never reload or seek.
            current.rev = window.rev;
            if window.playing != self.want_playing {
                let command = if window.playing {
                    PlayerCommand::Play
                } else {
                    PlayerCommand::Pause
                };
                out.extend(self.player(now, command, helper));
            }
            return;
        }
        self.want_playing = window.playing;
        self.pending_seek = None;
        self.seek_settle =
            (window.position_ms > 0).then_some((window.position_ms, now + SEEK_SETTLE));
        self.current = Some(Current {
            entry: slot.entry,
            id: id.clone(),
            rev: window.rev,
            accepted: false,
            started: false,
            ended: false,
            position_ms: window.position_ms,
        });
        self.pending_since = window.playing.then_some(now);
        // The target first: a restart from here on restores this item, never the supervisor's mirror.
        self.feed_target(helper);
        let mut commands = vec![HelperCommand::SetQueue {
            ids: vec![id],
            start_index: None,
        }];
        if window.position_ms > 0 {
            commands.push(HelperCommand::Seek {
                seconds: seconds(window.position_ms),
            });
        }
        if window.playing {
            commands.push(HelperCommand::Play);
        }
        for command in &commands {
            self.send_command(command, helper, out);
        }
        self.last_transport = Some(now);
        self.reported = None;
    }

    /// No Apple item is current any more: the music stops and a restart restores nothing that plays.
    fn stop(&mut self, now: Duration, helper: &mut impl HelperPort, out: &mut Vec<EngineOut>) {
        let was_playing = self.want_playing;
        self.want_playing = false;
        self.pending_since = None;
        self.pending_seek = None;
        // Like Pause: a pending play held behind volume must be cancelled explicitly even if the helper's last report is
        // a settled Paused.
        if self.current.is_some() && (was_playing || !self.settled_as(now, Playback::Paused)) {
            self.transport(now, &HelperCommand::Pause, helper, out);
        }
        self.feed_target(helper);
        self.current = None;
    }

    fn transport(
        &mut self,
        now: Duration,
        command: &HelperCommand,
        helper: &mut impl HelperPort,
        out: &mut Vec<EngineOut>,
    ) {
        self.send_command(command, helper, out);
        self.last_transport = Some(now);
    }

    fn send_seek(
        &mut self,
        now: Duration,
        position_ms: u32,
        helper: &mut impl HelperPort,
        out: &mut Vec<EngineOut>,
    ) {
        self.last_seek = Some(now);
        self.transport(
            now,
            &HelperCommand::Seek {
                seconds: seconds(position_ms),
            },
            helper,
            out,
        );
    }

    /// The helper reported `playback` and nothing was sent since that could change it.
    fn settled_as(&self, now: Duration, playback: Playback) -> bool {
        self.reported == Some(playback)
            && self
                .last_transport
                .is_none_or(|at| now.saturating_sub(at) >= SETTLE)
    }

    /// The restore target from the core's view: the current item, its position and whether it should play.
    fn feed_target(&self, helper: &mut impl HelperPort) {
        let Some(current) = &self.current else {
            return;
        };
        let target = RestoreTarget {
            id: current.id.clone(),
            position_s: seconds(current.position_ms),
            playing: self.want_playing && !current.ended,
        };
        let _ = helper.set_restore_target(Some(target));
    }

    fn on_status(&mut self, now: Duration, status: Status, out: &mut Vec<EngineOut>) {
        let previous = self.status.replace(status);
        if previous != Some(status) {
            // Any helper page or process starts at MusicKit's own volume and needs a fresh start confirmation; never let
            // the previous page's report suppress the first write or Started on the new one.
            self.reported_volume = None;
            self.requested_volume = None;
            self.pending_since = None;
            if let Some(current) = &mut self.current {
                current.started = false;
            }
        }
        // A sign-in attempt does not outlive the helper; the status below is its fresh end.
        if status != Status::Ready {
            self.signing_in = None;
        }
        match status {
            Status::Recovering => {
                if !matches!(previous, Some(Status::Recovering)) {
                    self.recovering_since = Some(now);
                }
            }
            Status::Ready => {
                let lost_for = self
                    .recovering_since
                    .take()
                    .map(|since| now.saturating_sub(since));
                // The supervisor drops the resume intent of a loss older than its age limit: the music the core thinks
                // is playing did not come back.
                if lost_for.is_some_and(|lost| lost > RESUME_MAX_AGE)
                    && self.want_playing
                    && self.current.is_some()
                {
                    self.report_restarted(out);
                } else {
                    self.restarted_reported = false;
                    // A new page gets its own start deadline.
                    if self.want_playing
                        && self
                            .current
                            .as_ref()
                            .is_some_and(|current| !current.started && !current.ended)
                    {
                        self.pending_since = Some(now);
                    }
                }
            }
            Status::Unavailable(_) => self.report_restarted(out),
            _ => {}
        }
        out.push(EngineOut::Event(self.status_event()));
    }

    fn report_restarted(&mut self, out: &mut Vec<EngineOut>) {
        self.pending_since = None;
        if let Some(current) = &mut self.current {
            current.started = false;
        }
        if self.current.is_some() && !std::mem::replace(&mut self.restarted_reported, true) {
            self.want_playing = false;
            out.push(EngineOut::Event(AppleEvent::Report(
                PlayerReport::EngineRestarted,
            )));
        }
    }

    /// The Apple card's state from the supervisor status and the helper's sign-in state.
    pub(crate) fn status_event(&self) -> AppleEvent {
        use banana_apple::machine::UnavailableReason as Why;
        use banana_apple::protocol::CdmReason;
        let (state, reason) = match self.status {
            None | Some(Status::Stopped | Status::Starting | Status::ShuttingDown) => {
                (AppleState::Starting, None)
            }
            Some(Status::Recovering) => (AppleState::Recovering, None),
            Some(Status::CdmUnavailable(reason)) => (
                AppleState::CdmUnavailable,
                reason.map(|reason| match reason {
                    CdmReason::NoComponentsApi => AppleReason::NoComponents,
                    CdmReason::Timeout => AppleReason::CdmTimeout,
                    CdmReason::Rejected => AppleReason::CdmRejected,
                }),
            ),
            Some(Status::Unavailable(why)) => (
                AppleState::Unavailable,
                Some(match why {
                    Why::BadDataDir => AppleReason::DataDirUnusable,
                    Why::AnotherInstance => AppleReason::AnotherInstance,
                    Why::ConfigureFailed => AppleReason::ConfigureFailed,
                    Why::TokenFailed => AppleReason::TokenInvalid,
                    Why::HelperFailing => AppleReason::HelperFailing,
                }),
            ),
            Some(Status::Ready) => {
                let expiring = self.token_expiring.then_some(AppleReason::TokenExpiring);
                match self.signed_in {
                    Some(true) => (AppleState::Connected, expiring),
                    // Until the helper says, the card shows it starting rather than guessing.
                    None => (AppleState::Starting, None),
                    Some(false) => (AppleState::SignedOut, expiring),
                }
            }
        };
        AppleEvent::Status { state, reason }
    }

    /// The helper's sign-in state. `reply_to` names the authorize a final state answers, when it answers one.
    fn on_auth(&mut self, auth: &AuthStatus, reply_to: Option<u32>, out: &mut Vec<EngineOut>) {
        // MusicKit's authorization state. `Failed` is the outcome of one authorize, not a state: a late one, after a newer
        // sign-in worked, must never sign the account out and wipe the queue (Sol 55a294c).
        let signed_in = match auth.state {
            AuthState::SignedIn => Some(true),
            AuthState::SignedOut => Some(false),
            AuthState::Failed => None,
            AuthState::Authorizing => return,
        };
        // Only the helper's answer to the authorize under way ends the attempt, also when nothing changed (a cancelled
        // sign-in stays signed out). Anything else, an answer to an authorize that already ended at its deadline or a
        // report without a reply id, is only a state report.
        let attempt = matches!(
            (self.signing_in, reply_to),
            (Some((id, _)), Some(answered)) if id == answered
        );
        if attempt {
            self.signing_in = None;
        }
        let changed = signed_in.is_some_and(|signed_in| self.signed_in != Some(signed_in));
        if let Some(signed_in) = signed_in.filter(|_| changed) {
            self.signed_in = Some(signed_in);
            if !signed_in {
                out.push(EngineOut::Event(AppleEvent::Account(
                    AppleAccount::SignedOut,
                )));
            }
        }
        if attempt {
            let failure = match (auth.state, auth.reason) {
                (AuthState::SignedIn, _) => None,
                (_, Some(AuthReason::Cancelled)) => Some(AppleReason::SignInCancelled),
                (_, Some(AuthReason::Denied)) => Some(AppleReason::SignInDenied),
                (_, Some(AuthReason::Unsupported)) => Some(AppleReason::SignInUnsupported),
                (_, Some(AuthReason::NotConfigured | AuthReason::Unknown))
                | (AuthState::Failed, None) => Some(AppleReason::SignInFailed),
                (_, None) => None,
            };
            out.push(self.sign_in_ended(failure));
        } else if changed {
            out.push(EngineOut::Event(self.status_event()));
        }
    }

    fn on_event(
        &mut self,
        now: Duration,
        event: Event,
        helper: &mut impl HelperPort,
        out: &mut Vec<EngineOut>,
    ) {
        match event {
            Event::AuthStatus(auth) => self.on_auth(&auth, None, out),
            Event::NowPlaying(NowPlaying::Item(track)) => {
                let matches = self
                    .current
                    .as_ref()
                    .is_some_and(|current| current.id == track.id);
                if matches
                    && let Some(current) = &mut self.current
                    && !current.accepted
                {
                    current.accepted = true;
                    out.push(EngineOut::Event(AppleEvent::Report(
                        PlayerReport::Accepted {
                            rev: current.rev,
                            entry: current.entry,
                        },
                    )));
                }
                // Playing may have arrived before NowPlaying named the track: confirm the start now.
                if matches {
                    self.mark_started(out);
                }
            }
            Event::NowPlaying(NowPlaying::Cleared) => {}
            Event::State(state) => {
                let before = self.reported.replace(state.playback);
                self.reported_volume = Some(state.volume);
                self.on_playback(now, before, state.playback, helper, out);
            }
            Event::Time(time) => {
                if let Some(current) = &mut self.current
                    && current.accepted
                    && !current.ended
                {
                    // Bounded: the helper's seconds are finite and at most a day.
                    let position_ms = (time.seconds.clamp(0.0, 86_400.0) * 1_000.0) as u32;
                    if let Some((at, until)) = self.seek_settle {
                        // A report from before the newest seek: neither the core nor the target goes back to it.
                        if now < until && position_ms.abs_diff(at) > SEEK_LANDED_MS {
                            return;
                        }
                        self.seek_settle = None;
                    }
                    current.position_ms = position_ms;
                    out.push(EngineOut::Event(AppleEvent::Report(
                        PlayerReport::Position {
                            entry: current.entry,
                            position_ms,
                        },
                    )));
                }
            }
            Event::Error(error) => self.on_error(now, error.code, &error.message, helper, out),
            // A new ready page starts at MusicKit's own level; let a SetVolume send again instead of trusting an old report.
            Event::Ready(_) => {
                self.reported_volume = None;
                self.requested_volume = None;
            }
            Event::Queue(_) | Event::ApiResult(_) => {}
        }
    }

    /// Reports Started once both NowPlaying acceptance and the Playing state have arrived for the current occurrence,
    /// whichever report came first. Loading, waiting and stalled states leave it pending. A late Playing while the user
    /// wants pause is not a confirmation for the next play: only a report under the current play intent can confirm it.
    fn mark_started(&mut self, out: &mut Vec<EngineOut>) {
        if !self.want_playing || self.reported != Some(Playback::Playing) {
            return;
        }
        let entry = {
            let Some(current) = self.current.as_mut() else {
                return;
            };
            if !current.accepted || current.started || current.ended {
                return;
            }
            current.started = true;
            current.entry
        };
        self.pending_since = None;
        out.push(EngineOut::Event(AppleEvent::Report(
            PlayerReport::Started { entry },
        )));
    }

    fn on_playback(
        &mut self,
        now: Duration,
        before: Option<Playback>,
        playback: Playback,
        helper: &mut impl HelperPort,
        out: &mut Vec<EngineOut>,
    ) {
        let Some((entry, position_ms, ended, started)) = self
            .current
            .as_ref()
            .filter(|current| current.accepted)
            .map(|current| {
                (
                    current.entry,
                    current.position_ms,
                    current.ended,
                    current.started,
                )
            })
        else {
            return;
        };
        match playback {
            Playback::Playing => self.mark_started(out),
            Playback::Paused if before != Some(Playback::Paused) => {
                let settled = self
                    .last_transport
                    .is_none_or(|at| now.saturating_sub(at) >= SETTLE);
                // A pause before this occurrence ever reported Playing is MusicKit's startup transient, however long it
                // takes; keep the play intent. A pause right after a command may also be MusicKit passing through. Once
                // playback started, a settled pause is real, also when the helper paused on its own (W14).
                if self.want_playing && (!started || !settled) {
                    return;
                }
                self.want_playing = false;
                self.pending_since = None;
                if let Some(current) = &mut self.current {
                    current.started = false;
                }
                out.push(EngineOut::Event(AppleEvent::Report(PlayerReport::Paused {
                    entry,
                    position_ms,
                })));
                self.feed_target(helper);
            }
            Playback::Ended | Playback::Completed if !ended => {
                self.pending_since = None;
                if let Some(current) = &mut self.current {
                    current.ended = true;
                    current.started = false;
                }
                out.push(EngineOut::Event(AppleEvent::Report(PlayerReport::Ended {
                    entry,
                })));
                self.advance_target(helper);
            }
            _ => {}
        }
    }

    /// W15: after `Ended` the target moves on, so a restart before the core loads the next item does not replay the end of
    /// the finished one. The next Apple item from its start, or the finished item stopped.
    fn advance_target(&self, helper: &mut impl HelperPort) {
        let target = match (&self.next[0], &self.current) {
            (Some((_, id)), _) => Some(RestoreTarget {
                id: id.clone(),
                position_s: 0.0,
                playing: self.want_playing,
            }),
            (None, Some(current)) => Some(RestoreTarget {
                id: current.id.clone(),
                position_s: seconds(current.position_ms),
                playing: false,
            }),
            (None, None) => None,
        };
        if target.is_some() {
            let _ = helper.set_restore_target(target);
        }
    }

    fn on_error(
        &mut self,
        now: Duration,
        code: ErrorCode,
        message: &str,
        helper: &mut impl HelperPort,
        out: &mut Vec<EngineOut>,
    ) {
        match code {
            ErrorCode::PlaybackFailed => {
                let Some(current) = &self.current else {
                    return;
                };
                let reason = failure_reason(message);
                let entry = current.entry;
                // Names only: which MusicKit refusal it was, and for a restriction whether MusicKit's own web flag
                // removed the song before Apple was asked.
                out.push(EngineOut::Log(match reason {
                    UnavailableReason::Restricted if message.ends_with("[web restrictions flag on]") => {
                        "apple playback failed: restricted, MusicKit web restrictions flag on from Apple's sign-in answer"
                    }
                    UnavailableReason::Restricted
                        if message.ends_with("[web restrictions flag on, storefront default]") =>
                    {
                        "apple playback failed: restricted, MusicKit storefront default kept after a sign-out, restart Banana"
                    }
                    UnavailableReason::Restricted if message.ends_with("[web restrictions flag off]") => {
                        "apple playback failed: restricted by Apple, MusicKit web restrictions flag off"
                    }
                    UnavailableReason::Restricted => "apple playback failed: restricted",
                    UnavailableReason::SubscriptionInactive => "apple playback failed: subscription",
                    UnavailableReason::AuthorizationExpired => "apple playback failed: authorization",
                    UnavailableReason::Connection => "apple playback failed: connection",
                    UnavailableReason::NotInStorefront => "apple playback failed: storefront",
                    _ => "apple playback failed: other",
                }));
                self.want_playing = false;
                self.pending_since = None;
                if let Some(current) = &mut self.current {
                    current.started = false;
                }
                // Stop whatever MusicKit may still be playing (a failed setQueue can leave the previous queue active and
                // a queued play would otherwise start it). The item stays paused and honestly unavailable in the core.
                self.transport(now, &HelperCommand::Pause, helper, out);
                self.feed_target(helper);
                out.push(EngineOut::Event(AppleEvent::Report(PlayerReport::Failed {
                    entry,
                    reason,
                })));
                if reason == UnavailableReason::AuthorizationExpired {
                    out.push(EngineOut::Event(AppleEvent::Account(AppleAccount::Expired)));
                    // The card offers Sign in again. This is not a sign-out: the queue stays suspended with its
                    // evidence, and a later signed out report from the helper is no change, so nothing is wiped.
                    if self.signed_in == Some(true) {
                        self.signed_in = Some(false);
                        out.push(EngineOut::Event(self.status_event()));
                    }
                }
            }
            ErrorCode::Busy => out.push(EngineOut::Log("apple helper busy")),
            // A play after a failed queue load was refused: the failed load already reported its reason, and the page and
            // the sign in are fine, so nothing changes here.
            ErrorCode::QueueNotLoaded => {
                out.push(EngineOut::Log("apple play refused: queue not loaded"));
            }
            _ => out.push(EngineOut::Log("apple helper error")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use banana_apple::protocol::{
        AuthReason, AuthStatus, HelperError, PlayerState, Received, Time, TrackInfo,
    };
    use banana_core::ids::CatalogId;
    use banana_core::player::WindowSlot;
    use banana_core::track::{PlainText, TrackMeta};

    /// Records what the engine asks of the helper, in order: commands by short name and restore targets.
    #[derive(Default)]
    struct FakeHelper {
        log: Vec<String>,
        retries: u32,
        /// The id of the last command sent.
        last_id: u32,
    }

    impl HelperPort for FakeHelper {
        fn send(&mut self, command: &HelperCommand) -> Result<u32, CommandError> {
            self.log.push(match command {
                HelperCommand::SetQueue { ids, .. } => format!("setQueue {}", ids.join(",")),
                HelperCommand::Seek { seconds } => format!("seek {seconds}"),
                HelperCommand::Play => "play".into(),
                HelperCommand::Pause => "pause".into(),
                HelperCommand::Volume { level } => format!("volume {level}"),
                HelperCommand::Next | HelperCommand::Previous => "never".into(),
                _ => "other".into(),
            });
            self.last_id += 1;
            Ok(self.last_id)
        }
        fn set_restore_target(
            &mut self,
            target: Option<RestoreTarget>,
        ) -> Result<(), CommandError> {
            self.log.push(match target {
                Some(t) => format!(
                    "target {} {} {}",
                    t.id,
                    t.position_s,
                    if t.playing { "playing" } else { "stopped" }
                ),
                None => "target none".into(),
            });
            Ok(())
        }
        fn retry(&mut self) {
            self.retries += 1;
        }
    }

    impl FakeHelper {
        fn take(&mut self) -> Vec<String> {
            std::mem::take(&mut self.log)
        }
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn slot(entry: u64, id: &str) -> WindowSlot {
        WindowSlot {
            entry: EntryId::from_raw(entry),
            track: TrackMeta {
                identity: TrackIdentity::Catalog(CatalogId::new(id).unwrap()),
                library_id: None,
                title: PlainText::sanitize("t"),
                artist: PlainText::sanitize("a"),
                album: None,
                duration_ms: Some(180_000),
            },
        }
    }

    fn window(
        rev: u64,
        current: Option<WindowSlot>,
        next: [Option<WindowSlot>; 2],
        playing: bool,
        position_ms: u32,
    ) -> PlayerCommand {
        PlayerCommand::LoadWindow(PlayerWindow {
            rev: WindowRev(rev),
            current,
            next,
            playing,
            position_ms,
        })
    }

    fn event(event: Event) -> Notice {
        Notice::Event(Received {
            event,
            reply_to: None,
        })
    }

    fn state(playback: Playback) -> Notice {
        state_volume(playback, 1.0)
    }

    fn state_volume(playback: Playback, volume: f64) -> Notice {
        event(Event::State(PlayerState {
            playback,
            volume,
            index: 0,
        }))
    }

    fn now_playing(id: &str) -> Notice {
        event(Event::NowPlaying(NowPlaying::Item(TrackInfo {
            id: id.into(),
            title: PlainText::sanitize("t"),
            artist: PlainText::sanitize("a"),
            album: PlainText::sanitize("b"),
            duration_ms: 180_000,
            artwork: None,
        })))
    }

    fn time(seconds: f64) -> Notice {
        event(Event::Time(Time {
            seconds,
            duration_seconds: Some(180.0),
        }))
    }

    fn failed(message: &str) -> Notice {
        event(Event::Error(HelperError {
            code: ErrorCode::PlaybackFailed,
            message: message.into(),
        }))
    }

    fn reports(out: &[EngineOut]) -> Vec<PlayerReport> {
        out.iter()
            .filter_map(|out| match out {
                EngineOut::Event(AppleEvent::Report(report)) => Some(report.clone()),
                _ => None,
            })
            .collect()
    }

    fn entry(n: u64) -> EntryId {
        EntryId::from_raw(n)
    }

    /// An engine playing item 1 ("a1"), confirmed by the helper and reported playing at `t`.
    fn playing(t: u64) -> (AppleEngine, FakeHelper) {
        let mut engine = AppleEngine::default();
        let mut helper = FakeHelper::default();
        engine.player(
            ms(t),
            window(1, Some(slot(1, "a1")), [None, None], true, 0),
            &mut helper,
        );
        engine.notice(ms(t), now_playing("a1"), &mut helper);
        engine.notice(ms(t), state(Playback::Playing), &mut helper);
        helper.take();
        (engine, helper)
    }

    #[test]
    fn a_new_item_sets_the_target_first_then_one_set_queue_seek_and_play() {
        let mut engine = AppleEngine::default();
        let mut helper = FakeHelper::default();
        engine.player(
            ms(0),
            window(1, Some(slot(1, "a1")), [None, None], true, 30_500),
            &mut helper,
        );
        assert_eq!(
            helper.take(),
            ["target a1 30.5 playing", "setQueue a1", "seek 30.5", "play"]
        );
        // Not playing, from the start: only the queue.
        engine.player(
            ms(10),
            window(2, Some(slot(2, "a2")), [None, None], false, 0),
            &mut helper,
        );
        assert_eq!(helper.take(), ["target a2 0 stopped", "setQueue a2"]);
    }

    /// Security, PR #57: the wired path never leaves an Apple item to the supervisor's mirror. Every `setQueue` is preceded
    /// by a target naming the same item, and no target is ever cleared.
    #[test]
    fn the_wired_path_never_falls_back_to_the_mirror_for_an_apple_item() {
        let mut engine = AppleEngine::default();
        let mut helper = FakeHelper::default();
        let steps = [
            window(1, Some(slot(1, "a1")), [Some(slot(2, "a2")), None], true, 0),
            PlayerCommand::Pause,
            window(2, Some(slot(2, "a2")), [None, None], true, 5_000),
            window(3, None, [None, None], false, 0),
            PlayerCommand::ResetSession,
            window(4, Some(slot(1, "a1")), [None, None], false, 0),
        ];
        let mut log = Vec::new();
        for (n, step) in steps.into_iter().enumerate() {
            engine.player(ms(n as u64 * 2_000), step, &mut helper);
            log.extend(helper.take());
        }
        assert!(!log.contains(&"target none".to_owned()), "{log:?}");
        for (n, line) in log.iter().enumerate() {
            if let Some(id) = line.strip_prefix("setQueue ") {
                let before = log[..n].iter().rev().find(|l| l.starts_with("target "));
                assert!(
                    before.is_some_and(|t| t.starts_with(&format!("target {id} "))),
                    "setQueue {id} without its target first: {log:?}"
                );
            }
        }
        assert!(
            !log.iter().any(|l| l == "never"),
            "no helper next or previous"
        );
    }

    #[test]
    fn the_same_item_in_a_newer_window_is_not_reloaded() {
        let (mut engine, mut helper) = playing(0);
        engine.player(
            ms(5_000),
            window(2, Some(slot(1, "a1")), [None, None], true, 40_000),
            &mut helper,
        );
        assert!(helper.take().is_empty(), "no setQueue, no seek");
        engine.player(
            ms(6_000),
            window(3, Some(slot(1, "a1")), [None, None], false, 40_000),
            &mut helper,
        );
        assert!(helper.take().contains(&"pause".to_owned()));
    }

    #[test]
    fn helper_events_become_core_reports_for_the_current_item_only() {
        let mut engine = AppleEngine::default();
        let mut helper = FakeHelper::default();
        engine.player(
            ms(0),
            window(7, Some(slot(1, "a1")), [None, None], true, 0),
            &mut helper,
        );
        // Before the helper names the item, nothing counts.
        assert!(reports(&engine.notice(ms(10), time(1.0), &mut helper)).is_empty());
        assert!(reports(&engine.notice(ms(10), now_playing("other"), &mut helper)).is_empty());
        assert_eq!(
            reports(&engine.notice(ms(20), now_playing("a1"), &mut helper)),
            [PlayerReport::Accepted {
                rev: WindowRev(7),
                entry: entry(1)
            }]
        );
        assert!(
            reports(&engine.notice(ms(20), now_playing("a1"), &mut helper)).is_empty(),
            "once"
        );
        assert_eq!(
            reports(&engine.notice(ms(30), state(Playback::Playing), &mut helper)),
            [PlayerReport::Started { entry: entry(1) }]
        );
        assert_eq!(
            reports(&engine.notice(ms(40), time(12.25), &mut helper)),
            [PlayerReport::Position {
                entry: entry(1),
                position_ms: 12_250
            }]
        );
        assert_eq!(
            reports(&engine.notice(ms(50), state(Playback::Ended), &mut helper)),
            [PlayerReport::Ended { entry: entry(1) }]
        );
        assert!(
            reports(&engine.notice(ms(60), state(Playback::Completed), &mut helper)).is_empty(),
            "ended once"
        );
    }

    #[test]
    fn a_settled_helper_side_pause_reaches_the_core_and_the_target() {
        let (mut engine, mut helper) = playing(0);
        engine.notice(ms(500), time(42.0), &mut helper);
        // A pause right after a command may be MusicKit passing through.
        engine.player(
            ms(10_000),
            PlayerCommand::Seek {
                position_ms: 50_000,
            },
            &mut helper,
        );
        helper.take();
        assert!(
            reports(&engine.notice(ms(10_100), state(Playback::Paused), &mut helper)).is_empty()
        );
        engine.notice(ms(10_200), state(Playback::Playing), &mut helper);
        // The helper pauses on its own (an audio device went away): the core and the restore target follow (W14).
        let out = engine.notice(ms(20_000), state(Playback::Paused), &mut helper);
        assert_eq!(
            reports(&out),
            [PlayerReport::Paused {
                entry: entry(1),
                position_ms: 50_000
            }]
        );
        assert_eq!(helper.take(), ["target a1 50 stopped"]);
    }

    #[test]
    fn ended_moves_the_target_to_the_next_apple_item_or_stops_it() {
        let mut engine = AppleEngine::default();
        let mut helper = FakeHelper::default();
        engine.player(
            ms(0),
            window(1, Some(slot(1, "a1")), [Some(slot(2, "a2")), None], true, 0),
            &mut helper,
        );
        engine.notice(ms(10), now_playing("a1"), &mut helper);
        engine.notice(ms(10), time(179.5), &mut helper);
        helper.take();
        engine.notice(ms(20), state(Playback::Ended), &mut helper);
        assert_eq!(
            helper.take(),
            ["target a2 0 playing"],
            "TPROBE6: not the end of the finished item"
        );

        let mut engine = AppleEngine::default();
        engine.player(
            ms(0),
            window(1, Some(slot(1, "a1")), [None, None], true, 0),
            &mut helper,
        );
        engine.notice(ms(10), now_playing("a1"), &mut helper);
        engine.notice(ms(10), time(179.5), &mut helper);
        helper.take();
        engine.notice(ms(20), state(Playback::Ended), &mut helper);
        assert_eq!(
            helper.take(),
            ["target a1 179.5 stopped"],
            "a local item or nothing comes next"
        );
    }

    fn dropped(id: u32, reason: DropReason) -> Notice {
        Notice::Dropped { id, reason }
    }

    fn failed_commands(out: &[EngineOut]) -> Vec<bool> {
        out.iter()
            .filter_map(|out| match out {
                EngineOut::Event(AppleEvent::CommandFailed { busy }) => Some(*busy),
                _ => None,
            })
            .collect()
    }

    /// Sol finding 2: a refused play shows the item paused and tells the page; an unknown id only logs.
    #[test]
    fn a_refused_play_is_a_calm_failure_and_shows_the_item_paused() {
        let (mut engine, mut helper) = playing(0);
        engine.player(ms(5_000), PlayerCommand::Pause, &mut helper);
        engine.player(ms(6_000), PlayerCommand::Play, &mut helper);
        let play = helper.last_id;
        helper.take();
        let out = engine.notice(ms(6_100), dropped(play, DropReason::Busy), &mut helper);
        assert_eq!(failed_commands(&out), [true]);
        assert_eq!(
            reports(&out),
            [PlayerReport::Paused {
                entry: entry(1),
                position_ms: 0
            }]
        );
        assert_eq!(helper.take(), ["target a1 0 stopped"]);
        // A refusal nobody sent from here (a catalog read, say) is only logged.
        let out = engine.notice(ms(6_200), dropped(999, DropReason::NotReady), &mut helper);
        assert!(
            failed_commands(&out).is_empty() && reports(&out).is_empty(),
            "{out:?}"
        );
    }

    /// Sol finding 2: a refused pause is sent again, a few times at most, so the music does stop.
    #[test]
    fn a_refused_pause_is_sent_again_until_it_goes_through() {
        let (mut engine, mut helper) = playing(0);
        engine.player(ms(5_000), PlayerCommand::Pause, &mut helper);
        helper.take();
        let mut now = ms(5_000);
        for _ in 0..PAUSE_RETRIES {
            let out = engine.notice(now, dropped(helper.last_id, DropReason::Busy), &mut helper);
            assert_eq!(failed_commands(&out), [true]);
            assert!(engine.tick(now + PAUSE_RETRY / 2, &mut helper).is_empty());
            assert!(helper.take().is_empty(), "not before the retry time");
            now += PAUSE_RETRY;
            engine.tick(now, &mut helper);
            assert_eq!(helper.take(), ["pause"]);
        }
        // The limit is reached: the next refusal is reported, not retried.
        engine.notice(
            now,
            dropped(helper.last_id, DropReason::Unwritable),
            &mut helper,
        );
        engine.tick(now + PAUSE_RETRY * 4, &mut helper);
        assert!(helper.take().is_empty());
        // While the helper is not ready the restore keeps the pause: no retry. A play in between cancels a retry.
        let (mut engine, mut helper) = playing(0);
        engine.player(ms(5_000), PlayerCommand::Pause, &mut helper);
        engine.notice(
            ms(5_000),
            dropped(helper.last_id, DropReason::NotReady),
            &mut helper,
        );
        engine.tick(ms(9_000), &mut helper);
        assert_eq!(helper.take(), ["pause", "target a1 0 stopped"]);
        engine.player(ms(10_000), PlayerCommand::Pause, &mut helper);
        engine.notice(
            ms(10_000),
            dropped(helper.last_id, DropReason::Busy),
            &mut helper,
        );
        engine.player(ms(10_100), PlayerCommand::Play, &mut helper);
        helper.take();
        engine.tick(ms(12_000), &mut helper);
        assert!(helper.take().is_empty(), "the user wants music again");
    }

    /// Sol finding 1: a time report from before a seek must not move the core or the restore target back.
    #[test]
    fn a_report_from_before_the_newest_seek_does_not_undo_it() {
        let (mut engine, mut helper) = playing(0);
        engine.player(
            ms(5_000),
            PlayerCommand::Seek {
                position_ms: 42_000,
            },
            &mut helper,
        );
        let out = engine.notice(ms(5_100), time(2.0), &mut helper);
        assert!(
            reports(&out).is_empty(),
            "the old position is not reported: {out:?}"
        );
        engine.player(ms(5_200), PlayerCommand::Pause, &mut helper);
        assert_eq!(
            helper.take(),
            ["seek 42", "pause", "target a1 42 stopped"],
            "the target keeps the seek position"
        );
        // A report near the seek shows it landed; reports are followed again from then on.
        let out = engine.notice(ms(5_300), time(42.5), &mut helper);
        assert_eq!(
            reports(&out),
            [PlayerReport::Position {
                entry: entry(1),
                position_ms: 42_500
            }]
        );
        let out = engine.notice(ms(5_400), time(3.0), &mut helper);
        assert_eq!(reports(&out).len(), 1);
        // A seek that never shows up stops holding reports back after the settle window.
        let (mut engine, mut helper) = playing(0);
        engine.player(
            ms(5_000),
            PlayerCommand::Seek {
                position_ms: 42_000,
            },
            &mut helper,
        );
        let late = ms(5_000) + SEEK_SETTLE;
        assert_eq!(
            reports(&engine.notice(late, time(2.0), &mut helper)).len(),
            1
        );
    }

    #[test]
    fn scrub_seeks_are_coalesced_to_four_a_second_and_the_last_one_is_sent() {
        // A one second drag ending on a position that has to wait, and one ending right on a send.
        for last_step in [39u64, 40] {
            let (mut engine, mut helper) = playing(0);
            let mut seeks = Vec::new();
            let mut collect = |helper: &mut FakeHelper| {
                seeks.extend(helper.take().into_iter().filter(|l| l.starts_with("seek")));
            };
            for step in 0..=last_step {
                let t = 10_000 + step * 25;
                engine.player(
                    ms(t),
                    PlayerCommand::Seek {
                        position_ms: 1_000 * step as u32,
                    },
                    &mut helper,
                );
                engine.tick(ms(t), &mut helper);
                collect(&mut helper);
            }
            for t in [11_300, 12_000, 13_000] {
                engine.tick(ms(t), &mut helper);
                collect(&mut helper);
            }
            let last = format!("seek {last_step}");
            // At most five (the first at once, then one per 250 ms); the final position always goes out, last and once.
            assert!(seeks.len() <= 5, "{seeks:?}");
            assert_eq!(seeks.last(), Some(&last), "{seeks:?}");
            assert_eq!(seeks.iter().filter(|s| **s == last).count(), 1, "{seeks:?}");
        }
    }

    #[test]
    fn commands_matching_the_settled_state_are_not_sent() {
        let (mut engine, mut helper) = playing(0);
        engine.player(ms(5_000), PlayerCommand::Play, &mut helper);
        assert!(helper.take().is_empty(), "already playing");
        engine.player(
            ms(5_000),
            PlayerCommand::SetVolume {
                percent: 100,
                muted: false,
            },
            &mut helper,
        );
        assert!(helper.take().is_empty(), "already at full volume");
        engine.player(
            ms(5_000),
            PlayerCommand::SetVolume {
                percent: 100,
                muted: true,
            },
            &mut helper,
        );
        assert_eq!(helper.take(), ["volume 0"]);
        engine.player(ms(5_000), PlayerCommand::Pause, &mut helper);
        assert_eq!(helper.take(), ["pause", "target a1 0 stopped"]);
        // The helper still says playing, but a pause was just sent: a play is not dropped.
        engine.player(ms(5_100), PlayerCommand::Play, &mut helper);
        assert_eq!(helper.take(), ["play"]);
        engine.notice(ms(5_200), state(Playback::Paused), &mut helper);
        // A pause is never dropped while a play may still be landing.
        engine.player(ms(5_300), PlayerCommand::Pause, &mut helper);
        assert!(helper.take().contains(&"pause".to_owned()));
        engine.player(ms(9_000), PlayerCommand::Pause, &mut helper);
        assert_eq!(
            helper.take(),
            ["target a1 0 stopped"],
            "settled paused: only the target"
        );
    }

    #[test]
    fn volume_syncs_mute_unmute_and_page_scoped_dedupe() {
        let mut engine = AppleEngine::default();
        let mut helper = FakeHelper::default();
        // The saved level can arrive before any item is loaded.
        engine.player(
            ms(0),
            PlayerCommand::SetVolume {
                percent: 25,
                muted: false,
            },
            &mut helper,
        );
        assert_eq!(helper.take(), ["volume 0.25"]);
        engine.player(
            ms(10),
            window(1, Some(slot(1, "a1")), [None, None], false, 0),
            &mut helper,
        );
        helper.take();
        engine.player(
            ms(20),
            PlayerCommand::SetVolume {
                percent: 25,
                muted: true,
            },
            &mut helper,
        );
        assert_eq!(helper.take(), ["volume 0"]);
        engine.player(
            ms(30),
            PlayerCommand::SetVolume {
                percent: 25,
                muted: false,
            },
            &mut helper,
        );
        assert_eq!(
            helper.take(),
            ["volume 0.25"],
            "unmute restores the saved percentage"
        );
        // The current page reports the settled level: a repeated 25% edit is not sent again on this page.
        engine.notice(ms(40), state_volume(Playback::Idle, 0.25), &mut helper);
        engine.player(
            ms(50),
            PlayerCommand::SetVolume {
                percent: 25,
                muted: false,
            },
            &mut helper,
        );
        assert!(helper.take().is_empty());
        // A new page clears the previous page's report, so the same level is written again.
        engine.notice(ms(60), Notice::Status(Status::Recovering), &mut helper);
        engine.notice(ms(70), Notice::Status(Status::Ready), &mut helper);
        helper.take();
        engine.player(
            ms(80),
            PlayerCommand::SetVolume {
                percent: 25,
                muted: false,
            },
            &mut helper,
        );
        assert_eq!(
            helper.take(),
            ["volume 0.25"],
            "a report from the previous page does not suppress the new page's write"
        );
    }

    #[test]
    fn a_quick_volume_reversal_to_the_reported_level_is_still_sent() {
        let (mut engine, mut helper) = playing(0);
        helper.take();
        engine.notice(ms(10), state_volume(Playback::Playing, 0.25), &mut helper);
        helper.take();
        // 25% is reported, then 80% is requested, then 25% again before either write reported back.
        engine.player(
            ms(20),
            PlayerCommand::SetVolume {
                percent: 80,
                muted: false,
            },
            &mut helper,
        );
        engine.player(
            ms(30),
            PlayerCommand::SetVolume {
                percent: 25,
                muted: false,
            },
            &mut helper,
        );
        assert_eq!(
            helper.take(),
            ["volume 0.8", "volume 0.25"],
            "the reversal is sent against the newest request, not dropped against the old report"
        );
        // The 80% report landing late changes neither the newest request nor a repeated 25% edit.
        engine.notice(ms(40), state_volume(Playback::Playing, 0.8), &mut helper);
        assert!(helper.take().is_empty());
        engine.notice(ms(50), state_volume(Playback::Playing, 0.25), &mut helper);
        engine.player(
            ms(60),
            PlayerCommand::SetVolume {
                percent: 25,
                muted: false,
            },
            &mut helper,
        );
        assert!(
            helper.take().is_empty(),
            "25% is the newest request and the page reports it"
        );
    }

    #[test]
    fn started_confirms_after_playing_and_now_playing_in_either_order() {
        for state_first in [false, true] {
            let mut engine = AppleEngine::default();
            let mut helper = FakeHelper::default();
            engine.player(
                ms(0),
                window(1, Some(slot(1, "a1")), [None, None], true, 0),
                &mut helper,
            );
            helper.take();
            if state_first {
                // Loading and Waiting are transient: no start, no pause and no extra command.
                let out = engine.notice(ms(10), state(Playback::Loading), &mut helper);
                assert!(reports(&out).is_empty(), "{:?}", reports(&out));
                let out = engine.notice(ms(20), state(Playback::Waiting), &mut helper);
                assert!(reports(&out).is_empty(), "{:?}", reports(&out));
                let out = engine.notice(ms(30), state(Playback::Playing), &mut helper);
                assert!(
                    !reports(&out)
                        .iter()
                        .any(|r| matches!(r, PlayerReport::Started { .. })),
                    "no confirmation before NowPlaying names the item"
                );
                let out = engine.notice(ms(40), now_playing("a1"), &mut helper);
                let seen = reports(&out);
                assert!(
                    matches!(
                        seen.as_slice(),
                        [
                            PlayerReport::Accepted { entry: accepted, .. },
                            PlayerReport::Started { entry: started }
                        ] if *accepted == entry(1) && *started == entry(1)
                    ),
                    "{seen:?}"
                );
            } else {
                let out = engine.notice(ms(10), now_playing("a1"), &mut helper);
                assert!(matches!(
                    reports(&out).as_slice(),
                    [PlayerReport::Accepted { entry: accepted, .. }] if *accepted == entry(1)
                ));
                let out = engine.notice(ms(20), state(Playback::Playing), &mut helper);
                assert!(matches!(
                    reports(&out).as_slice(),
                    [PlayerReport::Started { entry: started }] if *started == entry(1)
                ));
            }
            let out = engine.notice(ms(50), state(Playback::Playing), &mut helper);
            assert!(
                reports(&out).is_empty(),
                "a repeated state does not confirm twice"
            );
        }
    }

    #[test]
    fn a_pre_start_pause_after_settle_keeps_intent_while_post_start_pause_reports() {
        let mut engine = AppleEngine::default();
        let mut helper = FakeHelper::default();
        engine.player(
            ms(0),
            window(1, Some(slot(1, "a1")), [None, None], true, 0),
            &mut helper,
        );
        engine.notice(ms(10), now_playing("a1"), &mut helper);
        // Well past SETTLE, but before any Playing: this is a startup transient, not the user's pause.
        let out = engine.notice(ms(5_000), state(Playback::Paused), &mut helper);
        assert!(
            reports(&out).is_empty(),
            "pre-start pause must not clear intent: {:?}",
            reports(&out)
        );
        let out = engine.notice(ms(5_100), state(Playback::Playing), &mut helper);
        assert!(matches!(
            reports(&out).as_slice(),
            [PlayerReport::Started { entry: started }] if *started == entry(1)
        ));
        // Once playback started, a settled Paused is genuine and clears intent as before.
        let out = engine.notice(ms(10_000), state(Playback::Paused), &mut helper);
        assert!(matches!(
            reports(&out).as_slice(),
            [PlayerReport::Paused { entry: paused, position_ms: 0 }] if *paused == entry(1)
        ));
        // Playing again after that pause needs a fresh confirmation.
        engine.player(ms(10_100), PlayerCommand::Play, &mut helper);
        assert!(helper.take().contains(&"play".to_owned()));
        let out = engine.notice(ms(10_200), state(Playback::Playing), &mut helper);
        assert!(matches!(
            reports(&out).as_slice(),
            [PlayerReport::Started { entry: started }] if *started == entry(1)
        ));
    }

    #[test]
    fn a_user_pause_while_pending_still_reports_paused() {
        let mut engine = AppleEngine::default();
        let mut helper = FakeHelper::default();
        engine.player(
            ms(0),
            window(1, Some(slot(1, "a1")), [None, None], true, 0),
            &mut helper,
        );
        engine.notice(ms(10), now_playing("a1"), &mut helper);
        engine.player(ms(20), PlayerCommand::Pause, &mut helper);
        assert!(helper.take().contains(&"pause".to_owned()));
        let out = engine.notice(ms(30), state(Playback::Paused), &mut helper);
        assert!(matches!(
            reports(&out).as_slice(),
            [PlayerReport::Paused { entry: paused, position_ms: 0 }] if *paused == entry(1)
        ));
    }

    #[test]
    fn a_late_playing_after_the_user_paused_does_not_confirm_or_consume_the_next_start() {
        let mut engine = AppleEngine::default();
        let mut helper = FakeHelper::default();
        engine.player(
            ms(0),
            window(1, Some(slot(1, "a1")), [None, None], true, 0),
            &mut helper,
        );
        helper.take();
        engine.notice(ms(10), now_playing("a1"), &mut helper);
        // MusicKit reports a startup Paused: ignored while the user still wants to play.
        let out = engine.notice(ms(20), state(Playback::Paused), &mut helper);
        assert!(reports(&out).is_empty(), "{:?}", reports(&out));
        engine.player(ms(30), PlayerCommand::Pause, &mut helper);
        assert!(helper.take().contains(&"pause".to_owned()));
        // A Playing report from before the pause arrives late: the user wants pause, so it is not a confirmation.
        let out = engine.notice(ms(40), state(Playback::Playing), &mut helper);
        assert!(
            reports(&out).is_empty(),
            "a late Playing while paused must not report or consume the next start: {:?}",
            reports(&out)
        );
        // Resuming now needs a fresh Playing, which confirms the start.
        engine.player(ms(50), PlayerCommand::Play, &mut helper);
        assert!(helper.take().contains(&"play".to_owned()));
        let out = engine.notice(ms(60), state(Playback::Playing), &mut helper);
        assert!(
            matches!(
                reports(&out).as_slice(),
                [PlayerReport::Started { entry: started }] if *started == entry(1)
            ),
            "{:?}",
            reports(&out)
        );
    }

    #[test]
    fn pause_then_play_inside_settle_needs_a_fresh_playing_report() {
        let (mut engine, mut helper) = playing(0);
        helper.take();
        // The user pauses: the earlier start confirmation is cleared even before a Paused report arrives.
        engine.player(ms(100), PlayerCommand::Pause, &mut helper);
        assert!(
            helper.take().contains(&"pause".to_owned()),
            "the pause goes to the helper"
        );
        // Play right away, inside SETTLE, with no Paused report in between: the play is sent, not dropped as settled.
        engine.player(ms(200), PlayerCommand::Play, &mut helper);
        assert_eq!(helper.take(), ["play"]);
        // The stale Playing from before the pause cannot confirm; a fresh Playing does.
        let out = engine.notice(ms(300), state(Playback::Playing), &mut helper);
        assert!(
            matches!(
                reports(&out).as_slice(),
                [PlayerReport::Started { entry: started }] if *started == entry(1)
            ),
            "{:?}",
            reports(&out)
        );
    }

    #[test]
    fn a_start_that_never_confirms_gives_up_at_its_deadline_and_returns_to_paused() {
        let mut engine = AppleEngine::default();
        let mut helper = FakeHelper::default();
        engine.player(
            ms(0),
            window(1, Some(slot(1, "a1")), [None, None], true, 0),
            &mut helper,
        );
        engine.notice(ms(10), now_playing("a1"), &mut helper);
        helper.take();
        assert!(
            engine.tick(ms(29_999), &mut helper).is_empty(),
            "still pending just before the deadline"
        );
        let out = engine.tick(ms(30_000), &mut helper);
        assert!(
            matches!(
                reports(&out).as_slice(),
                [PlayerReport::Paused { entry: paused, position_ms: 0 }] if *paused == entry(1)
            ),
            "a start that never confirmed reports paused at the deadline: {:?}",
            reports(&out)
        );
        assert!(
            helper.take().contains(&"pause".to_owned()),
            "the helper is told to pause when the pending start is given up"
        );
        // A Playing after giving up neither confirms nor reports a start.
        let out = engine.notice(ms(30_100), state(Playback::Playing), &mut helper);
        assert!(reports(&out).is_empty(), "{:?}", reports(&out));
    }

    #[test]
    fn a_held_play_released_after_the_production_volume_budget_still_starts_before_the_deadline() {
        let budget = banana_apple::supervisor::volume_gate_release_budget();
        // Production-equivalent relation: the supervisor may hold Play for the whole volume budget before releasing it;
        // the helper then needs time to actually start. The engine deadline must not cut that off.
        let helper_start = Duration::from_secs(3);
        assert!(
            budget + helper_start < START_DEADLINE,
            "volume budget {budget:?} plus helper start {helper_start:?} must fit inside the start deadline {START_DEADLINE:?}"
        );
        let budget_ms = u64::try_from(budget.as_millis()).expect("budget fits u64");
        let mut engine = AppleEngine::default();
        let mut helper = FakeHelper::default();
        engine.player(
            ms(0),
            window(1, Some(slot(1, "a1")), [None, None], true, 0),
            &mut helper,
        );
        engine.notice(ms(10), now_playing("a1"), &mut helper);
        helper.take();
        // The supervisor holds Play behind an unconfirmed volume write for the full budget; the engine still waits.
        let out = engine.tick(ms(budget_ms), &mut helper);
        assert!(
            reports(&out).is_empty(),
            "the engine must not cancel a play the supervisor is still holding behind volume: {:?}",
            reports(&out)
        );
        assert!(
            !helper.take().contains(&"pause".to_owned()),
            "no deadline Pause is sent while the held play can still be released in time"
        );
        // Once released, the helper starts three seconds later, still inside the deadline, and confirms Started.
        let started_at = ms(budget_ms + 3_000);
        assert!(started_at < START_DEADLINE);
        let out = engine.notice(started_at, state(Playback::Playing), &mut helper);
        assert!(
            matches!(
                reports(&out).as_slice(),
                [PlayerReport::Started { entry: started }] if *started == entry(1)
            ),
            "{:?}",
            reports(&out)
        );
    }

    #[test]
    fn a_user_pause_after_settle_sends_an_explicit_pause_while_play_is_pending() {
        // The helper reports a pre-start Paused, which leaves the play intent active. Long past SETTLE, the user pauses:
        // the engine must still send Pause so the supervisor cancels a play it may be holding behind volume.
        let mut engine = AppleEngine::default();
        let mut helper = FakeHelper::default();
        engine.player(
            ms(0),
            window(1, Some(slot(1, "a1")), [None, None], true, 0),
            &mut helper,
        );
        engine.notice(ms(10), now_playing("a1"), &mut helper);
        let out = engine.notice(ms(20), state(Playback::Paused), &mut helper);
        assert!(reports(&out).is_empty(), "{:?}", reports(&out));
        helper.take();
        engine.player(ms(10_000), PlayerCommand::Pause, &mut helper);
        let taken = helper.take();
        assert!(
            taken.contains(&"pause".to_owned()),
            "an explicit Pause goes out even though the helper already reports a settled Paused: {taken:?}"
        );
        assert!(
            taken.contains(&"target a1 0 stopped".to_owned()),
            "{taken:?}"
        );

        // Stopping the item in the same pending state also sends the explicit Pause.
        let mut engine = AppleEngine::default();
        let mut helper = FakeHelper::default();
        engine.player(
            ms(0),
            window(1, Some(slot(1, "a1")), [None, None], true, 0),
            &mut helper,
        );
        engine.notice(ms(10), now_playing("a1"), &mut helper);
        let out = engine.notice(ms(20), state(Playback::Paused), &mut helper);
        assert!(reports(&out).is_empty(), "{:?}", reports(&out));
        helper.take();
        engine.player(ms(10_000), PlayerCommand::ResetSession, &mut helper);
        let taken = helper.take();
        assert!(
            taken.contains(&"pause".to_owned()),
            "stopping a pending item sends an explicit Pause even with a settled Paused report: {taken:?}"
        );
    }

    #[test]
    fn recovery_waits_for_a_fresh_playing_report_to_confirm_again() {
        let (mut engine, mut helper) = playing(0);
        helper.take();
        engine.notice(ms(2_000), Notice::Status(Status::Recovering), &mut helper);
        engine.notice(ms(3_000), Notice::Status(Status::Ready), &mut helper);
        helper.take();
        // The new page reports Playing; that fresh report is the confirmation.
        let out = engine.notice(ms(3_100), state(Playback::Playing), &mut helper);
        assert!(matches!(
            reports(&out).as_slice(),
            [PlayerReport::Started { entry: started }] if *started == entry(1)
        ));
        let out = engine.notice(ms(3_200), now_playing("a1"), &mut helper);
        assert!(
            !reports(&out)
                .iter()
                .any(|r| matches!(r, PlayerReport::Started { .. })),
            "NowPlaying after the fresh Playing does not confirm twice"
        );
    }

    #[test]
    fn upcoming_apple_items_are_confirmed_by_lookup_once() {
        let mut engine = AppleEngine::default();
        let mut helper = FakeHelper::default();
        let out = engine.player(
            ms(0),
            window(
                3,
                None,
                [Some(slot(5, "n5")), Some(slot(6, "n6"))],
                false,
                0,
            ),
            &mut helper,
        );
        assert_eq!(
            out,
            [EngineOut::Lookup {
                rev: WindowRev(3),
                items: vec![(entry(5), "n5".into()), (entry(6), "n6".into())],
            }]
        );
        let again = engine.player(
            ms(10),
            window(
                4,
                None,
                [Some(slot(5, "n5")), Some(slot(6, "n6"))],
                false,
                0,
            ),
            &mut helper,
        );
        assert!(again.is_empty(), "no second lookup");
        assert_eq!(
            reports(&engine.confirmed(WindowRev(3), entry(5), true)),
            [PlayerReport::Accepted {
                rev: WindowRev(3),
                entry: entry(5)
            }]
        );
        assert_eq!(
            reports(&engine.confirmed(WindowRev(3), entry(6), false)),
            [PlayerReport::Rejected {
                rev: WindowRev(3),
                entry: entry(6),
                reason: UnavailableReason::NotInStorefront
            }]
        );
        assert!(
            engine.confirmed(WindowRev(3), entry(9), true).is_empty(),
            "not upcoming"
        );
        assert!(
            helper.take().is_empty(),
            "a lookup never touches the player"
        );
    }

    /// Sol finding 3: a lookup that failed is asked again later, a bounded number of times, and a newer window does not
    /// skip the wait or forget the item.
    #[test]
    fn a_failed_lookup_is_retried_with_backoff_a_few_times() {
        let mut engine = AppleEngine::default();
        let mut helper = FakeHelper::default();
        let upcoming = |rev| window(rev, None, [Some(slot(5, "n5")), None], false, 0);
        let lookup = |rev| {
            vec![EngineOut::Lookup {
                rev: WindowRev(rev),
                items: vec![(entry(5), "n5".into())],
            }]
        };
        assert_eq!(engine.player(ms(0), upcoming(1), &mut helper), lookup(1));
        // Still pending: a newer window does not ask twice.
        assert!(engine.player(ms(100), upcoming(2), &mut helper).is_empty());
        engine.lookup_failed(ms(1_000), &[entry(5)]);
        assert!(
            engine.tick(ms(2_900), &mut helper).is_empty(),
            "not before the backoff"
        );
        assert!(
            engine
                .player(ms(2_950), upcoming(3), &mut helper)
                .is_empty()
        );
        assert_eq!(engine.tick(ms(3_000), &mut helper), lookup(3));
        engine.lookup_failed(ms(3_500), &[entry(5)]);
        assert!(
            engine.tick(ms(7_400), &mut helper).is_empty(),
            "the backoff doubles"
        );
        assert_eq!(engine.tick(ms(7_500), &mut helper), lookup(3));
        // The third failure is the last: nothing more is asked.
        engine.lookup_failed(ms(8_000), &[entry(5)]);
        assert!(engine.tick(ms(60_000), &mut helper).is_empty());
        assert!(
            engine
                .player(ms(60_000), upcoming(4), &mut helper)
                .is_empty()
        );
        // A retry that is answered confirms the item as usual.
        let mut engine = AppleEngine::default();
        engine.player(ms(0), upcoming(1), &mut helper);
        engine.lookup_failed(ms(0), &[entry(5)]);
        assert_eq!(engine.tick(ms(2_000), &mut helper), lookup(1));
        assert_eq!(
            reports(&engine.confirmed(WindowRev(1), entry(5), true)),
            [PlayerReport::Accepted {
                rev: WindowRev(1),
                entry: entry(5)
            }]
        );
        assert!(engine.tick(ms(60_000), &mut helper).is_empty());
    }

    #[test]
    fn leaving_the_apple_item_pauses_it_and_stops_the_target() {
        let (mut engine, mut helper) = playing(0);
        engine.player(
            ms(5_000),
            window(2, None, [None, None], true, 0),
            &mut helper,
        );
        assert_eq!(helper.take(), ["pause", "target a1 0 stopped"]);
        let (mut engine, mut helper) = playing(0);
        engine.player(ms(5_000), PlayerCommand::ResetSession, &mut helper);
        assert_eq!(helper.take(), ["pause", "target a1 0 stopped"]);
        engine.player(ms(6_000), PlayerCommand::Play, &mut helper);
        assert!(helper.take().is_empty(), "nothing to play");
    }

    #[test]
    fn engine_restarted_only_when_the_supervisor_gives_up_a_restore_lapses_or_the_user_retries() {
        use banana_apple::machine::UnavailableReason as Why;
        let restarted = |out: &[EngineOut]| reports(out).contains(&PlayerReport::EngineRestarted);
        // A restart that restores the item is invisible.
        let (mut engine, mut helper) = playing(0);
        assert!(!restarted(&engine.notice(
            ms(1_000),
            Notice::Status(Status::Recovering),
            &mut helper
        )));
        assert!(!restarted(&engine.notice(
            ms(9_000),
            Notice::Status(Status::Ready),
            &mut helper
        )));
        // A loss older than the resume limit did not come back.
        assert!(!restarted(&engine.notice(
            ms(10_000),
            Notice::Status(Status::Recovering),
            &mut helper
        )));
        assert!(restarted(&engine.notice(
            ms(140_000),
            Notice::Status(Status::Ready),
            &mut helper
        )));
        // Given up: once.
        let (mut engine, mut helper) = playing(0);
        assert!(restarted(&engine.notice(
            ms(1_000),
            Notice::Status(Status::Unavailable(Why::HelperFailing)),
            &mut helper
        )));
        assert!(!restarted(&engine.retry(&mut helper)), "already told");
        assert_eq!(helper.retries, 1);
        // Retry from protected playback: the item starts over in the core.
        let (mut engine, mut helper) = playing(0);
        engine.notice(
            ms(1_000),
            Notice::Status(Status::CdmUnavailable(None)),
            &mut helper,
        );
        assert!(restarted(&engine.retry(&mut helper)));
        // Without an Apple item there is nothing to restart.
        let mut engine = AppleEngine::default();
        assert!(!restarted(&engine.notice(
            ms(1_000),
            Notice::Status(Status::Unavailable(Why::HelperFailing)),
            &mut helper
        )));
    }

    #[test]
    fn playback_failures_name_a_reason_and_an_expired_authorization_suspends() {
        let (mut engine, mut helper) = playing(0);
        let out = engine.notice(
            ms(1_000),
            failed("The user's subscription has lapsed"),
            &mut helper,
        );
        assert_eq!(
            reports(&out),
            [PlayerReport::Failed {
                entry: entry(1),
                reason: UnavailableReason::SubscriptionInactive
            }]
        );
        assert_eq!(helper.take(), ["pause", "target a1 0 stopped"]);
        // A restricted current item stays on the same paused entry: pause first so a failed queue load cannot leave
        // the previous track playing, and never advance to another occurrence.
        let (mut engine, mut helper) = playing(0);
        let out = engine.notice(
            ms(1_000),
            failed("CONTENT_RESTRICTED explicit content"),
            &mut helper,
        );
        assert_eq!(
            reports(&out),
            [PlayerReport::Failed {
                entry: entry(1),
                reason: UnavailableReason::Restricted
            }]
        );
        assert_eq!(helper.take(), ["pause", "target a1 0 stopped"]);
        let (mut engine, mut helper) = playing(0);
        let out = engine.notice(
            ms(1_000),
            failed("AUTHORIZATION_ERROR: not authorized"),
            &mut helper,
        );
        assert!(out.contains(&EngineOut::Event(AppleEvent::Account(
            AppleAccount::Expired
        ))));
        for (message, reason) in [
            (
                "CONTENT_RESTRICTED explicit content",
                UnavailableReason::Restricted,
            ),
            (
                "NETWORK_ERROR: request timed out",
                UnavailableReason::Connection,
            ),
            (
                "This item is not available in your storefront",
                UnavailableReason::NotInStorefront,
            ),
            ("decode failed", UnavailableReason::Unknown),
            // The helper leads with MusicKit's reason code (and, for a restriction, MusicKit's own web flag). The code
            // decides, whatever language the text after it is in.
            (
                "CONTENT_RESTRICTED: Content restricted [web restrictions flag on]",
                UnavailableReason::Restricted,
            ),
            (
                "CONTENT_RESTRICTED: Conteudo restrito [web restrictions flag off]",
                UnavailableReason::Restricted,
            ),
            (
                "SUBSCRIPTION_ERROR: Assinatura necessaria",
                UnavailableReason::SubscriptionInactive,
            ),
            ("TOKEN_EXPIRED: x", UnavailableReason::AuthorizationExpired),
            ("GEO_BLOCK: x", UnavailableReason::NotInStorefront),
            // A known code is never overridden by words in the text, and an unknown code is an honest unknown.
            (
                "CONTENT_UNAVAILABLE: restricted in your region",
                UnavailableReason::Unknown,
            ),
            (
                "MEDIA_KEY: explicit parental restricted",
                UnavailableReason::Unknown,
            ),
        ] {
            assert_eq!(failure_reason(message), reason, "{message}");
        }
        // No Apple item: nothing to fail.
        let mut engine = AppleEngine::default();
        assert!(reports(&engine.notice(ms(0), failed("subscription"), &mut helper)).is_empty());
    }

    #[test]
    fn each_restriction_source_has_its_own_log_line() {
        for (message, line) in [
            (
                "CONTENT_RESTRICTED: Content restricted [web restrictions flag on, storefront default]",
                "apple playback failed: restricted, MusicKit storefront default kept after a sign-out, restart Banana",
            ),
            (
                "CONTENT_RESTRICTED: Content restricted [web restrictions flag off]",
                "apple playback failed: restricted by Apple, MusicKit web restrictions flag off",
            ),
            (
                "CONTENT_RESTRICTED: Content restricted",
                "apple playback failed: restricted",
            ),
        ] {
            let (mut engine, mut helper) = playing(0);
            let out = engine.notice(ms(1_000), failed(message), &mut helper);
            assert!(out.contains(&EngineOut::Log(line)), "{message}: {out:?}");
        }
    }

    #[test]
    fn a_refused_play_after_a_restricted_queue_changes_nothing_and_logs_the_web_flag() {
        // MusicKit removed the explicit song itself (its web restrictions flag is on): the item is restricted and paused.
        let (mut engine, mut helper) = playing(0);
        let out = engine.notice(
            ms(1_000),
            failed("CONTENT_RESTRICTED: Content restricted [web restrictions flag on]"),
            &mut helper,
        );
        assert_eq!(
            reports(&out),
            [PlayerReport::Failed {
                entry: entry(1),
                reason: UnavailableReason::Restricted
            }]
        );
        assert!(out.contains(&EngineOut::Log(
            "apple playback failed: restricted, MusicKit web restrictions flag on from Apple's sign-in answer"
        )));
        helper.take();
        // The helper then refuses the play queued behind the failed load. That refusal is not a failure of the page or of
        // the sign in: no report, no status change, no command, no account event.
        let refused = engine.notice(
            ms(1_010),
            event(Event::Error(HelperError {
                code: ErrorCode::QueueNotLoaded,
                message: "queue not loaded".into(),
            })),
            &mut helper,
        );
        assert_eq!(
            refused,
            [EngineOut::Log("apple play refused: queue not loaded")]
        );
        assert!(helper.take().is_empty());
    }

    #[test]
    fn the_card_state_follows_the_supervisor_and_the_sign_in() {
        use banana_apple::machine::UnavailableReason as Why;
        let mut engine = AppleEngine::default();
        let mut helper = FakeHelper::default();
        let status = |engine: &AppleEngine| match engine.status_event() {
            AppleEvent::Status { state, reason } => (state, reason),
            other => panic!("{other:?}"),
        };
        assert_eq!(status(&engine), (AppleState::Starting, None));
        engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
        assert_eq!(
            status(&engine),
            (AppleState::Starting, None),
            "until the helper says who is signed in"
        );
        let auth = |state| {
            event(Event::AuthStatus(AuthStatus {
                configured: true,
                state,
                reason: None,
            }))
        };
        engine.notice(ms(0), auth(AuthState::SignedOut), &mut helper);
        assert_eq!(status(&engine), (AppleState::SignedOut, None));
        engine.notice(ms(0), auth(AuthState::SignedIn), &mut helper);
        assert_eq!(status(&engine), (AppleState::Connected, None));
        let out = engine.notice(ms(0), auth(AuthState::SignedOut), &mut helper);
        assert!(out.contains(&EngineOut::Event(AppleEvent::Account(
            AppleAccount::SignedOut
        ))));
        engine.notice(
            ms(0),
            Notice::Status(Status::Unavailable(Why::TokenFailed)),
            &mut helper,
        );
        assert_eq!(
            status(&engine),
            (AppleState::Unavailable, Some(AppleReason::TokenInvalid))
        );
        engine.notice(ms(0), Notice::Status(Status::Recovering), &mut helper);
        assert_eq!(status(&engine), (AppleState::Recovering, None));
    }

    fn auth_status(state: AuthState) -> Notice {
        event(Event::AuthStatus(AuthStatus {
            configured: true,
            state,
            reason: None,
        }))
    }

    fn status_events(out: &[EngineOut]) -> Vec<(AppleState, Option<AppleReason>)> {
        out.iter()
            .filter_map(|o| match o {
                EngineOut::Event(AppleEvent::Status { state, reason }) => Some((*state, *reason)),
                _ => None,
            })
            .collect()
    }

    fn auth_with(state: AuthState, reason: Option<AuthReason>) -> Notice {
        event(Event::AuthStatus(AuthStatus {
            configured: true,
            state,
            reason,
        }))
    }

    /// S5 contract: every sign-in attempt ends with a fresh card status, whatever its outcome, so the page's Sign in button
    /// never stays stuck. A failed attempt says why.
    #[test]
    fn every_sign_in_attempt_ends_with_a_fresh_status() {
        let signed_out = (AppleState::SignedOut, None);
        let mut engine = AppleEngine::default();
        let mut helper = FakeHelper::default();
        engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
        engine.notice(ms(0), auth_status(AuthState::SignedOut), &mut helper);
        helper.take();
        // Without an attempt, the same state again sends nothing.
        assert!(
            status_events(&engine.notice(ms(0), auth_status(AuthState::SignedOut), &mut helper))
                .is_empty()
        );
        for (state, reason, expected) in [
            (
                AuthState::SignedOut,
                Some(AuthReason::Cancelled),
                Some(AppleReason::SignInCancelled),
            ),
            (
                AuthState::Failed,
                Some(AuthReason::Denied),
                Some(AppleReason::SignInDenied),
            ),
            (
                AuthState::Failed,
                Some(AuthReason::Unsupported),
                Some(AppleReason::SignInUnsupported),
            ),
            (
                AuthState::Failed,
                Some(AuthReason::Unknown),
                Some(AppleReason::SignInFailed),
            ),
            (AuthState::Failed, None, Some(AppleReason::SignInFailed)),
            (AuthState::SignedOut, None, None),
        ] {
            assert!(status_events(&engine.sign_in(ms(0), &mut helper)).is_empty());
            assert_eq!(helper.take(), ["other"], "authorize");
            assert!(
                status_events(&engine.notice(
                    ms(0),
                    auth_status(AuthState::Authorizing),
                    &mut helper
                ))
                .is_empty()
            );
            assert_eq!(
                status_events(&engine.notice(
                    ms(0),
                    auth_reply(state, reason, helper.last_id),
                    &mut helper
                )),
                [(AppleState::SignedOut, expected)],
                "{state:?} {reason:?}"
            );
        }
        // The authorize never reached the helper.
        engine.sign_in(ms(0), &mut helper);
        let out = engine.notice(
            ms(0),
            dropped(helper.last_id, DropReason::Busy),
            &mut helper,
        );
        assert_eq!(status_events(&out), [signed_out]);
        assert!(failed_commands(&out).is_empty(), "not a transport failure");
        // The helper answered the authorize with an error.
        engine.sign_in(ms(0), &mut helper);
        let out = engine.notice(
            ms(0),
            Notice::Event(Received {
                event: Event::Error(HelperError {
                    code: ErrorCode::MusickitUnavailable,
                    message: String::new(),
                }),
                reply_to: Some(helper.last_id),
            }),
            &mut helper,
        );
        assert_eq!(
            status_events(&out),
            [(AppleState::SignedOut, Some(AppleReason::SignInFailed))]
        );
        // A sign-in that works sends one status.
        engine.sign_in(ms(0), &mut helper);
        let out = engine.notice(
            ms(0),
            auth_reply(AuthState::SignedIn, None, helper.last_id),
            &mut helper,
        );
        assert_eq!(status_events(&out), [(AppleState::Connected, None)]);
        // The helper restarting ends the attempt with its own status; a later report is not an answer to it.
        engine.notice(ms(0), auth_status(AuthState::SignedOut), &mut helper);
        engine.sign_in(ms(0), &mut helper);
        let out = engine.notice(ms(0), Notice::Status(Status::Recovering), &mut helper);
        assert_eq!(status_events(&out), [(AppleState::Recovering, None)]);
        engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
        assert!(
            status_events(&engine.notice(ms(0), auth_status(AuthState::SignedOut), &mut helper))
                .is_empty()
        );
    }

    fn auth_reply(state: AuthState, reason: Option<AuthReason>, reply_to: u32) -> Notice {
        Notice::Event(Received {
            event: Event::AuthStatus(AuthStatus {
                configured: true,
                state,
                reason,
            }),
            reply_to: Some(reply_to),
        })
    }

    /// Sol (98ec8ea) finding 4: the warning follows the token the helper was configured with; a new longer lived token
    /// clears it at once, and a new short lived one brings it back.
    #[test]
    fn a_new_token_updates_the_expiry_warning() {
        use crate::apple::token::EXPIRY_WARNING;
        let hour = Duration::from_secs(3600);
        let mut engine = AppleEngine::default();
        let mut helper = FakeHelper::default();
        engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
        engine.notice(ms(0), auth_status(AuthState::SignedIn), &mut helper);
        assert_eq!(
            status_events(&engine.token_lifetime(ms(0), hour)),
            [(AppleState::Connected, Some(AppleReason::TokenExpiring))]
        );
        assert_eq!(
            status_events(&engine.token_lifetime(ms(10), EXPIRY_WARNING * 4)),
            [(AppleState::Connected, None)],
            "a rotated token clears the warning"
        );
        assert!(
            status_events(&engine.token_lifetime(ms(20), EXPIRY_WARNING * 4)).is_empty(),
            "no change, no status"
        );
        assert_eq!(
            status_events(&engine.token_lifetime(ms(30), hour)),
            [(AppleState::Connected, Some(AppleReason::TokenExpiring))]
        );
    }

    /// Sol (98ec8ea) finding 3: an expired playback authorization suspends the queue and shows the card signed out, so the
    /// user can sign in again; it is not a sign-out, so a later signed out report from the helper does not wipe.
    #[test]
    fn an_expired_authorization_offers_sign_in_without_a_sign_out() {
        let (mut engine, mut helper) = playing(0);
        engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
        engine.notice(ms(0), auth_status(AuthState::SignedIn), &mut helper);
        let out = engine.notice(
            ms(1_000),
            failed("AUTHORIZATION_ERROR: not authorized"),
            &mut helper,
        );
        assert!(out.contains(&EngineOut::Event(AppleEvent::Account(
            AppleAccount::Expired
        ))));
        assert!(!out.contains(&EngineOut::Event(AppleEvent::Account(
            AppleAccount::SignedOut
        ))));
        assert_eq!(status_events(&out), [(AppleState::SignedOut, None)]);
        // MusicKit noticing the expiry is not a sign-out by the user.
        let out = engine.notice(ms(1_100), auth_status(AuthState::SignedOut), &mut helper);
        assert!(!out.contains(&EngineOut::Event(AppleEvent::Account(
            AppleAccount::SignedOut
        ))));
        // Signing in again shows the card connected.
        engine.sign_in(ms(2_000), &mut helper);
        let out = engine.notice(ms(2_100), auth_status(AuthState::SignedIn), &mut helper);
        assert_eq!(status_events(&out), [(AppleState::Connected, None)]);
    }

    /// Sol (98ec8ea) finding 2: an authorize that MusicKit never settles ends at a deadline with a fresh status, and a
    /// late answer to an attempt that already ended does not end a newer one.
    #[test]
    fn a_sign_in_that_never_settles_ends_at_its_deadline() {
        let mut engine = AppleEngine::default();
        let mut helper = FakeHelper::default();
        engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
        engine.notice(ms(0), auth_status(AuthState::SignedOut), &mut helper);
        engine.sign_in(ms(1_000), &mut helper);
        let first = helper.last_id;
        engine.notice(ms(1_000), auth_status(AuthState::Authorizing), &mut helper);
        assert!(
            status_events(&engine.tick(ms(1_000) + AUTHORIZE_DEADLINE - ms(1), &mut helper))
                .is_empty()
        );
        assert_eq!(
            status_events(&engine.tick(ms(1_000) + AUTHORIZE_DEADLINE, &mut helper)),
            [(AppleState::SignedOut, Some(AppleReason::SignInFailed))]
        );
        assert!(
            status_events(&engine.tick(ms(2_000) + AUTHORIZE_DEADLINE, &mut helper)).is_empty(),
            "once"
        );
        // A late failure of that attempt changes nothing.
        let late = ms(3_000) + AUTHORIZE_DEADLINE;
        assert!(
            status_events(&engine.notice(
                late,
                auth_reply(AuthState::Failed, Some(AuthReason::Unknown), first),
                &mut helper
            ))
            .is_empty()
        );
        // A newer attempt is not ended by a late answer to the old one, only by its own.
        engine.sign_in(late, &mut helper);
        let second = helper.last_id;
        assert!(
            status_events(&engine.notice(
                late,
                auth_reply(AuthState::SignedOut, Some(AuthReason::Cancelled), first),
                &mut helper
            ))
            .is_empty()
        );
        assert_eq!(
            status_events(&engine.notice(
                late,
                auth_reply(AuthState::SignedOut, Some(AuthReason::Denied), second),
                &mut helper
            )),
            [(AppleState::SignedOut, Some(AppleReason::SignInDenied))]
        );
        // A late success is still the real state: the card shows it, without a sign-in reason.
        engine.sign_in(late, &mut helper);
        let third = helper.last_id;
        engine.tick(late + AUTHORIZE_DEADLINE, &mut helper);
        assert_eq!(
            status_events(&engine.notice(
                late + AUTHORIZE_DEADLINE,
                auth_reply(AuthState::SignedIn, None, third),
                &mut helper
            )),
            [(AppleState::Connected, None)]
        );
    }

    fn signed_out_account(out: &[EngineOut]) -> bool {
        out.contains(&EngineOut::Event(AppleEvent::Account(
            AppleAccount::SignedOut,
        )))
    }

    /// Sol (55a294c) High: attempt A times out, B signs in, then A's authorize rejects. A failed attempt is not an
    /// authorization state, so it never signs the account out (which would wipe the queue and its evidence); the card
    /// stays connected.
    #[test]
    fn a_late_failure_of_a_timed_out_sign_in_never_signs_the_account_out() {
        let mut engine = AppleEngine::default();
        let mut helper = FakeHelper::default();
        engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
        engine.notice(ms(0), auth_status(AuthState::SignedOut), &mut helper);
        engine.sign_in(ms(0), &mut helper);
        let a = helper.last_id;
        engine.tick(AUTHORIZE_DEADLINE, &mut helper);
        engine.sign_in(AUTHORIZE_DEADLINE, &mut helper);
        let b = helper.last_id;
        assert_ne!(a, b);
        let out = engine.notice(
            AUTHORIZE_DEADLINE,
            auth_reply(AuthState::SignedIn, None, b),
            &mut helper,
        );
        assert_eq!(status_events(&out), [(AppleState::Connected, None)]);
        for late in [
            auth_reply(AuthState::Failed, Some(AuthReason::Unknown), a),
            auth_with(AuthState::Failed, Some(AuthReason::Unknown)),
        ] {
            let out = engine.notice(AUTHORIZE_DEADLINE + ms(1), late, &mut helper);
            assert!(!signed_out_account(&out), "{out:?}");
            assert!(status_events(&out).is_empty(), "{out:?}");
        }
        assert!(matches!(
            engine.status_event(),
            AppleEvent::Status {
                state: AppleState::Connected,
                ..
            }
        ));
        // MusicKit's own signed out state still signs out.
        assert!(signed_out_account(&engine.notice(
            AUTHORIZE_DEADLINE + ms(2),
            auth_status(AuthState::SignedOut),
            &mut helper
        )));
    }

    /// Sol (55a294c): only the helper's answer to the authorize under way ends that attempt; a report without a reply id
    /// (MusicKit's own state change, or a stale notice) is only a state report.
    #[test]
    fn only_the_answer_to_the_authorize_under_way_ends_the_attempt() {
        let mut engine = AppleEngine::default();
        let mut helper = FakeHelper::default();
        engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
        engine.notice(ms(0), auth_status(AuthState::SignedOut), &mut helper);
        engine.sign_in(ms(0), &mut helper);
        let id = helper.last_id;
        assert!(
            status_events(&engine.notice(
                ms(1),
                auth_with(AuthState::SignedOut, Some(AuthReason::Cancelled)),
                &mut helper
            ))
            .is_empty(),
            "uncorrelated"
        );
        assert_eq!(
            status_events(&engine.notice(
                ms(2),
                auth_reply(AuthState::SignedOut, Some(AuthReason::Cancelled), id),
                &mut helper
            )),
            [(AppleState::SignedOut, Some(AppleReason::SignInCancelled))]
        );
    }

    /// Security (55a294c): a second Sign in while an attempt is under way opens no second authorize, and still answers
    /// with a fresh status so the button never stays stuck. After the deadline a new attempt may start.
    #[test]
    fn a_second_sign_in_during_an_attempt_sends_no_second_authorize() {
        let mut engine = AppleEngine::default();
        let mut helper = FakeHelper::default();
        engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
        engine.notice(ms(0), auth_status(AuthState::SignedOut), &mut helper);
        helper.take();
        engine.sign_in(ms(0), &mut helper);
        assert_eq!(helper.take(), ["other"]);
        let first = helper.last_id;
        let out = engine.sign_in(ms(10), &mut helper);
        assert!(helper.take().is_empty(), "no second authorize");
        assert_eq!(status_events(&out), [(AppleState::SignedOut, None)]);
        // The first attempt is still the one under way.
        assert_eq!(
            status_events(&engine.notice(
                ms(20),
                auth_reply(AuthState::SignedOut, Some(AuthReason::Denied), first),
                &mut helper
            )),
            [(AppleState::SignedOut, Some(AppleReason::SignInDenied))]
        );
        // Past the deadline, before the tick has ended it, a new Sign in starts a new attempt.
        engine.sign_in(ms(100), &mut helper);
        helper.take();
        engine.sign_in(ms(100) + AUTHORIZE_DEADLINE, &mut helper);
        assert_eq!(helper.take(), ["other"]);
    }

    /// S5 contract: days before the developer token runs out, `connected` and `signedOut` carry `tokenExpiring`, once the
    /// time comes and without a restart.
    #[test]
    fn the_card_warns_days_before_the_token_runs_out() {
        use crate::apple::token::EXPIRY_WARNING;
        let hour = Duration::from_secs(3600);
        let mut engine = AppleEngine::default();
        let mut helper = FakeHelper::default();
        engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
        engine.notice(ms(0), auth_status(AuthState::SignedIn), &mut helper);
        assert!(status_events(&engine.token_lifetime(ms(0), EXPIRY_WARNING + hour)).is_empty());
        assert!(status_events(&engine.tick(hour - ms(1), &mut helper)).is_empty());
        assert_eq!(
            status_events(&engine.tick(hour, &mut helper)),
            [(AppleState::Connected, Some(AppleReason::TokenExpiring))],
            "the warning arrives when the time comes"
        );
        assert!(
            status_events(&engine.tick(hour + ms(1), &mut helper)).is_empty(),
            "once"
        );
        let out = engine.notice(hour, auth_status(AuthState::SignedOut), &mut helper);
        assert_eq!(
            status_events(&out),
            [(AppleState::SignedOut, Some(AppleReason::TokenExpiring))]
        );
        // Other states keep their own reason.
        engine.notice(hour, Notice::Status(Status::Recovering), &mut helper);
        assert!(matches!(
            engine.status_event(),
            AppleEvent::Status {
                state: AppleState::Recovering,
                reason: None
            }
        ));
        // A token already inside the window warns at once.
        let mut engine = AppleEngine::default();
        engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
        engine.notice(ms(0), auth_status(AuthState::SignedIn), &mut helper);
        assert_eq!(
            status_events(&engine.token_lifetime(ms(0), EXPIRY_WARNING - hour)),
            [(AppleState::Connected, Some(AppleReason::TokenExpiring))]
        );
        // Plenty of time left: no warning.
        let mut engine = AppleEngine::default();
        engine.notice(ms(0), Notice::Status(Status::Ready), &mut helper);
        engine.notice(ms(0), auth_status(AuthState::SignedIn), &mut helper);
        engine.token_lifetime(ms(0), EXPIRY_WARNING * 4);
        engine.tick(hour, &mut helper);
        assert!(matches!(
            engine.status_event(),
            AppleEvent::Status {
                state: AppleState::Connected,
                reason: None
            }
        ));
    }
}
