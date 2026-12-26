//! The session state machine: ready wait, configure once per run, the crash and restart contract, token renewal and shutdown.
//!
//! It is pure. Time arrives as a [`Duration`] since the supervisor started, inputs are plain values, and the result is a list of
//! [`Action`]s the supervisor carries out. It never sees the developer token: [`Action::ConfigureWithFreshToken`] makes the
//! supervisor mint a token and send `configure`, then report [`Input::TokenIssued`] with only the lifetime.
//!
//! Contract (from the architecture review):
//!
//! * the helper's `ready` must show Widevine ready and MusicKit loaded within the ready deadline;
//! * `configure` is sent once per helper run (and again after the helper recreates its page);
//! * after `player-crashed` or `player-load-failed` the host waits for a new `ready`, configures again and restores the queue,
//!   for up to `max_page_recreations` times; after that, a helper exit, a ready deadline miss, a flood of malformed lines or
//!   `musickit: unavailable` the process is restarted with backoff, up to `max_restarts` times, then the session becomes
//!   [`Status::Unavailable`]. After [`HEALTHY_AFTER`] of running well the restarts count from zero again;
//! * from there, and after a missing token, one start is tried again after each of [`AUTO_RETRY_WAITS`]: both are what a computer
//!   without a network looks like. Such a try never resumes music. The user's retry works at any time;
//! * while music should play, a helper that has said nothing for `silence` is asked for its state. After [`ASK_TIMES`] questions
//!   without a word, each given `answer_within`, it counts as hung and is replaced like a crashed one. The page answers from
//!   what it already has, so waiting for the network is not silence, and neither is the time the computer slept;
//! * exit code 4 (bad data dir) and 5 (another instance), a failed configure, and installed helper files that are not the ones
//!   Banana was built with are final until the user retries;
//! * the helper takes the developer token of Apple's web player and falls back to the one the host sent. It says which, and how
//!   long the web one lasts. When Apple refuses the token of a running helper, the token is renewed at the next quiet moment,
//!   at most once per [`TOKEN_REJECTED_GAP`];
//! * the token is renewed by a planned restart while playback is idle, before it expires. Past the soft margin while music is
//!   playing, the restart waits for the next track boundary; only the hard margin interrupts a track (that gap is accepted);
//! * a restart or crash while music was playing restores the queue and position, then sends `play`, but only for the track it
//!   restored and only if the loss is younger than [`RESUME_MAX_AGE`]. A restart while paused or idle never starts playback, and
//!   a manual retry never resumes old music. A track that has just ended resumes at the next track, never at the finished one;
//! * the plain idle restart waits until idle has held for [`IDLE_SETTLE`] and never fires on `ended`, which is only the gap
//!   before the next track. It is announced and then waits [`RESTART_NOTICE`], so that the last reads from this helper can end.
//!   Music, a load, a sign-out or a sign-in window drops that wait, and the next idle moment starts over. The restart at a track
//!   boundary and the one at the hard margin never wait;
//! * a helper that nobody needs can rest: it is closed with nothing to restore, and [`Status::Resting`] stands for a ready
//!   helper until it runs again. A start from there that fails is a failure like any other.

use crate::protocol::{
    AuthState, Cdm, CdmReason, Command, ErrorCode, Event, MusicKitState, NowPlaying, Playback,
    RestoreTarget, SignInWindow, TokenOrigin,
};
use std::collections::VecDeque;
use std::time::Duration;

/// How long after a recovery the helper has to report the restored track; later reports are not ours to resume.
const RESTORE_WINDOW: Duration = Duration::from_secs(30);
/// A resume intent older than this (measured from the loss) is dropped: music must not start long after it stopped.
pub const RESUME_MAX_AGE: Duration = Duration::from_secs(120);
/// Idle must have held this long before the token-renewal restart treats it as idle.
pub const IDLE_SETTLE: Duration = Duration::from_secs(3);
/// How long an idle restart waits after it was announced. It goes ahead then, whatever was asked for has arrived or not.
pub const RESTART_NOTICE: Duration = Duration::from_secs(5);
/// A token Apple refused is renewed by a planned restart, but not again before this much time has passed: when the new one is
/// refused too, more restarts would only interrupt the music.
pub const TOKEN_REJECTED_GAP: Duration = Duration::from_secs(3600);
/// How long that restart may wait for idle or a track boundary before it interrupts a track.
const TOKEN_REJECTED_GRACE: Duration = Duration::from_secs(10 * 60);
/// The waits before an unavailable helper is started again without the user. The last one repeats.
const AUTO_RETRY_WAITS: [Duration; 6] = [
    Duration::from_secs(30),
    Duration::from_secs(60),
    Duration::from_secs(2 * 60),
    Duration::from_secs(5 * 60),
    Duration::from_secs(10 * 60),
    Duration::from_secs(30 * 60),
];
/// How often a silent helper is asked before it counts as hung.
const ASK_TIMES: u32 = 3;
/// A helper that was ready for this long ran well: its earlier failures no longer count.
const HEALTHY_AFTER: Duration = Duration::from_secs(10 * 60);
/// After a seek is sent, `time` reports that are not near the new position are taken as older than the seek for this long.
const SEEK_SETTLE: Duration = Duration::from_secs(10);
/// How near the new position a `time` report must be to show that a seek has landed.
const SEEK_LANDED_S: f64 = 2.0;

/// States in which the user is listening (or about to): loading, playing, seeking, waiting and stalled. `Ended` is handled by
/// the callers because it only means the gap before the next track.
fn wants_playback(p: Playback) -> bool {
    !matches!(
        p,
        Playback::Idle
            | Playback::Paused
            | Playback::Stopped
            | Playback::Completed
            | Playback::Ended
    )
}

/// Idle in the sense of "safe to restart": nothing is playing and nothing is about to.
fn settled_idle(p: Playback) -> bool {
    matches!(
        p,
        Playback::Idle | Playback::Paused | Playback::Stopped | Playback::Completed
    )
}

#[derive(Clone, Debug)]
pub struct Policy {
    pub ready_deadline: Duration,
    pub configure_deadline: Duration,
    pub shutdown_grace: Duration,
    pub max_restarts: u32,
    pub max_page_recreations: u32,
    pub max_malformed: u32,
    /// Malformed lines are counted over this window, so a long session is not replaced for a few stray lines spread over hours.
    pub malformed_window: Duration,
    /// Renew the token this long before it expires, when playback is idle.
    pub token_refresh_margin: Duration,
    /// Renew regardless of playback this long before it expires.
    pub token_hard_margin: Duration,
    /// How long the helper may say nothing while music should play before it is asked for its state. A playing song reports its
    /// position several times a second.
    pub silence: Duration,
    /// How long each of those questions may go unanswered.
    pub answer_within: Duration,
    /// Set for a build with a backup token server, where the renewal after a refused token can change whose token is used,
    /// and with it the listener's sign-in. That restart then waits for a gap between songs for as long as a normal renewal
    /// does, instead of at most ten minutes.
    pub refused_token_waits: bool,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            ready_deadline: Duration::from_secs(45),
            configure_deadline: Duration::from_secs(20),
            shutdown_grace: Duration::from_secs(3),
            max_restarts: 3,
            max_page_recreations: 3,
            max_malformed: 20,
            malformed_window: Duration::from_secs(60),
            token_refresh_margin: Duration::from_secs(3600),
            token_hard_margin: Duration::from_secs(120),
            silence: Duration::from_secs(20),
            answer_within: Duration::from_secs(10),
            refused_token_waits: false,
        }
    }
}

impl Policy {
    /// 1 s, 2 s, 4 s, then 8 s at most.
    pub fn backoff(restart: u32) -> Duration {
        Duration::from_secs(1u64 << restart.saturating_sub(1).min(3))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnavailableReason {
    BadDataDir,
    AnotherInstance,
    ConfigureFailed,
    TokenFailed,
    HelperFailing,
    /// A file of the installed helper is missing, changed or added, so it was not started.
    HelperAltered,
}

/// What the rest of the app may show. The supervisor publishes it whenever it changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Stopped,
    Starting,
    CdmUnavailable(Option<CdmReason>),
    Ready,
    /// Closed because nobody needs it, or on its way back from that. Commands wait until it is ready.
    Resting,
    Recovering,
    ShuttingDown,
    Unavailable(UnavailableReason),
}

#[derive(Clone, Debug)]
pub enum Input {
    Start,
    Spawned,
    SpawnFailed,
    /// The installed helper's files are not the ones Banana was built with. Trying again at once cannot help.
    HelperAltered,
    Event(Event),
    /// An overlong, non-UTF-8 or unparsable line, or an event over the rate limit.
    Malformed,
    /// The process ended. `None` when there was no exit code.
    Exited(Option<i32>),
    TokenIssued {
        expires_in: Duration,
    },
    TokenFailed,
    Tick,
    Retry,
    /// Nobody needs the helper: close it. Does nothing while it plays or a sign-in window is open.
    Rest,
    /// Somebody needs it again.
    Wake,
    Shutdown,
    /// The user sent a transport command, and it is being written to the ready helper. It is newer than the music a restore
    /// that is still waiting for its track would bring back, so it cancels that restore, in part or in full (see
    /// [`UserTransport`]). A play, pause or seek also updates the restore target.
    UserTransport(UserTransport),
    /// A user transport command that did not reach the helper because it was not ready (or could not be written). The user's
    /// intent still counts for the next restore: a pause means do not resume, a seek is the position to restore (only when
    /// the helper is not ready; a ready helper's own time reports stay in charge), a play marks the target as playing and
    /// brings back only a resume that a dropped pause took away (it never starts music that was not playing when the helper
    /// was lost).
    UserTransportDropped(UserTransport),
    /// The queue owner's idea of the current track, or `None` to fall back to the machine's own mirror of helper events.
    SetRestoreTarget(Option<RestoreTarget>),
}

/// A user transport command, as far as a pending restore is concerned.
///
/// * `Pause` and `Play` cancel only the restore's play: the user's own command decides whether music plays, and the restore
///   still brings back the position, so the track does not start over at 0.
/// * `Seek` cancels only the restore's seek: the user chose a new position, and music that was playing keeps playing there.
/// * The queue commands (`setQueue`, `next`, `previous`) cancel the whole restore; a different track is dropped by the id
///   match anyway.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum UserTransport {
    Play,
    Pause,
    Seek(f64),
    Queue,
}

impl UserTransport {
    /// The kind of a user transport command, or `None` for any other command.
    pub fn of(command: &Command) -> Option<Self> {
        match command {
            Command::Play => Some(Self::Play),
            Command::Pause => Some(Self::Pause),
            Command::Seek { seconds } => Some(Self::Seek(*seconds)),
            c if c.is_user_transport() => Some(Self::Queue),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Action {
    Spawn,
    /// Supervisor mints a token, sends `configure`, then reports `TokenIssued` or `TokenFailed`.
    ConfigureWithFreshToken,
    Send(Command),
    CloseStdin,
    Kill,
    /// The planned restart comes soon.
    RestartSoon,
    /// A line for the local diagnostics.
    Note(&'static str),
    Status(Status),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Stopped,
    Spawning,
    AwaitingReady {
        deadline: Duration,
    },
    CdmUnavailable(Option<CdmReason>),
    Configuring {
        deadline: Duration,
    },
    Ready,
    Backoff {
        until: Duration,
    },
    PlannedRestart {
        deadline: Duration,
    },
    /// The resting helper closes down, until this time.
    ClosingToRest {
        deadline: Duration,
    },
    Resting,
    ShuttingDown {
        deadline: Duration,
    },
    Unavailable(UnavailableReason),
}

#[derive(Debug)]
pub struct Machine {
    policy: Policy,
    phase: Phase,
    published: Status,
    restarts: u32,
    /// The planned restart of this helper was announced, and when the announced idle restart goes ahead.
    announced: bool,
    restart_at: Option<Duration>,
    /// An Apple sign-in window is open: an idle restart would close it under the listener's hands.
    window_open: bool,
    /// The helper starts again after a rest, or has to as soon as it has closed.
    waking: bool,
    token_origin: Option<TokenOrigin>,
    /// How many starts were tried without the user since the helper last ran well, and when the next one is due.
    auto_retries: usize,
    retry_at: Option<Duration>,
    /// The running start is one of those: when it works, the helper gets its restarts back, once.
    trial: bool,
    /// Since when this helper process has been ready.
    ready_since: Option<Duration>,
    /// When the helper last said anything, or was last asked for its state, and how many questions it left open since.
    heard_or_asked: Duration,
    unanswered: u32,
    page_recreations: u32,
    /// When each recent malformed line arrived, oldest first, limited to the policy window.
    malformed: VecDeque<Duration>,
    /// Music was playing when the helper was lost or replaced: resume it once the queue is restored.
    resume_playing: bool,
    /// When the music stopped, for the age limit of the resume intent.
    resume_since: Option<Duration>,
    /// The position to seek to after the next restore, kept when a recovery is interrupted before it finishes.
    carry_seek: Option<f64>,
    /// Since when playback has been idle (see `settled_idle`), if it is.
    idle_since: Option<Duration>,
    /// Latest helper volume (0..=1) requested by the player, kept even while the helper is unavailable.
    volume: Option<f64>,
    /// The output device the page should use, kept for every new page.
    output: Option<banana_playback::WebOutput>,
    /// Increments once per successful configure, so the supervisor scopes volume confirmation to the current page.
    config_generation: u64,
    restore: Option<Restore>,
    /// Id of the track the player last reported, to see a track boundary.
    current_track: Option<String>,
    /// Where the queue owner says the music is. When set, a restore comes from it and not from the mirror below. Its
    /// `playing` follows the user's play and pause, and its position follows user seeks and the helper's `time` reports for
    /// its track while the helper is ready.
    target: Option<RestoreTarget>,
    /// A seek that was just sent (position, until when): `time` reports far from it are older than the seek.
    seek_settle: Option<(f64, Duration)>,
    /// A resume intent a dropped pause took away (with when the music stopped), for a dropped play to bring back.
    paused_resume: Option<Option<Duration>>,
    /// The helper was fully configured at some point, so a restart is a recovery.
    configured_once: bool,
    token_expires: Option<Duration>,
    /// When Apple last refused the token and a renewal was planned for it.
    token_rejected_at: Option<Duration>,
    playback: Playback,
    queue_ids: Vec<String>,
    queue_index: i32,
    seconds: f64,
    out: Vec<Action>,
}

/// What to do when the restored queue reports its first track.
#[derive(Debug)]
struct Restore {
    /// The track the restored queue starts at; anything else reporting first is not ours to seek or resume.
    target: String,
    seek: Option<f64>,
    play: bool,
    /// When the music this recovery is about stopped.
    since: Option<Duration>,
    until: Duration,
}

impl Machine {
    pub fn new(policy: Policy) -> Self {
        Self {
            policy,
            phase: Phase::Stopped,
            published: Status::Stopped,
            restarts: 0,
            announced: false,
            restart_at: None,
            window_open: false,
            waking: false,
            token_origin: None,
            auto_retries: 0,
            retry_at: None,
            trial: false,
            ready_since: None,
            heard_or_asked: Duration::ZERO,
            unanswered: 0,
            page_recreations: 0,
            malformed: VecDeque::new(),
            resume_playing: false,
            resume_since: None,
            carry_seek: None,
            idle_since: None,
            volume: None,
            output: None,
            config_generation: 0,
            restore: None,
            current_track: None,
            target: None,
            seek_settle: None,
            paused_resume: None,
            configured_once: false,
            token_expires: None,
            token_rejected_at: None,
            playback: Playback::Idle,
            queue_ids: Vec::new(),
            queue_index: -1,
            seconds: 0.0,
            out: Vec::new(),
        }
    }

    pub fn status(&self) -> Status {
        match self.phase {
            Phase::Stopped => Status::Stopped,
            Phase::Ready => Status::Ready,
            Phase::CdmUnavailable(r) => Status::CdmUnavailable(r),
            Phase::ShuttingDown { .. } => Status::ShuttingDown,
            Phase::Unavailable(r) => Status::Unavailable(r),
            Phase::ClosingToRest { .. } | Phase::Resting => Status::Resting,
            Phase::Spawning | Phase::AwaitingReady { .. } | Phase::Configuring { .. }
                if self.waking =>
            {
                Status::Resting
            }
            _ if self.configured_once => Status::Recovering,
            _ => Status::Starting,
        }
    }

    /// User commands go to the helper only while it is configured and healthy.
    pub fn accepts_commands(&self) -> bool {
        self.phase == Phase::Ready
    }

    /// The helper was asked to end, for a planned restart (token renewal) or a rest, and is closing down.
    pub fn is_planned_restart(&self) -> bool {
        matches!(
            self.phase,
            Phase::PlannedRestart { .. } | Phase::ClosingToRest { .. }
        )
    }

    /// Whether [`Input::Rest`] would close the helper now.
    pub fn can_rest(&self) -> bool {
        self.phase == Phase::Ready
            && !self.window_open
            && !wants_playback(self.playback)
            && !self.should_play()
    }

    pub fn restarts(&self) -> u32 {
        self.restarts
    }

    /// Remembers the latest helper volume (0..=1) the player asked for. It is clipped and re-sent first on every
    /// successful configure, before any restore or play, and survives helper restarts and page recreation.
    pub fn set_volume(&mut self, level: f64) {
        self.volume = Some(level.clamp(0.0, 1.0));
    }

    pub fn set_output(&mut self, output: banana_playback::WebOutput) {
        self.output = Some(output);
    }

    pub fn volume(&self) -> Option<f64> {
        self.volume
    }

    /// How many times the helper has been configured successfully; a new value is a fresh page.
    pub fn config_generation(&self) -> u64 {
        self.config_generation
    }

    /// The next moment `Input::Tick` matters, so the supervisor can sleep until then.
    pub fn next_deadline(&self, now: Duration) -> Option<Duration> {
        match self.phase {
            Phase::AwaitingReady { deadline }
            | Phase::Configuring { deadline }
            | Phase::PlannedRestart { deadline }
            | Phase::ClosingToRest { deadline }
            | Phase::ShuttingDown { deadline } => Some(deadline),
            Phase::Backoff { until } => Some(until),
            Phase::Unavailable(_) => self.retry_at,
            Phase::Ready => {
                let token = self.token_expires.map(|expires| {
                    let idle_at = expires.saturating_sub(self.policy.token_refresh_margin);
                    let hard_at = expires.saturating_sub(self.policy.token_hard_margin);
                    if now < idle_at {
                        idle_at
                    } else {
                        // Past the soft margin the restart waits for playback to go idle, so look again soon.
                        hard_at.min(self.restart_at.unwrap_or(now + Duration::from_secs(30)))
                    }
                });
                let silence = self.should_play().then(|| self.silence_due());
                token.into_iter().chain(silence).min()
            }
            _ => None,
        }
    }

    pub fn step(&mut self, now: Duration, input: Input) -> Vec<Action> {
        self.apply(now, input);
        let status = self.status();
        if status != self.published {
            self.published = status;
            self.out.push(Action::Status(status));
        }
        std::mem::take(&mut self.out)
    }

    fn apply(&mut self, now: Duration, input: Input) {
        if matches!(input, Input::Event(_) | Input::Malformed) {
            self.heard(now);
        }
        match input {
            Input::Start => {
                if self.phase == Phase::Stopped {
                    self.begin_spawn();
                }
            }
            Input::Spawned => match self.phase {
                Phase::Spawning => {
                    self.phase = Phase::AwaitingReady {
                        deadline: now + self.policy.ready_deadline,
                    }
                }
                Phase::ShuttingDown { .. } => self.out.push(Action::CloseStdin),
                _ => {}
            },
            Input::SpawnFailed => {
                if self.phase == Phase::Spawning {
                    self.process_failure(now);
                }
            }
            Input::HelperAltered => {
                if self.phase == Phase::Spawning {
                    self.fail_final(UnavailableReason::HelperAltered);
                }
            }
            Input::Event(event) => self.on_event(now, event),
            Input::Malformed => {
                if self.is_running() {
                    while self
                        .malformed
                        .front()
                        .is_some_and(|t| now.saturating_sub(*t) >= self.policy.malformed_window)
                    {
                        self.malformed.pop_front();
                    }
                    self.malformed.push_back(now);
                    if self.malformed.len() > self.policy.max_malformed as usize {
                        self.process_failure(now);
                    }
                }
            }
            Input::Exited(code) => self.on_exit(now, code),
            Input::TokenIssued { expires_in } => {
                if matches!(self.phase, Phase::Configuring { .. }) {
                    self.token_expires = Some(now + expires_in);
                }
            }
            Input::TokenFailed => {
                if matches!(self.phase, Phase::Configuring { .. }) {
                    self.fail_final(UnavailableReason::TokenFailed);
                    self.plan_retry(now);
                }
            }
            Input::Tick => self.on_tick(now),
            Input::Retry => match self.phase {
                Phase::Unavailable(_) => {
                    self.waking = false;
                    self.restarts = 0;
                    self.trial = false;
                    self.auto_retries = 0;
                    self.page_recreations = 0;
                    // A manual retry starts clean: it never resumes music from before the failure.
                    self.forget_resume();
                    self.begin_spawn();
                }
                Phase::CdmUnavailable(_) => {
                    self.waking = false;
                    self.forget_resume();
                    self.out.push(Action::Send(Command::RetryCdm));
                    self.phase = Phase::AwaitingReady {
                        deadline: now + self.policy.ready_deadline,
                    };
                }
                _ => {}
            },
            Input::Rest => {
                if self.can_rest() {
                    self.forgive_old_failures(now);
                    // Nothing is current, so nothing comes back with the next helper.
                    self.forget_resume();
                    self.target = None;
                    self.queue_ids.clear();
                    self.queue_index = -1;
                    self.current_track = None;
                    self.seconds = 0.0;
                    self.waking = false;
                    self.out.push(Action::CloseStdin);
                    self.phase = Phase::ClosingToRest {
                        deadline: now + self.policy.shutdown_grace,
                    };
                }
            }
            Input::Wake => match self.phase {
                Phase::ClosingToRest { .. } => self.waking = true,
                Phase::Resting => {
                    self.waking = true;
                    self.begin_spawn();
                }
                _ => {}
            },
            Input::UserTransport(kind) => {
                if self.phase == Phase::Ready {
                    if matches!(kind, UserTransport::Play | UserTransport::Queue) {
                        self.drop_restart_wait(now);
                    }
                    self.carry_seek = None;
                    self.paused_resume = None;
                    match (kind, self.restore.as_mut()) {
                        // A new position from the user: the restore's seek is stale, its play still stands.
                        (UserTransport::Seek(_), Some(restore)) => restore.seek = None,
                        // The user's own pause or play decides whether music plays; the restore still brings back the
                        // position, so the track does not start over at 0.
                        (UserTransport::Pause | UserTransport::Play, Some(restore)) => {
                            restore.play = false;
                        }
                        _ => self.restore = None,
                    }
                }
                self.follow_user(now, kind);
            }
            Input::UserTransportDropped(kind) => {
                match kind {
                    UserTransport::Pause => {
                        // The user wants silence: nothing is resumed by the next restore. The intent is kept aside, so a
                        // later play that is dropped too can bring it back.
                        if let Some(restore) = self.restore.as_mut() {
                            if std::mem::take(&mut restore.play) {
                                self.paused_resume = Some(restore.since);
                            }
                        } else if std::mem::take(&mut self.resume_playing) {
                            self.paused_resume = Some(self.resume_since.take());
                        }
                    }
                    UserTransport::Play => {
                        // Only the intent a dropped pause took away comes back; a play never starts music that was not
                        // playing when the helper was lost.
                        if let Some(since) = self.paused_resume.take() {
                            if let Some(restore) = self.restore.as_mut() {
                                restore.play = true;
                            } else {
                                self.resume_playing = true;
                                self.resume_since = since;
                            }
                        }
                    }
                    UserTransport::Seek(seconds) => {
                        // The next restore goes to the user's position, over a position carried from an earlier loss.
                        // While ready the helper is still running (the write failed), so its time reports stay in
                        // charge and nothing is carried.
                        if self.phase != Phase::Ready {
                            self.carry_seek = Some(seconds);
                        }
                        if let Some(restore) = self.restore.as_mut() {
                            restore.seek = Some(seconds);
                        }
                    }
                    UserTransport::Queue => {}
                }
                self.follow_user(now, kind);
            }
            Input::SetRestoreTarget(target) => {
                // The same track at the position of a seek that is still landing keeps the settle, so older reports do
                // not move it back; anything else starts fresh.
                let keeps_settle = match (&self.target, &target, self.seek_settle) {
                    (Some(old), Some(new), Some((at, _))) => {
                        old.id == new.id && (new.position_s - at).abs() <= SEEK_LANDED_S
                    }
                    _ => false,
                };
                self.target = target;
                if !keeps_settle {
                    self.seek_settle = None;
                }
            }
            Input::Shutdown => match self.phase {
                Phase::Spawning
                | Phase::AwaitingReady { .. }
                | Phase::CdmUnavailable(_)
                | Phase::Configuring { .. }
                | Phase::Ready
                | Phase::PlannedRestart { .. }
                | Phase::ClosingToRest { .. } => {
                    self.out.push(Action::CloseStdin);
                    self.phase = Phase::ShuttingDown {
                        deadline: now + self.policy.shutdown_grace,
                    };
                }
                Phase::Backoff { .. } | Phase::Resting | Phase::Unavailable(_) => {
                    self.phase = Phase::Stopped;
                }
                Phase::ShuttingDown { .. } | Phase::Stopped => {}
            },
        }
    }

    /// Keeps the restore target in step with the user's own play, pause and seek, delivered or not.
    fn follow_user(&mut self, now: Duration, kind: UserTransport) {
        let Some(target) = self.target.as_mut() else {
            return;
        };
        match kind {
            UserTransport::Play => target.playing = true,
            UserTransport::Pause => target.playing = false,
            UserTransport::Seek(seconds) => {
                target.position_s = seconds;
                self.seek_settle = Some((seconds, now + SEEK_SETTLE));
            }
            UserTransport::Queue => {}
        }
    }

    /// A `time` report from the ready helper moves the target's position, when it is about the target's track, no restore is
    /// still waiting, and it is not an older position from before a seek that was just sent.
    fn follow_time(&mut self, now: Duration, seconds: f64) {
        if self.phase != Phase::Ready || self.restore.as_ref().is_some_and(|r| now <= r.until) {
            return;
        }
        let Some(target) = self.target.as_mut() else {
            return;
        };
        if self.current_track.as_deref() != Some(target.id.as_str()) {
            return;
        }
        if let Some((at, until)) = self.seek_settle {
            if now < until && (seconds - at).abs() > SEEK_LANDED_S {
                return;
            }
            self.seek_settle = None;
        }
        target.position_s = seconds;
    }

    fn is_running(&self) -> bool {
        matches!(
            self.phase,
            Phase::AwaitingReady { .. }
                | Phase::CdmUnavailable(_)
                | Phase::Configuring { .. }
                | Phase::Ready
        )
    }

    fn begin_spawn(&mut self) {
        self.phase = Phase::Spawning;
        self.token_expires = None;
        self.announced = false;
        self.restart_at = None;
        self.window_open = false;
        self.retry_at = None;
        self.ready_since = None;
        self.malformed.clear();
        self.page_recreations = 0;
        self.playback = Playback::Idle;
        self.restore = None;
        self.out.push(Action::Spawn);
    }

    /// Drops every trace of music to resume: a manual retry starts clean.
    fn forget_resume(&mut self) {
        self.resume_playing = false;
        self.resume_since = None;
        self.paused_resume = None;
        self.carry_seek = None;
        self.restore = None;
    }

    fn mark_resume(&mut self, now: Duration) {
        if !self.resume_playing {
            self.resume_playing = true;
            self.resume_since = Some(now);
        }
    }

    /// A recovery that was interrupted before the restored track reported: its intent goes back into the pending one, and its
    /// position is kept, so a second loss does not drop the `play` or read the fresh page's zero position.
    fn fold_restore(&mut self) {
        if let Some(restore) = self.restore.take() {
            if restore.play {
                self.resume_playing = true;
                self.resume_since = self.resume_since.or(restore.since);
            }
            self.carry_seek = restore.seek.or(self.carry_seek);
        }
    }

    /// Remembers that music was playing when the helper is about to be lost. Called before the state is reset or overwritten;
    /// the flag only ever turns on here and is consumed by `finish_recovery`.
    fn note_playing(&mut self, now: Duration) {
        self.fold_restore();
        if !self.configured_once {
            return;
        }
        if let Some(target) = &self.target {
            // The queue owner decides what was playing; the helper's own state is not consulted.
            if target.playing {
                self.mark_resume(now);
            }
            return;
        }
        if self.playback == Playback::Ended {
            // The track just finished and the next one has not started. Replaying the finished one would be wrong: carry on at
            // the next track, from its start, or at the end of the queue do not play anything.
            let next = usize::try_from(self.queue_index.saturating_add(1)).ok();
            if next.is_some_and(|n| n < self.queue_ids.len()) {
                self.queue_index = self.queue_index.saturating_add(1);
                self.mark_resume(now);
            }
            self.seconds = 0.0;
            self.carry_seek = None;
            // The loss is noted once, even if the helper is then replaced as well.
            self.playback = Playback::Idle;
        } else if wants_playback(self.playback) {
            self.mark_resume(now);
        }
    }

    /// The first (soft) renewal moment has passed: wait for playback to go idle or a track boundary.
    fn past_soft_margin(&self, now: Duration) -> bool {
        self.token_expires
            .is_some_and(|e| now >= e.saturating_sub(self.policy.token_refresh_margin))
    }

    /// Something is going on after all: the announced idle restart is off, and idle has to hold again.
    fn drop_restart_wait(&mut self, now: Duration) {
        if self.restart_at.take().is_some() {
            self.idle_since = self.idle_since.map(|_| now);
        }
    }

    /// The renewal of the token, once its time has come: at once at the hard margin, or announced and a moment later while
    /// nothing plays. A track boundary restarts in `on_track`.
    fn renew_token(&mut self, now: Duration, expires: Duration) {
        if now >= expires.saturating_sub(self.policy.token_hard_margin) {
            self.note_playing(now);
            self.start_planned_restart(now);
            return;
        }
        if now < expires.saturating_sub(self.policy.token_refresh_margin) {
            return;
        }
        let idle = !self.window_open
            && self
                .idle_since
                .is_some_and(|since| now.saturating_sub(since) >= IDLE_SETTLE);
        match self.restart_at {
            _ if !idle => self.restart_at = None,
            Some(at) if now >= at => {
                self.note_playing(now);
                self.start_planned_restart(now);
                return;
            }
            Some(_) => return,
            None => {
                self.restart_at = Some(now + RESTART_NOTICE);
                self.announced = false;
            }
        }
        if !std::mem::replace(&mut self.announced, true) {
            self.out.push(Action::RestartSoon);
        }
    }

    fn start_planned_restart(&mut self, now: Duration) {
        self.restart_at = None;
        self.forgive_old_failures(now);
        self.out.push(Action::CloseStdin);
        self.phase = Phase::PlannedRestart {
            deadline: now + self.policy.shutdown_grace,
        };
    }

    fn heard(&mut self, now: Duration) {
        self.heard_or_asked = now;
        self.unanswered = 0;
    }

    /// Whether the music should be heard now. The queue owner decides, as for a restore.
    fn should_play(&self) -> bool {
        self.target
            .as_ref()
            .map_or_else(|| wants_playback(self.playback), |target| target.playing)
    }

    /// When the silence of the helper has lasted long enough for the next question, or for the verdict.
    fn silence_due(&self) -> Duration {
        self.heard_or_asked
            + if self.unanswered == 0 {
                self.policy.silence
            } else {
                self.policy.answer_within
            }
    }

    /// Asks a helper that says nothing while music should play, and replaces one that never answers.
    fn check_silence(&mut self, now: Duration) {
        let due = self.silence_due();
        if !self.should_play() || now < due {
            return;
        }
        if now - due > self.policy.answer_within / 2 {
            // Nobody looked for a while: the computer slept, or nothing was playing. That silence says nothing.
            self.heard(now);
        } else if self.unanswered < ASK_TIMES {
            self.unanswered += 1;
            self.heard_or_asked = now;
            self.out.push(Action::Send(Command::GetState));
        } else {
            self.out.push(Action::Note(
                "helper: no answer while music should play, replaced",
            ));
            self.process_failure(now);
        }
    }

    /// Called when a helper ends: after a long time of running well the failures before it no longer count.
    fn forgive_old_failures(&mut self, now: Duration) {
        if self
            .ready_since
            .take()
            .is_some_and(|since| now.saturating_sub(since) >= HEALTHY_AFTER)
        {
            self.restarts = 0;
            self.auto_retries = 0;
        }
    }

    /// The helper is unavailable for a reason that may pass by itself: when to start it again.
    fn plan_retry(&mut self, now: Duration) {
        let wait = AUTO_RETRY_WAITS[self.auto_retries.min(AUTO_RETRY_WAITS.len() - 1)];
        self.retry_at = Some(now + wait);
    }

    /// One start without the user. Like a manual retry it resumes no music, also when it fails and a later one works.
    fn auto_retry(&mut self) {
        self.auto_retries += 1;
        self.restarts = self.policy.max_restarts;
        self.trial = true;
        self.forget_resume();
        if let Some(target) = &mut self.target {
            target.playing = false;
        }
        self.begin_spawn();
    }

    /// The helper must be replaced: restart after backoff, or give up for now.
    fn process_failure(&mut self, now: Duration) {
        self.waking = false;
        self.forgive_old_failures(now);
        self.note_playing(now);
        self.out.push(Action::Kill);
        self.restarts += 1;
        if self.restarts > self.policy.max_restarts {
            self.phase = Phase::Unavailable(UnavailableReason::HelperFailing);
            self.trial = false;
            self.plan_retry(now);
        } else {
            self.phase = Phase::Backoff {
                until: now + Policy::backoff(self.restarts),
            };
        }
    }

    fn fail_final(&mut self, reason: UnavailableReason) {
        self.waking = false;
        self.out.push(Action::Kill);
        self.phase = Phase::Unavailable(reason);
    }

    /// Apple refused the token of the running helper: treat it as nearly expired, so the planned restart renews it.
    fn on_token_rejected(&mut self, now: Duration) {
        if self
            .token_rejected_at
            .is_some_and(|at| now.saturating_sub(at) < TOKEN_REJECTED_GAP)
        {
            return;
        }
        self.token_rejected_at = Some(now);
        let renew_by = now
            + if self.policy.refused_token_waits {
                self.policy.token_refresh_margin
            } else {
                self.policy.token_hard_margin + TOKEN_REJECTED_GRACE
            };
        self.token_expires = Some(self.token_expires.map_or(renew_by, |at| at.min(renew_by)));
    }

    fn on_exit(&mut self, now: Duration, code: Option<i32>) {
        match self.phase {
            Phase::ShuttingDown { .. } => self.phase = Phase::Stopped,
            Phase::PlannedRestart { .. } => self.begin_spawn(),
            Phase::ClosingToRest { .. } if self.waking => self.begin_spawn(),
            Phase::ClosingToRest { .. } => self.phase = Phase::Resting,
            Phase::Spawning
            | Phase::AwaitingReady { .. }
            | Phase::CdmUnavailable(_)
            | Phase::Configuring { .. }
            | Phase::Ready => match code {
                Some(4) => self.phase = Phase::Unavailable(UnavailableReason::BadDataDir),
                Some(5) => self.phase = Phase::Unavailable(UnavailableReason::AnotherInstance),
                _ => self.process_failure(now),
            },
            // A late exit of a process we already killed.
            Phase::Stopped | Phase::Resting | Phase::Backoff { .. } | Phase::Unavailable(_) => {}
        }
    }

    fn on_tick(&mut self, now: Duration) {
        match self.phase {
            Phase::Backoff { until } if now >= until => self.begin_spawn(),
            Phase::Unavailable(_) if self.retry_at.is_some_and(|at| now >= at) => {
                self.auto_retry();
            }
            Phase::AwaitingReady { deadline } | Phase::Configuring { deadline }
                if now >= deadline =>
            {
                self.process_failure(now)
            }
            Phase::PlannedRestart { deadline }
            | Phase::ClosingToRest { deadline }
            | Phase::ShuttingDown { deadline }
                if now >= deadline =>
            {
                // The helper ignored the closed pipe. The supervisor reports the exit after the kill.
                self.out.push(Action::Kill);
                let deadline = now + self.policy.shutdown_grace;
                self.phase = match self.phase {
                    Phase::PlannedRestart { .. } => Phase::PlannedRestart { deadline },
                    Phase::ClosingToRest { .. } => Phase::ClosingToRest { deadline },
                    _ => Phase::ShuttingDown { deadline },
                };
            }
            Phase::Ready => {
                if let Some(expires) = self.token_expires {
                    self.renew_token(now, expires);
                    if self.phase != Phase::Ready {
                        return;
                    }
                }
                self.check_silence(now);
            }
            _ => {}
        }
    }

    fn on_event(&mut self, now: Duration, event: Event) {
        match &event {
            Event::State(s) => {
                let was_idle = settled_idle(self.playback);
                self.playback = s.playback;
                self.idle_since = if !settled_idle(s.playback) {
                    None
                } else if was_idle {
                    self.idle_since.or(Some(now))
                } else {
                    Some(now)
                };
            }
            Event::Time(t) => {
                self.seconds = t.seconds;
                self.follow_time(now, t.seconds);
            }
            Event::Queue(q) if !q.items.is_empty() => {
                self.queue_ids = q.items.iter().map(|i| i.id.clone()).collect();
                self.queue_index = q.index;
            }
            // The running player cleared its queue: that is the truth now. Only while the helper is starting or recovering
            // is an empty queue just a fresh page that has not been given ours yet.
            Event::Queue(_) if self.phase == Phase::Ready => {
                self.queue_ids.clear();
                self.queue_index = -1;
            }
            Event::NowPlaying(NowPlaying::Item(track)) => self.on_track(now, &track.id),
            Event::SignInWindow(window) => {
                self.drop_restart_wait(now);
                let open = *window == SignInWindow::Open;
                if std::mem::replace(&mut self.window_open, open) && !open {
                    // Somebody was just busy with it: idle has to hold again.
                    self.idle_since = self.idle_since.map(|_| now);
                }
            }
            Event::AuthStatus(auth)
                if matches!(auth.state, AuthState::SignedOut | AuthState::Authorizing) =>
            {
                self.drop_restart_wait(now);
            }
            _ => {}
        }
        match (self.phase, &event) {
            (Phase::AwaitingReady { .. } | Phase::CdmUnavailable(_), Event::Ready(r)) => {
                if r.cdm == Cdm::Unavailable {
                    self.phase = Phase::CdmUnavailable(r.reason);
                } else if r.musickit == MusicKitState::Unavailable {
                    self.process_failure(now);
                } else if r.musickit == MusicKitState::Loaded {
                    self.phase = Phase::Configuring {
                        deadline: now + self.policy.configure_deadline,
                    };
                    self.out.push(Action::ConfigureWithFreshToken);
                }
            }
            (Phase::Configuring { .. }, Event::Token(token)) => {
                // MusicKit can have a different sign-in under another issuer. Recover before
                // forwarding the new account report or releasing any commands parked on wake.
                if self.token_origin.replace(token.origin) != Some(token.origin) && self.waking {
                    self.waking = false;
                    self.forget_resume();
                    self.target = None;
                }
                // The helper's own find replaces the token that was sent, and with it the expiry.
                if let Some(expires_in) = token.expires_in {
                    self.token_expires = Some(now + expires_in);
                }
            }
            (Phase::Configuring { .. }, Event::AuthStatus(a)) if a.configured => {
                self.phase = Phase::Ready;
                self.finish_recovery(now);
            }
            (Phase::Ready, Event::Ready(r)) if r.musickit == MusicKitState::Unavailable => {
                self.process_failure(now)
            }
            (
                Phase::Configuring { .. } | Phase::Ready | Phase::AwaitingReady { .. },
                Event::Error(e),
            ) => match e.code {
                ErrorCode::ConfigureFailed if matches!(self.phase, Phase::Configuring { .. }) => {
                    self.fail_final(UnavailableReason::ConfigureFailed)
                }
                ErrorCode::NoToken if matches!(self.phase, Phase::Configuring { .. }) => {
                    self.fail_final(UnavailableReason::TokenFailed);
                    self.plan_retry(now);
                }
                ErrorCode::TokenRejected if self.phase == Phase::Ready => {
                    self.on_token_rejected(now);
                }
                ErrorCode::PlayerCrashed | ErrorCode::PlayerLoadFailed => self.page_lost(now),
                ErrorCode::MusickitUnavailable => self.process_failure(now),
                _ => {}
            },
            _ => {}
        }
    }

    fn on_track(&mut self, now: Duration, id: &str) {
        let changed = self.current_track.as_deref() != Some(id);
        self.current_track = Some(id.to_owned());
        if changed && self.playback == Playback::Ended {
            // A new track after `ended` is the next track starting.
            self.playback = Playback::Loading;
            self.idle_since = None;
        }
        if let Some(restore) = self.restore.take() {
            // Only the restored track gets the seek and the play; any other track means the user moved on.
            if now <= restore.until && restore.target == id {
                if let Some(seconds) = restore.seek {
                    self.out.push(Action::Send(Command::Seek { seconds }));
                    // The fresh page reports its own position until the seek lands; those reports must not move the target.
                    self.seek_settle = Some((seconds, now + SEEK_SETTLE));
                }
                if restore.play {
                    self.out.push(Action::Send(Command::Play));
                }
            }
            return;
        }
        if !changed {
            return;
        }
        self.seconds = 0.0;
        // Track boundary after the soft margin: the cheapest moment for the planned restart, because nothing is cut off.
        if self.phase == Phase::Ready && self.past_soft_margin(now) {
            if let Some(i) = self.queue_ids.iter().position(|q| q == id) {
                self.queue_index = i32::try_from(i).unwrap_or(-1);
            }
            if wants_playback(self.playback) {
                self.mark_resume(now);
            }
            self.start_planned_restart(now);
        }
    }

    /// The helper recreates its page after a crash and announces `ready` again; we wait for it, configure and restore.
    fn page_lost(&mut self, now: Duration) {
        self.note_playing(now);
        self.page_recreations += 1;

        if self.page_recreations > self.policy.max_page_recreations {
            self.process_failure(now);
        } else {
            self.phase = Phase::AwaitingReady {
                deadline: now + self.policy.ready_deadline,
            };
        }
    }

    fn finish_recovery(&mut self, now: Duration) {
        // After a rest there is nothing to restore. What was asked for since then waits as commands of its own.
        let restore = self.configured_once && !std::mem::take(&mut self.waking);
        self.configured_once = true;
        self.announced = false;
        self.restart_at = None;
        self.ready_since.get_or_insert(now);
        if std::mem::take(&mut self.trial) {
            self.restarts = 0;
        }
        self.config_generation = self.config_generation.wrapping_add(1);
        self.fold_restore();
        // A new page starts at MusicKit's own volume: sync the desired level before any restore or play reaches it.
        if let Some(level) = self.volume {
            self.out.push(Action::Send(Command::Volume { level }));
        }
        // The same for the output device: it is set before anything can play.
        if let Some(output) = self.output.clone() {
            self.out.push(Action::Send(Command::Output(output)));
        }
        // A seek sent to the previous page is no guide to this one's reports.
        self.seek_settle = None;
        self.idle_since = settled_idle(self.playback).then_some(now);
        let since = self.resume_since.take();
        let play = std::mem::take(&mut self.resume_playing)
            && since.is_some_and(|s| now.saturating_sub(s) <= RESUME_MAX_AGE);
        let carried = self.carry_seek.take();
        if let (true, Some(target)) = (restore, self.target.as_ref()) {
            // Restore from the queue owner: its one track, at its position, played only if it still wants it playing.
            self.out.push(Action::Send(Command::SetQueue {
                ids: vec![target.id.clone()],
                start_index: None,
            }));
            self.restore = Some(Restore {
                target: target.id.clone(),
                seek: carried.or_else(|| (target.position_s >= 1.0).then_some(target.position_s)),
                play: play && target.playing,
                since,
                until: now + RESTORE_WINDOW,
            });
        } else if restore && !self.queue_ids.is_empty() {
            let start_index = u32::try_from(self.queue_index)
                .ok()
                .filter(|i| (*i as usize) < self.queue_ids.len());
            let target = self.queue_ids[start_index.unwrap_or(0) as usize].clone();
            self.out.push(Action::Send(Command::SetQueue {
                ids: self.queue_ids.clone(),
                start_index,
            }));
            self.restore = Some(Restore {
                target,
                seek: carried.or_else(|| (self.seconds >= 1.0).then_some(self.seconds)),
                play,
                since,
                until: now + RESTORE_WINDOW,
            });
        }
    }
}
