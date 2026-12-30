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
//! * Upcoming Apple items are confirmed by a catalog lookup (`Accepted`, or `Rejected`), through the catalog boundary. Only a
//!   song that Apple has in another storefront but not in the listener's is `NotInStorefront`; see [`CatalogAnswer`]. A
//!   current item that the player cannot find gets the same lookup before its second try.
//! * `EngineRestarted` goes to the core only when the supervisor gives up (`Unavailable`), a restore could not resume the
//!   music (the loss is older than the resume age limit), or the user retried after a failure. A restart that restored the
//!   item is invisible to the core.

use super::token::EXPIRY_WARNING;
use banana_apple::machine::{RESUME_MAX_AGE, Status};
use banana_apple::protocol::{
    AuthReason, AuthState, AuthStatus, Command as HelperCommand, ErrorCode, Event, NowPlaying,
    Playback, Received, RestoreTarget, TokenOrigin,
};
use banana_apple::supervisor::{CommandError, Commander, DropReason, Notice};
use banana_core::ids::{EntryId, TrackIdentity};
use banana_core::player::{
    PlayerCommand, PlayerReport, PlayerWindow, UnavailableReason, WindowRev,
};
use banana_core::sound::Steps;
use banana_core::sound::{listener_level, same_level};
use banana_host::{AppleAccount, AppleEvent, FULL_GAIN};
use banana_ipc::{AppleReason, AppleState};
use std::time::Duration;

/// At most four scrub seeks a second.
pub(crate) const SEEK_SPACING: Duration = Duration::from_millis(250);
/// A reported state this soon after a transport command may still be the old one.
pub(crate) const SETTLE: Duration = Duration::from_millis(1_500);
/// After a seek, `time` reports further than [`SEEK_LANDED_MS`] from it are older than the seek, for at most this long.
pub(crate) const SEEK_SETTLE: Duration = Duration::from_secs(10);
/// A `time` report this close to the seek position shows the seek landed, as long as it is nearer to it than to where the song
/// was before. MusicKit may still tell the old time after a short seek, and taken as landed, that time stopped every later
/// report (seen with the helper's millisecond times, 25 Dec).
pub(crate) const SEEK_LANDED_MS: u32 = 2_000;
/// A seek in the first seconds after MusicKit starts playing, or while it loads or waits for sound, can leave it stuck: the
/// seek never settles, nothing plays and every later command waits behind it (25 Dec: seeks 0.4, 1.2 and 2 s after the start
/// hung). Such a seek waits until the song has played this long, at most [`SEEK_WAIT_MAX`], and then goes as much further as
/// the song played meanwhile. Loading the song again at the new place does not help: MusicKit drops a seek made before Play.
pub(crate) const SEEK_AFTER_START: Duration = Duration::from_secs(4);
pub(crate) const SEEK_WAIT_MAX: Duration = Duration::from_secs(8);
/// A seek can still hang now and then, also later in a song (25 Dec: one at 4 s into a song, one far back). The helper gives
/// up on it after 3 s; when MusicKit still waits for sound after this long, the seek is sent again to where the song should
/// be by then, at most [`SEEK_STUCK_TRIES`] times. Another seek gets it going again.
pub(crate) const SEEK_STUCK: Duration = Duration::from_millis(3_500);
pub(crate) const SEEK_STUCK_TRIES: u8 = 3;
/// A report near the target counts as landed from this long after the seek, also when it is no nearer to it than to the old
/// place: a small step back looks much like playing on.
pub(crate) const SEEK_LANDED_AFTER: Duration = Duration::from_millis(1_500);

/// The newest seek, until a report shows it landed: older reports must not move the position back.
#[derive(Clone, Copy, Debug)]
struct Settle {
    /// Where the song was before the seek, and where it goes.
    from: u32,
    to: u32,
    /// When the seek was sent, and until when older reports may come.
    at: Duration,
    until: Duration,
}

impl Settle {
    fn new(from: u32, to: u32, now: Duration) -> Self {
        Self {
            from,
            to,
            at: now,
            until: now + SEEK_SETTLE,
        }
    }

    /// Whether a report of `position_ms` at `now` comes from after the seek. While the song plays, the old place moved on by
    /// the time since the seek, and the new one by up to that: by all of it when the sound came at once, by less when it
    /// came late (a slow seek, a load in the middle of a song, a Play after a seek while paused).
    fn landed(&self, position_ms: u32, now: Duration, playing: bool) -> bool {
        let since = now.saturating_sub(self.at);
        let moved = if playing {
            u32::try_from(since.as_millis()).unwrap_or(u32::MAX)
        } else {
            0
        };
        let new = if position_ms < self.to {
            self.to - position_ms
        } else {
            position_ms.saturating_sub(self.to.saturating_add(moved))
        };
        let old = position_ms.abs_diff(self.from.saturating_add(moved));
        new <= SEEK_LANDED_MS && (self.from == self.to || new < old || since >= SEEK_LANDED_AFTER)
    }
}
/// How long after a refused pause the engine sends it again, and how often at most.
pub(crate) const PAUSE_RETRY: Duration = Duration::from_millis(500);
pub(crate) const PAUSE_RETRIES: u8 = 3;
/// At its end a song reports a pause and then, about a millisecond later, that it ended. A pause that the player reports by
/// itself counts only when no end follows it within this time.
pub(crate) const END_FOLLOWS: Duration = Duration::from_millis(250);
/// How long after a refused song load the engine sends it again. The commands ahead of it have mostly settled by then.
pub(crate) const LOAD_RETRY: Duration = Duration::from_millis(250);
/// How long after a failure of the song whose turn it is the engine loads it once more.
pub(crate) const FAILED_RETRY: Duration = Duration::from_secs(1);
/// How long the second try waits for the catalog when the player did not find the song. The song may have another id by then.
pub(crate) const CHECK_WAIT: Duration = Duration::from_secs(8);
/// How long a first or restored play may stay pending before the engine gives up and reports it paused. Long enough for a
/// cold MusicKit start, short enough that the page never shows Starting for ever.
pub(crate) const START_DEADLINE: Duration = Duration::from_secs(30);
/// Lookups of one upcoming item: the first try and at most two more after a failure, 2 s then 4 s later.
pub(crate) const LOOKUP_TRIES: u8 = 3;
pub(crate) const LOOKUP_BACKOFF: Duration = Duration::from_secs(2);
/// A sign-in that MusicKit has not settled by now ends with a fresh card status, so the button never waits for ever. Long
/// enough for an Apple ID sign-in with a second factor.
pub(crate) const AUTHORIZE_DEADLINE: Duration = Duration::from_secs(5 * 60);
/// How long a Sign in waits for the helper it started. Long enough for one slow start (45 s until it is ready, 20 s to
/// configure), short enough that Apple's window never opens long after the click.
pub(crate) const START_SIGN_IN_DEADLINE: Duration = Duration::from_secs(90);

/// How long a step of a fade waits for the player to report the one before it. The supervisor keeps an unreported command
/// for longer and takes only a few of them, so this must not be short.
pub(crate) const FADE_CONFIRM: Duration = Duration::from_secs(1);

/// When an equalizer curve that the helper did not take is sent again.
pub(crate) const EQUALIZER_RETRY: Duration = Duration::from_secs(1);

/// How long the engine waits for the player to name the song it runs into by itself, before it loads that song after all.
pub(crate) const AHEAD_WAIT: Duration = Duration::from_secs(2);
/// A position that falls by this much without a seek is the next song's, reported ahead of its name.
const AHEAD_JUMP_MS: u32 = 5_000;

/// The song the player was given to follow the current one.
#[derive(Debug)]
struct Ahead {
    entry: EntryId,
    id: String,
    /// The player has it in its queue, right behind the current one.
    ready: bool,
}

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

/// The catalog check of a current item that the player did not find.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Check {
    Asked,
    Answered(CatalogAnswer),
}

/// When a song the helper never got is sent again.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Reload {
    At(Duration),
    /// The helper is starting or restarting: once it is ready.
    WhenReady,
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
    /// See [`Commander::rest_after`].
    fn rest_after(&mut self, idle: Option<Duration>);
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
    fn rest_after(&mut self, idle: Option<Duration>) {
        Commander::rest_after(self, idle);
    }
}

/// What the worker does with the engine's results.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum EngineOut {
    /// For the router.
    Event(AppleEvent),
    /// Check that these Apple items are playable here: upcoming ones, or the current one after the player did not find it.
    /// Answer with [`AppleEngine::confirmed`].
    Lookup {
        rev: WindowRev,
        items: Vec<(EntryId, String)>,
    },
    /// A log line: names only, never helper text or payloads.
    Log(&'static str),
    /// A log line about a failed song: MusicKit's reason from [`failure_code`], whether the song had played, and whether it
    /// is loaded once more.
    Failure {
        code: String,
        played: bool,
        again: bool,
    },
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
    /// After it started, MusicKit waits for sound (loading, waiting, stalled or seeking) and `Held` was reported.
    held: bool,
    ended: bool,
    /// Started again after its end, and not reported Playing since: an end reported now is still the old one.
    replaying: bool,
    /// It failed, so the helper has nothing to play until it is loaded again. Reports until then are not about it.
    needs_load: bool,
    /// The one load after a failure that the engine does by itself was used.
    retried: bool,
    check: Option<Check>,
    position_ms: u32,
}

#[derive(Debug, Default)]
pub(crate) struct AppleEngine {
    current: Option<Current>,
    /// The song the player runs into by itself at the end of the current one.
    ahead: Option<Ahead>,
    /// The player got such a song since the last load. It may still run into one that was taken back a moment ago.
    ahead_given: bool,
    /// The player ran into this song. The core hears that the one before ended, and its next window names this one.
    moved_on: Option<(EntryId, String)>,
    /// When the player last failed to get such a song ready.
    ahead_failed: Option<Duration>,
    /// Such a failure may have been the playing song's after all: when to look, where that song was, and what was said.
    ahead_doubt: Option<(Duration, u32, String)>,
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
    /// The level of the listener's volume, on the curve every player shares; zero when muted.
    volume: Option<f64>,
    /// How much of it the player gets during a fade. `None` is all of it.
    gain: Option<f64>,
    /// When the last step of a fade went out, and whether a newer one waits for the player to report it.
    fade_sent: Option<Duration>,
    fade_waits: bool,
    /// The equalizer curve in half decibels, the command that carried it, and when it goes out again after a refusal.
    equalizer: Steps,
    equalizer_id: Option<u32>,
    equalizer_retry_at: Option<Duration>,
    /// From when the current play intent has been waiting for its matching Playing report, for the start deadline.
    pending_since: Option<Duration>,
    last_transport: Option<Duration>,
    /// W15 scrub coalescing: when the last seek went out and the latest one still waiting.
    last_seek: Option<Duration>,
    pending_seek: Option<u32>,
    /// When MusicKit last began to play after loading or waiting for sound.
    fresh_play_at: Option<Duration>,
    /// MusicKit said Seeking since it last played: the wait for sound that follows belongs to that seek.
    seek_under_way: bool,
    /// Seeks sent again for the newest one because MusicKit kept waiting after it.
    stuck_tries: u8,
    /// The item and time of the newest seek sent: only that one is sent again.
    seek_sent: Option<(EntryId, Duration)>,
    /// While a seek waits for [`SEEK_AFTER_START`]: since when the first one waits, for [`SEEK_WAIT_MAX`], and when the newest
    /// was asked for, for how far the song went on since.
    seek_wait_since: Option<(Duration, Duration)>,
    /// The newest seek (from, to, until when): older `time` reports must not move the position back.
    seek_settle: Option<Settle>,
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
    /// The ids of the commands that loaded the current item, and when it is loaded again after one of them was refused.
    load_ids: Vec<u32>,
    reload: Option<Reload>,
    /// A refused pause is sent again at this time; and how many times it was sent again since the user paused.
    pause_retry_at: Option<Duration>,
    pause_retries: u8,
    /// When a pause that the player reported by itself counts, see [`END_FOLLOWS`].
    own_pause_at: Option<Duration>,
    /// From when the card warns that the developer token runs out soon, and whether it does now.
    token_warn_at: Option<Duration>,
    token_expiring: bool,
    /// The helper is configured with the backup token server's token. MusicKit files a sign-in under the token's issuer, so
    /// "signed out" then says nothing about the listener's usual sign-in.
    backup_token: bool,
    /// The player's last "signed out" answered the listener's own Sign out, so on any token nobody is signed in. Until the
    /// next sign-in.
    signed_out_asked: bool,
    /// Apple refused the sign-in that the helper still reports, so the card offers Sign in. Until the next sign-in.
    sign_in_refused: bool,
    /// The id of the authorize command of a sign-in attempt that has not ended yet, and its deadline.
    signing_in: Option<(u32, Duration)>,
    /// A sign out the helper has not answered yet.
    signing_out: sign_out::SignOut,
    /// The helper was started for a Sign in, which goes out once the helper says that nobody is signed in, but not after
    /// this deadline.
    sign_in_waits: Option<Duration>,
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

/// What the catalog said about one upcoming song.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CatalogAnswer {
    Playable,
    /// Apple lists the song but gives it no playback: withdrawn or not out yet, for example. That is not about the region.
    NotPlayable,
    /// Apple has the song in another storefront, but not in the listener's.
    Missing,
    /// Apple's catalog does not have the song under this id any more.
    Gone,
    /// The answer holds something Banana could not read or did not ask for, which may be this song. The player finds out.
    Unclear,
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
    } else if has(&["storefront"]) {
        UnavailableReason::NotInStorefront
    } else {
        UnavailableReason::Unknown
    }
}

/// MusicKit says that Apple does not have the song under this id, so the catalog may know another one.
fn not_found(message: &str) -> bool {
    matches!(
        failure_code(message),
        "NOT_FOUND" | "CONTENT_UNAVAILABLE" | "CONTENT_EQUIVALENT"
    )
}

/// The words of the player page's own closed list (`safeMessage`), for a failure MusicKit gave no reason code.
const FAILURE_WORDS: [&str; 19] = [
    "subscription",
    "authorization",
    "restricted",
    "network",
    "storefront",
    "AbortError",
    "NotAllowedError",
    "NotSupportedError",
    "SecurityError",
    "InvalidStateError",
    "TypeError",
    "MediaError",
    "MKError",
    "NetworkError",
    "OperationError",
    "QuotaExceededError",
    "NotReadableError",
    "EncodingError",
    "UnknownError",
];

/// The short code of a `playback-failed` for the log: MusicKit's reason code or a word of the closed list, else `none`.
/// Nothing else of the message gets through, and a code with more than three digits could be an id, so it does not either.
pub(crate) fn failure_code(message: &str) -> &str {
    let word = message.split([':', ' ']).next().unwrap_or("");
    let is_code = (2..=48).contains(&word.len())
        && word.starts_with(|c: char| c.is_ascii_uppercase())
        && word
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        && word.bytes().filter(u8::is_ascii_digit).count() <= 3;
    if is_code || FAILURE_WORDS.contains(&word) {
        word
    } else {
        "none"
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
                self.own_pause_at = None;
                if !was_playing {
                    // A Playing report from before this play intent belongs to the pause and must not confirm this start.
                    self.reported = None;
                }
                if let Some(current) = &self.current
                    && !current.started
                {
                    self.pending_since = Some(now);
                }
                if self.needs_load() {
                    // The helper has no song to play. One that waits for its second try plays then.
                    if self.reload.is_none() {
                        self.send_load(now, helper, &mut out);
                    }
                } else if self.current.is_some() && !self.settled_as(now, Playback::Playing) {
                    self.transport(now, &HelperCommand::Play, helper, &mut out);
                }
            }
            PlayerCommand::Pause => {
                let was_playing = self.want_playing;
                self.want_playing = false;
                self.pause_retries = 0;
                self.own_pause_at = None;
                self.pending_since = None;
                if self.needs_load() {
                    self.reload = None;
                }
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
            PlayerCommand::Seek { position_ms } if self.needs_load() => {
                // The next load starts there.
                let mut again = false;
                if let Some(current) = &mut self.current {
                    current.position_ms = position_ms;
                    again = std::mem::take(&mut current.ended);
                }
                if again && self.want_playing {
                    // The player ran into the next song, and the listener went back into this one before the queue moved on.
                    self.send_load(now, helper, &mut out);
                } else {
                    self.feed_target(helper);
                }
            }
            PlayerCommand::Seek { position_ms } => {
                if let Some(current) = &mut self.current {
                    let from = std::mem::replace(&mut current.position_ms, position_ms);
                    self.stuck_tries = 0;
                    let again = std::mem::take(&mut current.ended);
                    current.replaying |= again;
                    self.seek_settle = Some(Settle::new(from, position_ms, now));
                    if again {
                        // The end moved the restore target on to the next item, but it is this one that plays.
                        self.feed_target(helper);
                    }
                    let ready = self.seek_ready(now);
                    if !ready {
                        let first = self.seek_wait_since.map_or(now, |(first, _)| first);
                        self.seek_wait_since = Some((first, now));
                    }
                    if !ready
                        || self
                            .last_seek
                            .is_some_and(|at| now.saturating_sub(at) < SEEK_SPACING)
                    {
                        self.pending_seek = Some(position_ms);
                    } else {
                        // This one is the latest: an older one still waiting must not follow it.
                        self.pending_seek = None;
                        self.seek_wait_since = None;
                        self.send_seek(now, position_ms, helper, &mut out);
                    }
                }
            }
            PlayerCommand::SetVolume { percent, muted } => {
                self.volume = Some(f64::from(listener_level(percent, muted)));
                self.send_volume(now, helper);
            }
            PlayerCommand::ResetSession => self.stop(now, helper, &mut out),
        }
        out
    }

    /// Whether MusicKit can take a seek now without getting stuck: not while it loads or waits for sound, nor in the first
    /// [`SEEK_AFTER_START`] after it began to play from there. Paused, or playing for a while, it can.
    fn seek_ready(&self, now: Duration) -> bool {
        match self.reported {
            Some(Playback::Loading | Playback::Waiting | Playback::Stalled) => false,
            Some(Playback::Playing) => self
                .fresh_play_at
                .is_none_or(|at| now.saturating_sub(at) >= SEEK_AFTER_START),
            _ => true,
        }
    }

    /// How long MusicKit played while a seek waited: the song went on that much, so the seek goes that much further.
    fn played_while_waiting(&self, now: Duration) -> u32 {
        let (Some((_, since)), Some(Playback::Playing)) = (self.seek_wait_since, self.reported)
        else {
            return 0;
        };
        let from = self.fresh_play_at.map_or(since, |at| at.max(since));
        u32::try_from(now.saturating_sub(from).as_millis()).unwrap_or(u32::MAX)
    }

    fn needs_load(&self) -> bool {
        self.current
            .as_ref()
            .is_some_and(|current| current.needs_load)
    }

    /// The Apple item the engine plays now: its entry and catalog id.
    pub(crate) fn current_item(&self) -> Option<(EntryId, &str)> {
        self.current
            .as_ref()
            .map(|current| (current.entry, current.id.as_str()))
    }

    /// Whether an Apple song is current or among the next two, or a sign-in or sign-out is under way.
    pub(crate) fn in_use(&self, now: Duration) -> bool {
        self.current.is_some()
            || self.next.iter().any(Option::is_some)
            || self.moved_on.is_some()
            || self.signing_in.is_some()
            || self.sign_in_waits.is_some()
            || self.holds_sign_in(now)
            || self.owes_sign_out()
    }

    /// The time passed: sends the last scrub seek once the spacing allows it.
    pub(crate) fn tick(&mut self, now: Duration, helper: &mut impl HelperPort) -> Vec<EngineOut> {
        let mut out = Vec::new();
        if let Some(position_ms) = self.pending_seek
            && self
                .last_seek
                .is_none_or(|at| now.saturating_sub(at) >= SEEK_SPACING)
            && (self.seek_ready(now)
                || self
                    .seek_wait_since
                    .is_some_and(|(first, _)| now.saturating_sub(first) >= SEEK_WAIT_MAX))
        {
            self.pending_seek = None;
            let played = self.played_while_waiting(now);
            let position_ms = position_ms.saturating_add(played);
            if let Some(current) = &mut self.current {
                // Reports from before it are told apart from the ones after it from now on, by where the song was before it.
                // The song played on while the seek waited, so the old place moved on as much as the new one.
                let from = self.seek_settle.map_or(current.position_ms, |settle| {
                    settle.from.saturating_add(played)
                });
                current.position_ms = position_ms;
                self.seek_settle = Some(Settle::new(from, position_ms, now));
            }
            self.send_seek(now, position_ms, helper, &mut out);
        }
        self.unstick_seek(now, helper, &mut out);
        self.send_fade_step(now, helper);
        if self.equalizer_retry_at.is_some_and(|at| now >= at) {
            self.send_equalizer(now, helper);
        }
        self.send_lookups(now, &mut out);
        self.retry_sign_out(now, helper, &mut out);
        self.settle_check(helper, &mut out);
        if matches!(self.reload, Some(Reload::At(at)) if now >= at) {
            self.send_load(now, helper, &mut out);
        }
        self.settle_ahead_doubt(now, helper, &mut out);
        if self.own_pause_at.is_some_and(|at| now >= at) {
            self.own_pause_at = None;
            let playing_on = self
                .current
                .as_ref()
                .is_some_and(|current| current.started && !current.needs_load);
            if self.reported == Some(Playback::Paused) && playing_on {
                self.paused(helper, &mut out);
            }
        }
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
            self.reload = None;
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
        self.end_late_sign_in(now, &mut out);
        // A sign-in that MusicKit never settled ends here; a late answer to it is only a state report.
        let held_expired = self.held_sign_in_expired(now);
        if held_expired || self.signing_in.is_some_and(|(_, deadline)| now >= deadline) {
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
        if self.signing_in.is_some_and(|(_, deadline)| now < deadline) || self.holds_sign_in(now) {
            out.push(EngineOut::Log("apple sign in already under way"));
            out.push(EngineOut::Event(self.status_event()));
            return out;
        }
        if !self.hold_sign_in(now, helper, &mut out) {
            self.send_authorize(now, helper, &mut out);
        }
        out
    }

    /// The helper starts because the listener pressed Sign in.
    pub(crate) fn sign_in_when_ready(&mut self, now: Duration) {
        self.sign_in_waits = Some(now + START_SIGN_IN_DEADLINE);
    }

    /// Drops a Sign in that waited too long for the helper. The card then offers Sign in again once the helper is ready.
    fn end_late_sign_in(&mut self, now: Duration, out: &mut Vec<EngineOut>) {
        if self.sign_in_waits.is_some_and(|deadline| now >= deadline) {
            self.sign_in_waits = None;
            out.push(EngineOut::Log(
                "apple sign in waited too long for the player",
            ));
            out.push(EngineOut::Event(self.status_event()));
        }
    }

    /// The helper's word on the account, once it gave one.
    /// Not told is an unasked "signed out" on the backup token, or a sign-in Apple refused: it may well be there next time.
    pub(crate) fn signed_in(&self) -> Option<bool> {
        self.signed_in.filter(|&signed_in| {
            signed_in || self.signed_out_asked || !(self.backup_token || self.sign_in_refused)
        })
    }

    /// Apple refuses the sign-in and keeps doing so. This is no sign-out: the account's songs are set aside, nothing is
    /// remembered for the next start, and the card offers Sign in.
    pub(crate) fn sign_in_refused(&mut self) -> Vec<EngineOut> {
        if self.signed_in != Some(true) {
            return Vec::new();
        }
        self.signed_in = Some(false);
        self.sign_in_refused = true;
        vec![
            EngineOut::Log("apple sign in: refused by Apple"),
            EngineOut::Event(AppleEvent::Account(AppleAccount::Expired)),
            EngineOut::Event(self.status_event()),
        ]
    }

    fn send_waiting_sign_in(
        &mut self,
        now: Duration,
        helper: &mut impl HelperPort,
        out: &mut Vec<EngineOut>,
    ) {
        if self.sign_in_waits.is_none()
            || self.owes_sign_out()
            || self.status != Some(Status::Ready)
        {
            return;
        }
        let Some(signed_in) = self.signed_in else {
            return;
        };
        self.sign_in_waits = None;
        // A sign-in kept from an earlier run needs no window.
        if !signed_in {
            self.send_authorize(now, helper, out);
            if self.signing_in.is_some() {
                out.push(EngineOut::Event(AppleEvent::SigningIn));
            }
        }
    }

    fn send_authorize(
        &mut self,
        now: Duration,
        helper: &mut impl HelperPort,
        out: &mut Vec<EngineOut>,
    ) {
        match helper.send(&HelperCommand::Authorize) {
            Ok(id) => self.signing_in = Some((id, now + AUTHORIZE_DEADLINE)),
            Err(_) => {
                self.signing_in = None;
                out.push(EngineOut::Log("apple command not sent: supervisor stopped"));
                out.push(EngineOut::Event(self.status_event()));
            }
        }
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

    /// The helper uses the web player's token, which it renews by itself: no expiry to warn about.
    fn web_token(&mut self, out: &mut Vec<EngineOut>) {
        self.token_warn_at = None;
        if std::mem::replace(&mut self.token_expiring, false) {
            self.push_card_status(out);
        }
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
        if matches!(self.status, Some(Status::Ready | Status::Resting)) && self.signed_in.is_some()
        {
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
    /// [`LOOKUP_TRIES`] times in all. A try that met a restarting helper does not count: Apple was never asked.
    pub(crate) fn lookup_failed(&mut self, now: Duration, entries: &[EntryId]) {
        let restarting = self.status == Some(Status::Recovering);
        if let Some(current) = &mut self.current
            && current.check.is_some()
            && entries.contains(&current.entry)
        {
            current.check = Some(Check::Answered(CatalogAnswer::Unclear));
        }
        for (entry, state) in &mut self.lookups {
            if let Lookup::Pending { tries } = *state
                && entries.contains(entry)
            {
                *state = if restarting {
                    Lookup::Failed {
                        tries: tries.saturating_sub(1),
                        retry_at: now + LOOKUP_BACKOFF,
                    }
                } else if tries >= LOOKUP_TRIES {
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
        answer: CatalogAnswer,
    ) -> Vec<EngineOut> {
        if let Some(current) = &mut self.current
            && current.check.is_some()
            && current.entry == entry
        {
            current.check = Some(Check::Answered(answer));
            return Vec::new();
        }
        let upcoming = self.next.iter().flatten().any(|(next, _)| *next == entry);
        if !upcoming {
            return Vec::new();
        }
        for (known, state) in &mut self.lookups {
            if *known == entry {
                *state = Lookup::Done;
            }
        }
        let rejected = |reason| PlayerReport::Rejected { rev, entry, reason };
        let (report, line) = match answer {
            CatalogAnswer::Playable => (Some(PlayerReport::Accepted { rev, entry }), None),
            CatalogAnswer::Missing => (
                Some(rejected(UnavailableReason::NotInStorefront)),
                Some("apple lookup: upcoming song not in this storefront"),
            ),
            CatalogAnswer::Gone => (
                Some(rejected(UnavailableReason::Unknown)),
                Some("apple lookup: upcoming song not in the catalog any more"),
            ),
            CatalogAnswer::NotPlayable => (
                Some(rejected(UnavailableReason::Unknown)),
                Some("apple lookup: upcoming song listed without playback"),
            ),
            CatalogAnswer::Unclear => (
                None,
                Some("apple lookup: no clear answer for an upcoming song"),
            ),
        };
        line.map(EngineOut::Log)
            .into_iter()
            .chain(report.map(|report| EngineOut::Event(AppleEvent::Report(report))))
            .collect()
    }

    /// The catalog answered about the current song that the player did not find: it is loaded once more, or it has failed.
    /// A song with another id does not get here, because its new id came with a new window.
    fn settle_check(&mut self, helper: &mut impl HelperPort, out: &mut Vec<EngineOut>) {
        let Some(current) = &mut self.current else {
            return;
        };
        let Some(Check::Answered(answer)) = current.check else {
            return;
        };
        current.check = None;
        let entry = current.entry;
        let reason = match answer {
            CatalogAnswer::Playable | CatalogAnswer::Unclear => {
                // The usual wait after a failure still counts. Without a second try the listener has paused it meanwhile, and
                // Play loads it.
                if let Some(Reload::At(at)) = &mut self.reload {
                    *at -= CHECK_WAIT - FAILED_RETRY;
                }
                return;
            }
            CatalogAnswer::Missing => UnavailableReason::NotInStorefront,
            CatalogAnswer::NotPlayable | CatalogAnswer::Gone => UnavailableReason::Unknown,
        };
        self.reload = None;
        self.want_playing = false;
        self.pending_since = None;
        self.feed_target(helper);
        out.push(EngineOut::Event(AppleEvent::Report(PlayerReport::Failed {
            entry,
            reason,
        })));
    }

    /// A notice from the supervisor that is not a catalog reply.
    pub(crate) fn notice(
        &mut self,
        now: Duration,
        notice: Notice,
        helper: &mut impl HelperPort,
    ) -> Vec<EngineOut> {
        let mut out = Vec::new();
        // Before the notice: the one that makes the helper ready may arrive ahead of the next tick.
        self.end_late_sign_in(now, &mut out);
        match notice {
            Notice::Status(status) => {
                if status == Status::Ready && self.owes_sign_out() {
                    // The card must not offer the account that is about to be signed out, and nothing is loaded for it first.
                    self.signed_in = Some(false);
                    self.send_sign_out(helper, &mut out);
                }
                self.on_status(now, status, helper, &mut out);
                self.send_waiting_sign_in(now, helper, &mut out);
            }
            // The authorize never reached the helper: the attempt ends here.
            Notice::Dropped { id, .. } if self.signing_in_id() == Some(id) => {
                self.signing_in = None;
                out.push(EngineOut::Log("apple sign in dropped"));
                out.push(self.sign_in_ended(None));
            }
            Notice::Dropped { id, reason } if self.sign_out_dropped(now, id, reason) => {}
            Notice::Dropped { id, .. } if self.equalizer_id == Some(id) => {
                self.equalizer_retry_at = Some(now + EQUALIZER_RETRY);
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
            }) => {
                self.on_auth(&auth, reply_to, &mut out);
                self.send_held_sign_in(now, helper, &mut out);
                self.send_waiting_sign_in(now, helper, &mut out);
            }
            Notice::Event(Received {
                event: Event::Error(error),
                reply_to,
            }) if error.code == ErrorCode::PlaybackFailed => {
                self.on_failed(now, &error.message, reply_to, helper, &mut out);
            }
            Notice::Event(received) => self.on_event(now, received.event, helper, &mut out),
            Notice::RestartSoon => {}
        }
        out
    }

    /// A transport command the helper never got. A song that was never loaded is loaded again, since the helper still has the
    /// one before it. Of anything else the page hears calmly; a refused play shows the item paused, since nothing plays; a
    /// refused pause is sent again a few times while the helper runs, so the music does stop.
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
        if self.load_ids.contains(&id) && self.current.as_ref().is_some_and(|c| !c.accepted) {
            self.reload = Some(if reason == DropReason::NotReady {
                Reload::WhenReady
            } else {
                Reload::At(now + LOAD_RETRY)
            });
            return;
        }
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

    /// Sends a command to the helper and remembers transport commands by id, which it returns.
    fn send_command(
        &mut self,
        command: &HelperCommand,
        helper: &mut impl HelperPort,
        out: &mut Vec<EngineOut>,
    ) -> Option<u32> {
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
                Some(id)
            }
            Err(_) => {
                out.push(EngineOut::Log("apple command not sent: supervisor stopped"));
                None
            }
        }
    }

    fn load(
        &mut self,
        now: Duration,
        window: PlayerWindow,
        helper: &mut impl HelperPort,
        out: &mut Vec<EngineOut>,
    ) {
        let next = window
            .next
            .clone()
            .map(|slot| slot.and_then(|slot| catalog_id(&slot).map(|id| (slot.entry, id))));
        let before = std::mem::replace(&mut self.next, next);
        self.next_rev = Some(window.rev);
        // Remember lookups only for what is still coming up, so this stays at two entries.
        // An item that got another id is checked again.
        let next = self.next.clone();
        self.lookups.retain(|(entry, _)| {
            let still = |item: &&(EntryId, String)| item.0 == *entry;
            let now = next.iter().flatten().find(still);
            now.is_some() && now == before.iter().flatten().find(still)
        });
        self.send_lookups(now, out);
        let Some(slot) = window.current.clone() else {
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
            && current.id == id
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
        if self.adopt(now, &window, slot.entry, &id, helper, out) {
            return;
        }
        self.want_playing = window.playing;
        self.pending_seek = None;
        self.seek_wait_since = None;
        self.current = Some(Current {
            entry: slot.entry,
            id,
            rev: window.rev,
            accepted: false,
            started: false,
            held: false,
            ended: false,
            replaying: false,
            needs_load: false,
            retried: false,
            check: None,
            position_ms: window.position_ms,
        });
        self.pending_since = window.playing.then_some(now);
        self.send_load(now, helper, out);
    }

    /// The Apple song that follows the current one by itself, for the player to load early. `None` takes it back.
    pub(crate) fn prepare_next(
        &mut self,
        next: Option<(EntryId, String)>,
        helper: &mut impl HelperPort,
    ) {
        // MusicKit cannot tell the same song twice in a row apart, and nor could the reports.
        let next = next.filter(|(_, id)| {
            self.current.as_ref().is_some_and(|current| {
                current.accepted && !current.needs_load && !current.ended && current.id != *id
            })
        });
        if next.is_none() && !self.ahead_given {
            return;
        }
        let id = next.as_ref().map(|(_, id)| id.clone());
        let sent = helper.send(&HelperCommand::PrepareNext { id }).is_ok();
        self.ahead_given |= next.is_some();
        self.ahead = next.filter(|_| sent).map(|(entry, id)| Ahead {
            entry,
            id,
            ready: false,
        });
    }

    fn forget_ahead(&mut self) {
        self.ahead = None;
        self.ahead_given = false;
        self.ahead_doubt = None;
        self.moved_on = None;
    }

    /// The player plays another song than the current one: it ran into the one behind it. That is the end of the current one.
    /// Only the song the queue still wants next may play on. The core decides, and [`Self::adopt`] takes the song over.
    fn ran_into(
        &mut self,
        now: Duration,
        id: &str,
        helper: &mut impl HelperPort,
        out: &mut Vec<EngineOut>,
    ) {
        let ahead = self.ahead.take();
        self.forget_ahead();
        let Some(current) = &mut self.current else {
            return;
        };
        let (entry, known) = (current.entry, current.ended);
        // The player no longer has it, so to play it again it has to be loaded.
        current.needs_load = true;
        current.started = false;
        self.pending_since = None;
        self.pending_seek = None;
        self.seek_wait_since = None;
        self.seek_settle = None;
        self.seek_sent = None;
        self.stuck_tries = 0;
        let ended = known || self.want_playing;
        current.ended = ended;
        match ahead.filter(|ahead| ended && ahead.id == id) {
            Some(ahead) => self.moved_on = Some((ahead.entry, ahead.id)),
            None => {
                out.push(EngineOut::Log(
                    "apple early song: not the next one any more, stopped",
                ));
                self.transport(now, &HelperCommand::Pause, helper, out);
            }
        }
        if ended && !known {
            out.push(EngineOut::Event(AppleEvent::Report(PlayerReport::Ended {
                entry,
            })));
            self.advance_target(helper);
        }
    }

    /// The window names the song that the player ran into by itself, or is about to: nothing is loaded again.
    fn adopt(
        &mut self,
        now: Duration,
        window: &PlayerWindow,
        entry: EntryId,
        id: &str,
        helper: &mut impl HelperPort,
        out: &mut Vec<EngineOut>,
    ) -> bool {
        let ended = self.current.as_ref().is_some_and(|current| current.ended);
        let arrived = self
            .moved_on
            .take()
            .is_some_and(|(at, song)| at == entry && song == id);
        let coming = self
            .ahead
            .take()
            .is_some_and(|ahead| ahead.ready && ahead.entry == entry && ahead.id == id);
        self.forget_ahead();
        if !(ended && window.position_ms == 0 && (arrived || coming)) {
            return false;
        }
        let was_playing = std::mem::replace(&mut self.want_playing, window.playing);
        self.pending_seek = None;
        self.seek_wait_since = None;
        self.seek_settle = None;
        self.seek_sent = None;
        self.stuck_tries = 0;
        self.load_ids.clear();
        self.current = Some(Current {
            entry,
            id: id.to_owned(),
            rev: window.rev,
            accepted: false,
            started: false,
            held: false,
            ended: false,
            replaying: false,
            needs_load: false,
            retried: false,
            check: None,
            position_ms: 0,
        });
        self.pending_since = window.playing.then_some(now);
        // Until the player names the song and says that it plays.
        self.reload = Some(Reload::At(now + AHEAD_WAIT));
        self.feed_target(helper);
        if window.playing != was_playing {
            let command = if window.playing {
                HelperCommand::Play
            } else {
                HelperCommand::Pause
            };
            self.transport(now, &command, helper, out);
        }
        if arrived {
            self.accept(out);
        }
        true
    }

    /// The player named the current song.
    fn accept(&mut self, out: &mut Vec<EngineOut>) {
        let Some(current) = &mut self.current else {
            return;
        };
        if !std::mem::replace(&mut current.accepted, true) {
            out.push(EngineOut::Event(AppleEvent::Report(
                PlayerReport::Accepted {
                    rev: current.rev,
                    entry: current.entry,
                },
            )));
        }
        if !self.want_playing {
            self.reload = None;
        }
        // Playing may have arrived before NowPlaying named the track: confirm the start now.
        self.mark_started(out);
    }

    /// Sends the current item to the helper, at its position and with the play state the core wants now.
    fn send_load(&mut self, now: Duration, helper: &mut impl HelperPort, out: &mut Vec<EngineOut>) {
        self.reload = None;
        self.forget_ahead();
        // A refusal of the load before this one says nothing any more.
        let old = std::mem::take(&mut self.load_ids);
        self.sent.retain(|(id, _)| !old.contains(id));
        let Some(current) = &mut self.current else {
            return;
        };
        current.accepted = false;
        current.needs_load = false;
        current.ended = false;
        current.check = None;
        self.seek_settle =
            (current.position_ms > 0).then(|| Settle::new(0, current.position_ms, now));
        self.seek_sent = None;
        self.stuck_tries = 0;
        let mut commands = vec![HelperCommand::SetQueue {
            ids: vec![current.id.clone()],
            start_index: None,
        }];
        if current.position_ms > 0 {
            commands.push(HelperCommand::Seek {
                seconds: seconds(current.position_ms),
            });
        }
        if self.want_playing {
            commands.push(HelperCommand::Play);
        }
        // The target first: a restart from here on restores this item, never the supervisor's mirror.
        self.feed_target(helper);
        for command in &commands {
            let id = self.send_command(command, helper, out);
            self.load_ids.extend(id);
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
        self.seek_wait_since = None;
        self.seek_sent = None;
        self.stuck_tries = 0;
        // Like Pause: a pending play held behind volume must be cancelled explicitly even if the helper's last report is
        // a settled Paused.
        if self.current.is_some() && (was_playing || !self.settled_as(now, Playback::Paused)) {
            self.transport(now, &HelperCommand::Pause, helper, out);
        }
        self.feed_target(helper);
        self.current = None;
        self.reload = None;
        self.forget_ahead();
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

    /// Sends the newest seek again, to where the song should be by now, when MusicKit still waits [`SEEK_STUCK`] after it.
    fn unstick_seek(
        &mut self,
        now: Duration,
        helper: &mut impl HelperPort,
        out: &mut Vec<EngineOut>,
    ) {
        // Only for a seek that was not seen landing: waiting later on is buffering, which a seek would not help.
        if !self.want_playing
            || self.pending_seek.is_some()
            || self.seek_settle.is_none()
            || self.stuck_tries >= SEEK_STUCK_TRIES
        {
            return;
        }
        let Some(current) = self.current.as_mut().filter(|current| {
            current.held && current.started && !current.needs_load && !current.ended
        }) else {
            return;
        };
        // Only a seek sent for this item; a load since then has its own start.
        let Some(at) = self
            .seek_sent
            .filter(|(entry, at)| *entry == current.entry && now.saturating_sub(*at) >= SEEK_STUCK)
            .map(|(_, at)| at)
        else {
            return;
        };
        let waited = u32::try_from(now.saturating_sub(at).as_millis()).unwrap_or(u32::MAX);
        let from = current.position_ms;
        let position_ms = from.saturating_add(waited);
        current.position_ms = position_ms;
        let before = self.seek_settle.map_or(from, |settle| settle.from);
        self.seek_settle = Some(Settle::new(before, position_ms, now));
        self.stuck_tries += 1;
        out.push(EngineOut::Log(
            "apple seek sent again: the player kept waiting",
        ));
        self.send_seek(now, position_ms, helper, out);
    }

    fn send_seek(
        &mut self,
        now: Duration,
        position_ms: u32,
        helper: &mut impl HelperPort,
        out: &mut Vec<EngineOut>,
    ) {
        self.last_seek = Some(now);
        self.seek_wait_since = None;
        self.seek_sent = self.current.as_ref().map(|current| (current.entry, now));
        self.transport(
            now,
            &HelperCommand::Seek {
                seconds: seconds(position_ms),
            },
            helper,
            out,
        );
    }

    /// The player gets this much of the listener's volume, in thousandths. Steps of a fade wait for each other, so they never
    /// fill the helper's queue; the two ends go out at once.
    pub(crate) fn set_gain(&mut self, now: Duration, gain: u16, helper: &mut impl HelperPort) {
        self.gain = (gain < FULL_GAIN).then(|| f64::from(gain) / f64::from(FULL_GAIN));
        if gain == 0 || gain >= FULL_GAIN {
            self.send_volume(now, helper);
        } else {
            self.fade_waits = true;
            self.send_fade_step(now, helper);
        }
    }

    /// Sends the newest step of a fade once the player reported the one before it, or did not for a while.
    fn send_fade_step(&mut self, now: Duration, helper: &mut impl HelperPort) {
        let settled = self
            .requested_volume
            .is_none_or(|level| self.reported_volume.is_some_and(|at| same_level(at, level)));
        let waited = self
            .fade_sent
            .is_none_or(|at| now.saturating_sub(at) >= FADE_CONFIRM);
        if self.fade_waits && (settled || waited) {
            self.fade_sent = Some(now);
            self.send_volume(now, helper);
        }
    }

    /// Sends the level the player should be at, when it is not the newest one it was sent. Only when nothing was sent yet
    /// does the page's own report count: a quick 80% then 25% after a 25% report therefore sends both.
    fn send_volume(&mut self, now: Duration, helper: &mut impl HelperPort) {
        self.fade_waits = false;
        let level = self.volume.unwrap_or(1.0) * self.gain.unwrap_or(1.0);
        let same = self
            .requested_volume
            .or(self.reported_volume)
            .is_some_and(|known| same_level(known, level));
        if !same && helper.send(&HelperCommand::Volume { level }).is_ok() {
            self.requested_volume = Some(level);
            self.fade_sent = Some(now);
        }
    }

    /// A new equalizer curve, in half decibels. The page keeps it for every song until the next one.
    pub(crate) fn set_equalizer(
        &mut self,
        now: Duration,
        steps: Steps,
        helper: &mut impl HelperPort,
    ) {
        self.equalizer = steps;
        // A page that is not there yet gets it when it is ready.
        if self.status == Some(Status::Ready) {
            self.send_equalizer(now, helper);
        }
    }

    fn send_equalizer(&mut self, now: Duration, helper: &mut impl HelperPort) {
        let bands = self.equalizer.map(|step| f64::from(step) / 2.0);
        self.equalizer_id = helper.send(&HelperCommand::Equalizer { bands }).ok();
        self.equalizer_retry_at = self.equalizer_id.is_none().then(|| now + EQUALIZER_RETRY);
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

    fn on_status(
        &mut self,
        now: Duration,
        status: Status,
        helper: &mut impl HelperPort,
        out: &mut Vec<EngineOut>,
    ) {
        let previous = self.status.replace(status);
        if previous != Some(status) {
            // Any helper page or process starts at MusicKit's own volume and needs a fresh start confirmation; never let
            // the previous page's report suppress the first write or Started on the new one.
            self.reported_volume = None;
            self.requested_volume = None;
            self.equalizer_id = None;
            self.equalizer_retry_at = None;
            self.pending_since = None;
            self.forget_ahead();
            if let Some(current) = &mut self.current {
                current.started = false;
            }
        }
        // A sign-in attempt does not outlive the helper; the status below is its fresh end. One sent to a resting helper waits
        // for it.
        if !matches!(status, Status::Ready | Status::Resting) {
            self.signing_in = None;
            self.end_held_sign_in();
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
                // A new page starts flat.
                if previous != Some(Status::Ready) && self.equalizer != Steps::default() {
                    self.send_equalizer(now, helper);
                }
                // The supervisor's restore brings the song back, but plays only what played before the loss.
                if self.reload.is_some() {
                    self.send_load(now, helper, out);
                }
            }
            Status::Unavailable(_) => {
                self.sign_in_waits = None;
                self.report_restarted(out);
            }
            // The card offers Retry. A sign-in window must not open by itself long after the click.
            Status::CdmUnavailable(_) => self.sign_in_waits = None,
            _ => {}
        }
        // To the page a resting helper is a ready one, so nothing has changed for it.
        let rested = previous == Some(Status::Resting) && status == Status::Ready;
        if status != Status::Resting && !rested {
            out.push(EngineOut::Event(self.status_event()));
        }
    }

    fn report_restarted(&mut self, out: &mut Vec<EngineOut>) {
        self.pending_since = None;
        if self.needs_load() {
            self.reload = None;
        }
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
                    Why::HelperAltered => AppleReason::HelperAltered,
                    Why::TokenFailed => AppleReason::TokenInvalid,
                    Why::HelperFailing => AppleReason::HelperFailing,
                }),
            ),
            Some(Status::Ready | Status::Resting) => {
                let expiring = self.token_expiring.then_some(AppleReason::TokenExpiring);
                let signed_out = self
                    .backup_token
                    .then_some(AppleReason::BackupSignIn)
                    .or(expiring);
                match self.signed_in {
                    Some(true) => (AppleState::Connected, expiring),
                    // Until the helper says, the card shows it starting rather than guessing.
                    None => (AppleState::Starting, None),
                    Some(false) => (AppleState::SignedOut, signed_out),
                }
            }
        };
        AppleEvent::Status { state, reason }
    }

    /// The helper's sign-in state. `reply_to` names the authorize a final state answers, when it answers one.
    fn on_auth(&mut self, auth: &AuthStatus, reply_to: Option<u32>, out: &mut Vec<EngineOut>) {
        // Taken first: the answer to a sign out ends what the engine owes.
        let signing_out = self.owes_sign_out() || self.answers_sign_out(reply_to);
        match auth.state {
            AuthState::SignedIn => {
                self.signed_out_asked = false;
                self.sign_in_refused = false;
            }
            AuthState::SignedOut if self.answers_sign_out(reply_to) => self.signed_out_asked = true,
            _ => {}
        }
        if self.auth_during_sign_out(auth, reply_to, out) {
            return;
        }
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
                // Without a sign out, the backup token's "signed out" only sets the account's songs aside until the usual
                // sign-in is back.
                out.push(EngineOut::Event(AppleEvent::Account(
                    if self.backup_token && !signing_out {
                        AppleAccount::Expired
                    } else {
                        AppleAccount::SignedOut
                    },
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
        } else if changed && !(self.sign_in_waits.is_some() && signed_in == Some(false)) {
            // A Sign in that waited for this answer goes out now, so the card does not offer another.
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
                let Some(current) = self.current.as_ref().filter(|c| !c.needs_load) else {
                    return;
                };
                if current.id == track.id {
                    self.accept(out);
                } else if self.ahead_given && current.accepted {
                    self.ran_into(now, &track.id, helper, out);
                }
            }
            Event::NowPlaying(NowPlaying::Cleared) => {}
            Event::State(state) => {
                if state.playback == Playback::Playing
                    && let Some(current) = &mut self.current
                {
                    current.replaying = false;
                }
                let before = self.reported.replace(state.playback);
                self.reported_volume = Some(state.volume);
                self.on_playback(now, before, state.playback, helper, out);
            }
            Event::Time(time) => {
                if let Some(current) = &mut self.current
                    && current.accepted
                    && !current.needs_load
                    && !current.ended
                {
                    // Bounded: the helper's seconds are finite and at most a day.
                    let position_ms = (time.seconds.clamp(0.0, 86_400.0) * 1_000.0) as u32;
                    if let Some(settle) = self.seek_settle {
                        // A report from before the newest seek: neither the core nor the target goes back to it.
                        if now < settle.until && !settle.landed(position_ms, now, self.want_playing)
                        {
                            return;
                        }
                        self.seek_settle = None;
                    } else if self.ahead_given
                        && position_ms.saturating_add(AHEAD_JUMP_MS) < current.position_ms
                    {
                        return;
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
            Event::Error(error) => self.on_error(error.code, out),
            // A new ready page starts at MusicKit's own level; let a SetVolume send again instead of trusting an old report.
            Event::Ready(_) => {
                self.reported_volume = None;
                self.requested_volume = None;
            }
            Event::Token(token) => match token.origin {
                TokenOrigin::Web => {
                    self.backup_token = false;
                    self.web_token(out);
                    out.push(EngineOut::Log("apple token: web player"));
                }
                TokenOrigin::Server => {
                    self.backup_token = true;
                    // Like the web token, it renews by itself: no stored token's expiry to warn about.
                    self.web_token(out);
                    out.push(EngineOut::Log(
                        "apple token: backup server, no web player token",
                    ));
                }
                TokenOrigin::Stored => {
                    self.backup_token = false;
                    out.push(EngineOut::Log("apple token: stored, no web player token"));
                }
            },
            Event::Queue(queue) => {
                let next = usize::try_from(queue.index)
                    .ok()
                    .and_then(|at| queue.items.get(at + 1));
                if let Some(ahead) = &mut self.ahead {
                    ahead.ready = next.is_some_and(|item| item.id == ahead.id);
                }
            }
            Event::ApiResult(_) | Event::SignInWindow(_) => {}
            Event::OutputStatus(status) => out.push(EngineOut::Event(AppleEvent::Output {
                seq: status.seq,
                ok: status.ok,
            })),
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
            if !current.accepted || current.needs_load || current.started || current.ended {
                return;
            }
            current.started = true;
            // A new start clears the core's hold, so a wait after it is reported again.
            current.held = false;
            current.entry
        };
        self.pending_since = None;
        self.reload = None;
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
        if playback != Playback::Paused {
            self.own_pause_at = None;
        }
        // Sound after loading or waiting for it. A resume, the end of a seek (which waits for sound too) or the next song
        // running on are not that.
        if playback == Playback::Seeking {
            self.seek_under_way = true;
        }
        if playback == Playback::Playing {
            if matches!(
                before,
                Some(Playback::Loading | Playback::Waiting | Playback::Stalled)
            ) && !self.seek_under_way
            {
                self.fresh_play_at = Some(now);
            }
            self.seek_under_way = false;
        }
        let Some((entry, ended, started)) = self
            .current
            .as_ref()
            .filter(|current| current.accepted && !current.needs_load)
            .map(|current| {
                (
                    current.entry,
                    current.ended || current.replaying,
                    current.started,
                )
            })
        else {
            return;
        };
        match playback {
            Playback::Playing => {
                if let Some(current) = self.current.as_mut()
                    && std::mem::take(&mut current.held)
                {
                    out.push(EngineOut::Event(AppleEvent::Report(PlayerReport::Held {
                        entry,
                        held: false,
                    })));
                }
                self.mark_started(out);
            }
            // Started, and now MusicKit waits for sound: the page's clock waits with it. Playback stays started, so the
            // Play button, the start deadline and W14 see nothing.
            Playback::Loading | Playback::Waiting | Playback::Stalled | Playback::Seeking
                if started && !ended && self.want_playing =>
            {
                if let Some(current) = self.current.as_mut()
                    && !std::mem::replace(&mut current.held, true)
                {
                    out.push(EngineOut::Event(AppleEvent::Report(PlayerReport::Held {
                        entry,
                        held: true,
                    })));
                }
            }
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
                if self.want_playing {
                    self.own_pause_at = Some(now + END_FOLLOWS);
                } else {
                    self.paused(helper, out);
                }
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

    /// The player paused, by a command or by itself.
    fn paused(&mut self, helper: &mut impl HelperPort, out: &mut Vec<EngineOut>) {
        self.want_playing = false;
        self.pending_since = None;
        let Some(current) = &mut self.current else {
            return;
        };
        current.started = false;
        out.push(EngineOut::Event(AppleEvent::Report(PlayerReport::Paused {
            entry: current.entry,
            position_ms: current.position_ms,
        })));
        self.feed_target(helper);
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

    /// MusicKit could not play the song, or could not carry out the command `reply_to` names.
    fn on_failed(
        &mut self,
        now: Duration,
        message: &str,
        reply_to: Option<u32>,
        helper: &mut impl HelperPort,
        out: &mut Vec<EngineOut>,
    ) {
        if self.ahead_did_fail(now, message, reply_to, helper) {
            out.push(EngineOut::Log("apple early song: could not get ready"));
            return;
        }
        let Some(current) = &mut self.current else {
            return;
        };
        let reason = failure_reason(message);
        let entry = current.entry;
        // MusicKit often reports one failure twice: as an event, and as the answer to the play or load that ran into it.
        // The second one must not use up the second try. Nor does an answer to a command from before this load, or a
        // failure after the end, say anything about this song. The sign in and the subscription concern every song.
        let passing = matches!(
            reason,
            UnavailableReason::Unknown | UnavailableReason::Connection
        );
        let of_account = matches!(
            reason,
            UnavailableReason::AuthorizationExpired | UnavailableReason::SubscriptionInactive
        );
        let earlier =
            matches!((reply_to, self.load_ids.first()), (Some(id), Some(first)) if id < *first);
        let waits = current.needs_load && self.reload.is_some();
        if !of_account && (earlier || current.ended || (waits && passing)) {
            out.push(EngineOut::Log(
                "apple playback failure not about this load, ignored",
            ));
            return;
        }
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
        let again = passing && self.want_playing && !current.retried;
        out.push(EngineOut::Failure {
            code: failure_code(message).to_owned(),
            played: current.started,
            again,
        });
        let check = again && !current.started && not_found(message);
        current.started = false;
        current.needs_load = true;
        self.pending_seek = None;
        self.seek_wait_since = None;
        if check {
            current.check = Some(Check::Asked);
            out.push(EngineOut::Lookup {
                rev: current.rev,
                items: vec![(entry, current.id.clone())],
            });
        }
        if again {
            current.retried = true;
            let wait = if check { CHECK_WAIT } else { FAILED_RETRY };
            self.reload = Some(Reload::At(now + wait));
            // The time limit of a start runs on from the first try.
            self.pending_since.get_or_insert(now);
        } else {
            self.reload = None;
            self.want_playing = false;
            self.pending_since = None;
        }
        // Stop whatever MusicKit may still be playing (a failed setQueue can leave the previous queue active and
        // a queued play would otherwise start it). The item stays paused and honestly unavailable in the core, or loading
        // when it gets a second try.
        self.transport(now, &HelperCommand::Pause, helper, out);
        self.feed_target(helper);
        out.push(EngineOut::Event(AppleEvent::Report(if again {
            PlayerReport::Loading { entry }
        } else {
            PlayerReport::Failed { entry, reason }
        })));
        if reason == UnavailableReason::AuthorizationExpired {
            out.push(EngineOut::Event(AppleEvent::Account(AppleAccount::Expired)));
            // The card offers Sign in again. This is not a sign-out: the queue stays suspended with its
            // evidence, and a later signed out report from the helper is no change, so nothing is wiped.
            if self.signed_in == Some(true) {
                self.signed_in = Some(false);
                self.sign_in_refused = true;
                out.push(EngineOut::Event(self.status_event()));
            }
        }
    }

    /// A failure that answers no command while the current song plays on is about the song that MusicKit gets ready behind it.
    /// It must not stop the current one. That song is loaded when its turn comes, and says then what is wrong with it.
    /// MusicKit does not say which song it means, so [`Self::settle_ahead_doubt`] looks whether the current one does play on.
    fn ahead_did_fail(
        &mut self,
        now: Duration,
        message: &str,
        reply_to: Option<u32>,
        helper: &mut impl HelperPort,
    ) -> bool {
        let plays = self.reported == Some(Playback::Playing)
            && self.current.as_ref().is_some_and(|current| current.started);
        if reply_to.is_some() || !plays {
            return false;
        }
        if self.ahead.is_some() {
            self.ahead_failed = Some(now);
            let position_ms = self.current.as_ref().map_or(0, |c| c.position_ms);
            self.ahead_doubt = Some((now + AHEAD_WAIT, position_ms, message.to_owned()));
            self.prepare_next(None, helper);
            return true;
        }
        // MusicKit often reports one failure twice.
        self.ahead_failed
            .is_some_and(|at| now.saturating_sub(at) < AHEAD_WAIT)
    }

    /// The current song stopped or stood still after a failure that was put down to the next one: it was its own.
    fn settle_ahead_doubt(
        &mut self,
        now: Duration,
        helper: &mut impl HelperPort,
        out: &mut Vec<EngineOut>,
    ) {
        let Some((_, was_at, message)) = self.ahead_doubt.take_if(|(at, ..)| now >= *at) else {
            return;
        };
        let stuck = self.want_playing
            && self.current.as_ref().is_some_and(|current| {
                current.started
                    && !current.needs_load
                    && (self.reported != Some(Playback::Playing) || current.position_ms == was_at)
            });
        if stuck {
            self.ahead_failed = None;
            self.on_failed(now, &message, None, helper, out);
        }
    }

    fn on_error(&mut self, code: ErrorCode, out: &mut Vec<EngineOut>) {
        match code {
            ErrorCode::Busy => out.push(EngineOut::Log("apple helper busy")),
            // A play after a failed queue load was refused: the failed load already reported its reason, and the page and
            // the sign in are fine, so nothing changes here.
            ErrorCode::QueueNotLoaded => {
                out.push(EngineOut::Log("apple play refused: queue not loaded"));
            }
            // The song plays on as it is.
            ErrorCode::EqualizerFailed => {
                out.push(EngineOut::Log(
                    "apple equalizer: refused by the player page",
                ));
            }
            ErrorCode::NoToken => {
                out.push(EngineOut::Log(
                    "apple token: none from the web player, none stored",
                ));
            }
            ErrorCode::TokenRejected => {
                out.push(EngineOut::Log("apple token: refused by Apple, renewing"));
            }
            _ => out.push(EngineOut::Log("apple helper error")),
        }
    }
}

mod sign_out;
#[cfg(test)]
mod tests;
