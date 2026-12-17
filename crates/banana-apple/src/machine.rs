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
//!   `musickit: unavailable` the process is restarted with backoff, up to `max_restarts` times per session, then the session
//!   becomes [`Status::Unavailable`] until the user retries;
//! * exit code 4 (bad data dir) and 5 (another instance) and a failed configure or token mint are final until retry;
//! * the token is renewed by a planned restart while playback is idle, before it expires. Past the soft margin while music is
//!   playing, the restart waits for the next track boundary; only the hard margin interrupts a track (that gap is accepted);
//! * a restart or crash while music was playing restores the queue and position, then sends `play`. A restart while paused or
//!   idle never starts playback.

use crate::protocol::{
    Cdm, CdmReason, Command, ErrorCode, Event, MusicKitState, NowPlaying, Playback,
};
use std::collections::VecDeque;
use std::time::Duration;

/// How long after a recovery the helper has to report the restored track; later reports are not ours to resume.
const RESTORE_WINDOW: Duration = Duration::from_secs(30);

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
}

/// What the rest of the app may show. The supervisor publishes it whenever it changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Stopped,
    Starting,
    CdmUnavailable(Option<CdmReason>),
    Ready,
    Recovering,
    ShuttingDown,
    Unavailable(UnavailableReason),
}

#[derive(Clone, Debug)]
pub enum Input {
    Start,
    Spawned,
    SpawnFailed,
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
    Shutdown,
}

#[derive(Clone, Debug)]
pub enum Action {
    Spawn,
    /// Supervisor mints a token, sends `configure`, then reports `TokenIssued` or `TokenFailed`.
    ConfigureWithFreshToken,
    Send(Command),
    CloseStdin,
    Kill,
    Status(Status),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Stopped,
    Spawning,
    AwaitingReady { deadline: Duration },
    CdmUnavailable(Option<CdmReason>),
    Configuring { deadline: Duration },
    Ready,
    Backoff { until: Duration },
    PlannedRestart { deadline: Duration },
    ShuttingDown { deadline: Duration },
    Unavailable(UnavailableReason),
}

#[derive(Debug)]
pub struct Machine {
    policy: Policy,
    phase: Phase,
    published: Status,
    restarts: u32,
    page_recreations: u32,
    /// When each recent malformed line arrived, oldest first, limited to the policy window.
    malformed: VecDeque<Duration>,
    /// Music was playing when the helper was lost or replaced: resume it once the queue is restored.
    resume_playing: bool,
    restore: Option<Restore>,
    /// Id of the track the player last reported, to see a track boundary.
    current_track: Option<String>,
    /// The helper was fully configured at some point, so a restart is a recovery.
    configured_once: bool,
    token_expires: Option<Duration>,
    playback: Playback,
    queue_ids: Vec<String>,
    queue_index: i32,
    seconds: f64,
    out: Vec<Action>,
}

/// What to do when the restored queue reports its first track.
#[derive(Debug)]
struct Restore {
    seek: Option<f64>,
    play: bool,
    until: Duration,
}

impl Machine {
    pub fn new(policy: Policy) -> Self {
        Self {
            policy,
            phase: Phase::Stopped,
            published: Status::Stopped,
            restarts: 0,
            page_recreations: 0,
            malformed: VecDeque::new(),
            resume_playing: false,
            restore: None,
            current_track: None,
            configured_once: false,
            token_expires: None,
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
            _ if self.configured_once => Status::Recovering,
            _ => Status::Starting,
        }
    }

    /// User commands go to the helper only while it is configured and healthy.
    pub fn accepts_commands(&self) -> bool {
        self.phase == Phase::Ready
    }

    pub fn restarts(&self) -> u32 {
        self.restarts
    }

    /// The next moment `Input::Tick` matters, so the supervisor can sleep until then.
    pub fn next_deadline(&self, now: Duration) -> Option<Duration> {
        match self.phase {
            Phase::AwaitingReady { deadline }
            | Phase::Configuring { deadline }
            | Phase::PlannedRestart { deadline }
            | Phase::ShuttingDown { deadline } => Some(deadline),
            Phase::Backoff { until } => Some(until),
            Phase::Ready => self.token_expires.map(|expires| {
                let idle_at = expires.saturating_sub(self.policy.token_refresh_margin);
                let hard_at = expires.saturating_sub(self.policy.token_hard_margin);
                if now < idle_at {
                    idle_at
                } else {
                    // Past the soft margin the restart waits for playback to go idle, so look again soon.
                    hard_at.min(now + Duration::from_secs(30))
                }
            }),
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
                }
            }
            Input::Tick => self.on_tick(now),
            Input::Retry => match self.phase {
                Phase::Unavailable(_) => {
                    self.restarts = 0;
                    self.page_recreations = 0;
                    // A manual retry starts clean: it never resumes music from before the failure.
                    self.resume_playing = false;
                    self.begin_spawn();
                }
                Phase::CdmUnavailable(_) => {
                    self.out.push(Action::Send(Command::RetryCdm));
                    self.phase = Phase::AwaitingReady {
                        deadline: now + self.policy.ready_deadline,
                    };
                }
                _ => {}
            },
            Input::Shutdown => match self.phase {
                Phase::Spawning
                | Phase::AwaitingReady { .. }
                | Phase::CdmUnavailable(_)
                | Phase::Configuring { .. }
                | Phase::Ready
                | Phase::PlannedRestart { .. } => {
                    self.out.push(Action::CloseStdin);
                    self.phase = Phase::ShuttingDown {
                        deadline: now + self.policy.shutdown_grace,
                    };
                }
                Phase::Backoff { .. } | Phase::Unavailable(_) => self.phase = Phase::Stopped,
                Phase::ShuttingDown { .. } | Phase::Stopped => {}
            },
        }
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
        self.malformed.clear();
        self.page_recreations = 0;
        self.playback = Playback::Idle;
        self.restore = None;
        self.out.push(Action::Spawn);
    }

    /// Remembers that music was playing when the helper is about to be lost. Called before the state is reset or overwritten;
    /// the flag only ever turns on here and is consumed by `finish_recovery`.
    fn note_playing(&mut self) {
        if self.configured_once && !self.playback.is_idle() {
            self.resume_playing = true;
        }
    }

    /// The first (soft) renewal moment has passed: wait for playback to go idle or a track boundary.
    fn past_soft_margin(&self, now: Duration) -> bool {
        self.token_expires
            .is_some_and(|e| now >= e.saturating_sub(self.policy.token_refresh_margin))
    }

    fn start_planned_restart(&mut self, now: Duration) {
        self.out.push(Action::CloseStdin);
        self.phase = Phase::PlannedRestart {
            deadline: now + self.policy.shutdown_grace,
        };
    }

    /// The helper must be replaced: restart after backoff, or give up for this session.
    fn process_failure(&mut self, now: Duration) {
        self.note_playing();
        self.out.push(Action::Kill);
        self.restarts += 1;
        if self.restarts > self.policy.max_restarts {
            self.phase = Phase::Unavailable(UnavailableReason::HelperFailing);
        } else {
            self.phase = Phase::Backoff {
                until: now + Policy::backoff(self.restarts),
            };
        }
    }

    fn fail_final(&mut self, reason: UnavailableReason) {
        self.out.push(Action::Kill);
        self.phase = Phase::Unavailable(reason);
    }

    fn on_exit(&mut self, now: Duration, code: Option<i32>) {
        match self.phase {
            Phase::ShuttingDown { .. } => self.phase = Phase::Stopped,
            Phase::PlannedRestart { .. } => self.begin_spawn(),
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
            Phase::Stopped | Phase::Backoff { .. } | Phase::Unavailable(_) => {}
        }
    }

    fn on_tick(&mut self, now: Duration) {
        match self.phase {
            Phase::Backoff { until } if now >= until => self.begin_spawn(),
            Phase::AwaitingReady { deadline } | Phase::Configuring { deadline }
                if now >= deadline =>
            {
                self.process_failure(now)
            }
            Phase::PlannedRestart { deadline } | Phase::ShuttingDown { deadline }
                if now >= deadline =>
            {
                // The helper ignored the closed pipe. The supervisor reports the exit after the kill.
                self.out.push(Action::Kill);
                let deadline = now + self.policy.shutdown_grace;
                self.phase = match self.phase {
                    Phase::PlannedRestart { .. } => Phase::PlannedRestart { deadline },
                    _ => Phase::ShuttingDown { deadline },
                };
            }
            Phase::Ready => {
                if let Some(expires) = self.token_expires {
                    let idle_at = expires.saturating_sub(self.policy.token_refresh_margin);
                    let hard_at = expires.saturating_sub(self.policy.token_hard_margin);
                    if (now >= idle_at && self.playback.is_idle()) || now >= hard_at {
                        self.note_playing();
                        self.start_planned_restart(now);
                    }
                }
            }
            _ => {}
        }
    }

    fn on_event(&mut self, now: Duration, event: Event) {
        match &event {
            Event::State(s) => self.playback = s.playback,
            Event::Time(t) => self.seconds = t.seconds,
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
        if let Some(restore) = self.restore.take() {
            if now <= restore.until {
                if let Some(seconds) = restore.seek {
                    self.out.push(Action::Send(Command::Seek { seconds }));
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
            if !matches!(
                self.playback,
                Playback::Idle | Playback::Paused | Playback::Stopped
            ) {
                self.resume_playing = true;
            }
            self.start_planned_restart(now);
        }
    }

    /// The helper recreates its page after a crash and announces `ready` again; we wait for it, configure and restore.
    fn page_lost(&mut self, now: Duration) {
        self.note_playing();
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
        let restore = self.configured_once;
        self.configured_once = true;
        let play = std::mem::take(&mut self.resume_playing);
        self.restore = None;
        if restore && !self.queue_ids.is_empty() {
            let start_index = u32::try_from(self.queue_index)
                .ok()
                .filter(|i| (*i as usize) < self.queue_ids.len());
            self.out.push(Action::Send(Command::SetQueue {
                ids: self.queue_ids.clone(),
                start_index,
            }));
            self.restore = Some(Restore {
                seek: (self.seconds >= 1.0).then_some(self.seconds),
                play,
                until: now + RESTORE_WINDOW,
            });
        }
    }
}
