//! The supervisor thread: owns the helper process, drives the [`Machine`] and carries out its actions.
//!
//! One thread, one channel. Reader threads of the current process generation, the public [`Handle`] and the clock all feed the
//! same loop, so the machine is only ever touched from here. Output goes out as [`Notice`]s on a bounded channel; a slow
//! consumer loses notices rather than stalling the helper, and the latest status is always available from [`Handle::status`].
//!
//! The developer token never leaves this file: the machine asks for `ConfigureWithFreshToken`, [`TokenSource::mint`] returns a
//! [`Secret`], and it lives only inside the encoded `configure` line, which is zeroised after it is written.

use crate::integrity::HeldFiles;
use crate::machine::{Action, Input, Machine, Policy, Status, UserTransport};
use crate::process::{HelperProcess, STDERR_PREFIX, SendError, Sink, SpawnError, SpawnSpec, Wire};
use crate::protocol::{Command, ErrorCode, Event, ProtocolError, Received, RestoreTarget};
use banana_core::secret::Secret;
use banana_core::sound::same_level;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const NOTICE_QUEUE: usize = 1024;
/// Serial transport commands the host lets wait on one helper run. The helper's own limit is 32 (`busy`); staying far below
/// it means the helper never has to refuse in normal use. `pause` is never refused by this limit.
const MAX_IN_FLIGHT: usize = 8;
/// A serial command that has had no visible effect for this long no longer counts as in flight: the helper gives up on a
/// command after 15 seconds, and so does the host.
#[cfg(not(test))]
const IN_FLIGHT_EXPIRY: Duration = Duration::from_secs(15);
/// How many failed or unconfirmed tries a volume level gets on one page before playback stops waiting for it.
const VOLUME_ATTEMPTS: u32 = 3;
/// How long one volume write may stay unconfirmed before it is retried or counted as failed. The real renderer answers a
/// volume change with a state report right away, so this is well below the generic serial command expiry; together with
/// the failed-try limit, it keeps a held first or restored play well inside the engine's start deadline.
const VOLUME_CONFIRM_TIMEOUT: Duration = Duration::from_secs(5);
/// Lines kept in the local diagnostics buffer.
const DIAGNOSTIC_RING: usize = 100;
const POLL: Duration = Duration::from_millis(50);
/// The same while the helper runs and nothing is waited for. Its messages and the end of its output wake the loop at once.
const QUIET_POLL: Duration = Duration::from_millis(250);
/// Commands kept for a resting helper. The catalog has four requests at most, the engine sends a handful.
const MAX_PARKED: usize = 32;
/// Ids at or above this belong to the supervisor (`configure`, queue restore, `retryCdm`); callers get the ids below it.
const INTERNAL_ID_BASE: u32 = 0x8000_0000;

/// Whether this id belongs to a command of the supervisor itself. The only one of those that an `authStatus` names is the
/// question to a silent helper, `getState`.
pub fn is_supervisor_id(id: u32) -> bool {
    id >= INTERNAL_ID_BASE
}

/// How long to wait before retrying a volume write that was refused as busy or could not be written.
const VOLUME_RETRY: Duration = Duration::from_millis(100);

/// Worst-case time from the first unconfirmed volume write on a page until a play held behind the volume gate is
/// released: every attempt may wait out the volume confirm timeout, the retry pauses between them, and one supervisor
/// poll may pass before the release is flushed. The engine's start deadline must leave the helper time to start after
/// this. With the production values it is 15.25 seconds.
pub fn volume_gate_release_budget() -> Duration {
    VOLUME_CONFIRM_TIMEOUT
        .saturating_mul(VOLUME_ATTEMPTS)
        .saturating_add(VOLUME_RETRY.saturating_mul(VOLUME_ATTEMPTS.saturating_sub(1)))
        .saturating_add(POLL)
}

/// A fresh Apple Music developer token and how long it stays valid.
#[derive(Debug)]
pub struct IssuedToken {
    pub token: Secret,
    pub expires_in: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TokenError;

/// Mints the host's own developer tokens. Called on the supervisor thread, so it should return promptly. The helper prefers the
/// token of Apple's web player, so a minting failure only means that there is no fallback for it.
pub trait TokenSource: Send + 'static {
    fn mint(&mut self) -> Result<IssuedToken, TokenError>;
}

#[derive(Clone, Debug)]
pub struct SupervisorConfig {
    pub spec: SpawnSpec,
    pub policy: Policy,
    pub app_name: String,
    pub app_build: String,
    /// Test builds only: how long a serial command may show no visible effect before it expires.
    #[cfg(test)]
    pub in_flight_expiry: Duration,
}

/// A transport command waiting for the page's volume write to settle before it may reach the helper.
#[derive(Debug)]
enum Held {
    /// A user's play, already accepted with its id: it enters the in-flight accounting when it is written.
    UserPlay {
        id: u32,
        command: crate::protocol::EncodedCommand,
    },
    /// The machine's play for a first selection or a restore; it gets its internal id when it is written.
    Play,
}

/// Why a command was not delivered to the helper.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropReason {
    /// The helper is not configured and healthy right now.
    NotReady,
    /// The write queue to the helper is full or closed.
    Unwritable,
    /// Too many transport commands are waiting on the helper, or it answered `busy`. Never retried automatically.
    Busy,
}

#[derive(Clone, Debug)]
pub enum Notice {
    Status(Status),
    Event(Received),
    Dropped {
        id: u32,
        reason: DropReason,
    },
    /// The helper is restarted soon to renew its token. What still has to be read from this one is asked for now.
    RestartSoon,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum StartError {
    #[error("the Apple Music helper is not enabled in this build")]
    Disabled,
    #[error("could not start the supervisor thread")]
    Thread,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum CommandError {
    #[error("this command is sent by the supervisor only")]
    Reserved,
    #[error(transparent)]
    Invalid(#[from] ProtocolError),
    #[error("the supervisor has stopped")]
    Stopped,
}

enum Msg {
    User {
        id: u32,
        command: crate::protocol::EncodedCommand,
        /// A user transport command: it cancels a restore that is still pending, in part or in full.
        transport: Option<UserTransport>,
        /// A command the helper runs in its ordered queue: it counts towards the in-flight limit.
        serial: bool,
        /// The requested helper level when this is a `volume` command; that level is kept and synced on every page.
        volume: Option<f64>,
        output: Option<banana_playback::WebOutput>,
        /// The volume, the output or the equalizer: worth no helper of its own.
        setting: bool,
        /// A sign-out drops any playback command still waiting for the helper to wake or for volume to settle.
        sign_out: bool,
    },
    /// See [`Commander::rest_after`].
    RestAfter(Option<Duration>),
    RestoreTarget(Option<RestoreTarget>),
    Retry,
    Shutdown,
    Helper(u64, Wire),
}

pub struct Handle {
    commander: Commander,
    notices: Receiver<Notice>,
    spawned: Arc<AtomicU32>,
    diagnostics: Arc<Mutex<VecDeque<String>>>,
    thread: Option<JoinHandle<()>>,
    /// How often the supervisor thread woke up.
    #[cfg(test)]
    pub(crate) looks: Arc<AtomicU32>,
}

/// The send-only part of a [`Handle`]: commands, the restore target and retry, from any thread. Cloning it is cheap. The
/// notices stay with the `Handle`, so one thread can drain them while others send. Every command still goes through the
/// one supervisor thread, so the in-flight accounting sees them all in order.
#[derive(Clone)]
pub struct Commander {
    tx: Sender<Msg>,
    status: Arc<Mutex<Status>>,
    next_id: Arc<AtomicU32>,
}

impl std::fmt::Debug for Commander {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Commander")
            .field("status", &self.status())
            .finish_non_exhaustive()
    }
}

impl Commander {
    pub fn status(&self) -> Status {
        self.status.lock().map_or(Status::Stopped, |s| *s)
    }

    /// Validates a command and queues it. Returns the id the helper echoes as `replyTo`. Delivery is decided on the supervisor
    /// thread: a command that cannot be delivered comes back as [`Notice::Dropped`].
    pub fn send(&self, command: &Command) -> Result<u32, CommandError> {
        if matches!(command, Command::Configure { .. }) {
            return Err(CommandError::Reserved);
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed) % INTERNAL_ID_BASE;
        let encoded = command.encode(id)?;
        let volume = match command {
            Command::Volume { level } => Some(*level),
            _ => None,
        };
        self.tx
            .send(Msg::User {
                id,
                command: encoded,
                transport: UserTransport::of(command),
                serial: command.is_serial(),
                volume,
                output: match command {
                    Command::Output(output) => Some(output.clone()),
                    _ => None,
                },
                setting: matches!(
                    command,
                    Command::Volume { .. } | Command::Output(_) | Command::Equalizer { .. }
                ),
                sign_out: matches!(command, Command::SignOut),
            })
            .map_err(|_| CommandError::Stopped)?;
        Ok(id)
    }

    /// Lets the helper rest once this much time has passed since now and since the last command. `None` means that somebody
    /// needs it, or soon will: a resting helper starts at once. It also starts for any command that is not a setting, and that
    /// command waits for it.
    pub fn rest_after(&self, idle: Option<Duration>) {
        let _ = self.tx.send(Msg::RestAfter(idle));
    }

    /// See [`Handle::set_restore_target`].
    pub fn set_restore_target(&self, target: Option<RestoreTarget>) -> Result<(), CommandError> {
        if let Some(t) = &target {
            t.validate()?;
        }
        self.tx
            .send(Msg::RestoreTarget(target))
            .map_err(|_| CommandError::Stopped)
    }

    /// Leave `Unavailable` (restart the helper) or ask the helper to re-check Widevine.
    pub fn retry(&self) {
        let _ = self.tx.send(Msg::Retry);
    }
}

impl std::fmt::Debug for Handle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Handle")
            .field("status", &self.status())
            .finish_non_exhaustive()
    }
}

impl Handle {
    pub fn status(&self) -> Status {
        self.commander.status()
    }

    /// A send-only part for other threads. See [`Commander`].
    pub fn sender(&self) -> Commander {
        self.commander.clone()
    }

    pub fn notices(&self) -> &Receiver<Notice> {
        &self.notices
    }

    /// The notices for a thread of their own, which can then wait for them without holding the handle. [`Handle::notices`]
    /// gives nothing after this.
    pub fn take_notices(&mut self) -> Receiver<Notice> {
        std::mem::replace(&mut self.notices, mpsc::channel().1)
    }

    /// How many helper processes this supervisor has started so far.
    pub fn processes_started(&self) -> u32 {
        self.spawned.load(Ordering::Relaxed)
    }

    /// Recent diagnostics about abnormal helper exits, oldest first: the end of the helper's stderr after control and bidi
    /// characters are replaced and credential-shaped lines are filtered, every line prefixed. For the host's local log only;
    /// it is never part of a [`Notice`] and must not be sent anywhere.
    pub fn diagnostics(&self) -> Vec<String> {
        self.diagnostics
            .lock()
            .map(|d| d.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// Validates a command and queues it. Returns the id the helper echoes as `replyTo`. Delivery is decided on the supervisor
    /// thread: a command that cannot be delivered comes back as [`Notice::Dropped`].
    pub fn send(&self, command: &Command) -> Result<u32, CommandError> {
        self.commander.send(command)
    }

    /// Tells the supervisor where the queue owner says the music is. After a helper restart or a page crash the music is
    /// restored from this track and position, and played again only if `playing` is set. `None` goes back to the supervisor's
    /// own mirror of the helper's events.
    ///
    /// Between calls the supervisor keeps the target current itself: `playing` follows every user `play` and `pause` sent
    /// through [`Handle::send`], also one dropped because the helper was not ready, and the position follows user seeks and
    /// the ready helper's `time` reports while it plays the target's track. Set a new target when the track changes, and
    /// whenever the owner's own state changes in a way the helper does not report.
    pub fn set_restore_target(&self, target: Option<RestoreTarget>) -> Result<(), CommandError> {
        self.commander.set_restore_target(target)
    }

    /// Leave `Unavailable` (restart the helper) or ask the helper to re-check Widevine.
    pub fn retry(&self) {
        self.commander.retry();
    }

    /// Closes the helper's stdin, waits a short grace, kills it and waits for the supervisor thread to end. A [`Commander`]
    /// that outlives the `Handle` then gets [`CommandError::Stopped`].
    pub fn shutdown(mut self) {
        let _ = self.commander.tx.send(Msg::Shutdown);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = self.commander.tx.send(Msg::Shutdown);
    }
}

/// Starts the supervisor. Refuses while [`crate::APPLE_HOST_ENABLED`] is `false`.
pub fn start(config: SupervisorConfig, tokens: impl TokenSource) -> Result<Handle, StartError> {
    if !crate::APPLE_HOST_ENABLED {
        return Err(StartError::Disabled);
    }
    launch(build(config, tokens))
}

/// Test builds only: run the supervisor, and let it start the helper, while the gate is closed.
#[cfg(test)]
pub(crate) fn start_unchecked(
    config: SupervisorConfig,
    tokens: impl TokenSource,
) -> Result<Handle, StartError> {
    let (mut core, handle) = build(config, tokens);
    core.ungated = true;
    launch((core, handle))
}

fn build<T: TokenSource>(config: SupervisorConfig, tokens: T) -> (Core<T>, Handle) {
    let (tx, rx) = mpsc::channel();
    let (notice_tx, notices) = mpsc::sync_channel(NOTICE_QUEUE);
    let status = Arc::new(Mutex::new(Status::Stopped));
    let spawned = Arc::new(AtomicU32::new(0));
    let diagnostics = Arc::new(Mutex::new(VecDeque::new()));
    let core = Core {
        machine: Machine::new(config.policy.clone()),
        config,
        tokens,
        rx,
        tx: tx.clone(),
        notices: notice_tx,
        status: Arc::clone(&status),
        spawned: Arc::clone(&spawned),
        diagnostics: Arc::clone(&diagnostics),
        process: None,
        stdout_closed: false,
        files: HeldFiles::default(),
        generation: 0,
        internal_id: INTERNAL_ID_BASE,
        started: Instant::now(),
        in_flight: VecDeque::new(),
        reported_volume: None,
        volume_in_flight: None,
        volume_retry_at: None,
        volume_generation: 0,
        volume_failures: 0,
        volume_given_up: false,
        volume_ids: VecDeque::new(),
        held: VecDeque::new(),
        parked: VecDeque::new(),
        rest_after: None,
        needed_at: Instant::now(),
        #[cfg(test)]
        ungated: false,
        #[cfg(test)]
        looks: Arc::default(),
    };
    let handle = Handle {
        commander: Commander {
            tx,
            status,
            next_id: Arc::new(AtomicU32::new(1)),
        },
        notices,
        spawned,
        diagnostics,
        thread: None,
        #[cfg(test)]
        looks: Arc::clone(&core.looks),
    };
    (core, handle)
}

fn launch<T: TokenSource>((mut core, mut handle): (Core<T>, Handle)) -> Result<Handle, StartError> {
    let thread = std::thread::Builder::new()
        .name("apple-supervisor".into())
        .spawn(move || core.run())
        .map_err(|_| StartError::Thread)?;
    handle.thread = Some(thread);
    Ok(handle)
}

struct Core<T: TokenSource> {
    config: SupervisorConfig,
    machine: Machine,
    tokens: T,
    rx: Receiver<Msg>,
    tx: Sender<Msg>,
    notices: SyncSender<Notice>,
    status: Arc<Mutex<Status>>,
    spawned: Arc<AtomicU32>,
    diagnostics: Arc<Mutex<VecDeque<String>>>,
    process: Option<HelperProcess>,
    /// The process closed its output.
    stdout_closed: bool,
    /// The packaged helper's files, open from their check until the supervisor ends, so that a restart does not have to read
    /// them again.
    files: HeldFiles,
    generation: u64,
    internal_id: u32,
    started: Instant,
    /// Serial commands sent to this helper run that have shown no effect yet, oldest first.
    in_flight: VecDeque<(u32, Instant)>,
    /// Volume the current configured page last reported in a state event.
    reported_volume: Option<f64>,
    /// Volume command written to the current page and not yet confirmed by that page's state report: id, level, sent at.
    volume_in_flight: Option<(u32, f64, Instant)>,
    /// Earliest time a pending volume write may be tried again after a busy or failed attempt.
    volume_retry_at: Option<Instant>,
    /// Configure generation the volume fields above describe; a new page resets them.
    volume_generation: u64,
    /// Failed or unconfirmed volume writes for the current desired level on this page.
    volume_failures: u32,
    /// The current page gave up on applying the desired level after [`VOLUME_ATTEMPTS`] failures, so play is not held.
    volume_given_up: bool,
    /// Recently sent volume command ids (bounded), so a correlated error settles the volume write, not playback.
    volume_ids: VecDeque<u32>,
    /// Plays waiting for the page's volume to settle: user plays and machine plays, in arrival order.
    held: VecDeque<Held>,
    /// Commands for a resting helper, in arrival order. They go out once it is ready, or are dropped like any other command
    /// when it does not come back.
    parked: VecDeque<Msg>,
    /// See [`Commander::rest_after`], and when a command or a change of it last came.
    rest_after: Option<Duration>,
    needed_at: Instant,
    /// Test builds only: start the helper even though the gate is closed.
    #[cfg(test)]
    ungated: bool,
    #[cfg(test)]
    looks: Arc<AtomicU32>,
}

impl<T: TokenSource> Core<T> {
    fn now(&self) -> Duration {
        self.started.elapsed()
    }

    fn run(&mut self) {
        self.drive(Input::Start);
        loop {
            #[cfg(test)]
            self.looks.fetch_add(1, Ordering::Relaxed);
            let now = self.now();
            let mut wait = Duration::from_secs(1);
            if self.process.is_some() {
                wait = if self.quiet() { QUIET_POLL } else { POLL };
            }
            if let Some(d) = self.machine.next_deadline(now) {
                wait = wait.min(d.saturating_sub(now));
            }
            match self.rx.recv_timeout(wait) {
                Ok(msg) => self.on_msg(msg),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => self.drive(Input::Shutdown),
            }
            if let Some(code) = self
                .process
                .as_mut()
                .and_then(|p| p.try_exit().ok().flatten())
            {
                self.record_exit(code);
                self.process = None;
                self.drive(Input::Exited(code));
            }
            self.drive(Input::Tick);
            self.rest_when_due();
            self.send_parked();
            self.expire_in_flight();
            self.pump_volume();
            self.pump_held();
            if self.machine.status() == Status::Stopped {
                break;
            }
        }
        self.process = None;
    }

    fn rest_when_due(&mut self) {
        let due = self
            .rest_after
            .is_some_and(|idle| self.needed_at.elapsed() >= idle);
        if due && self.in_flight.is_empty() && self.held.is_empty() && self.machine.can_rest() {
            self.drive(Input::Rest);
        }
    }

    fn send_parked(&mut self) {
        while self.machine.status() != Status::Resting
            && let Some(msg) = self.parked.pop_front()
        {
            self.on_msg(msg);
        }
    }

    /// Whether only a message or a deadline of the machine can bring the next thing to do.
    fn quiet(&self) -> bool {
        self.machine.status() == Status::Ready
            && !self.stdout_closed
            && self.in_flight.is_empty()
            && self.held.is_empty()
            && self.volume_in_flight.is_none()
            && self.volume_retry_at.is_none()
    }

    fn on_msg(&mut self, msg: Msg) {
        match msg {
            Msg::RestAfter(idle) => {
                self.rest_after = idle;
                self.needed_at = Instant::now();
                if idle.is_none() {
                    self.drive(Input::Wake);
                }
            }
            Msg::User {
                id,
                command,
                transport,
                serial,
                volume,
                output,
                setting,
                sign_out,
            } => {
                if sign_out {
                    self.drop_pending_playback();
                    self.drive(Input::UserTransport(UserTransport::Pause));
                }
                if !setting
                    && self.machine.status() == Status::Resting
                    && self.parked.len() < MAX_PARKED
                {
                    self.needed_at = Instant::now();
                    self.parked.push_back(Msg::User {
                        id,
                        command,
                        transport,
                        serial,
                        volume,
                        output,
                        setting,
                        sign_out,
                    });
                    self.drive(Input::Wake);
                    return;
                }
                if !setting {
                    self.needed_at = Instant::now();
                }
                self.expire_in_flight();
                if let Some(output) = output {
                    // Kept also while the helper is not ready: configure sends it on the next page.
                    self.machine.set_output(output);
                }
                if let Some(level) = volume {
                    // Keep the newest level even while the helper is unavailable: configure sends it on the next page.
                    // A new request starts a fresh set of tries for that level.
                    self.machine.set_volume(level);
                    self.volume_in_flight = None;
                    self.volume_retry_at = None;
                    self.volume_failures = 0;
                    self.volume_given_up = false;
                }
                if setting && self.machine.status() == Status::Resting {
                    // The next page gets it: the volume and the output from the machine, the equalizer from its owner.
                    return;
                }
                let reason = if !self.machine.accepts_commands() {
                    Some(DropReason::NotReady)
                } else if serial
                    && transport != Some(UserTransport::Pause)
                    && self.in_flight.len() + self.held.len() >= MAX_IN_FLIGHT
                {
                    // Pause is exempt: stopping the audio never waits on this guess. It still counts as in flight, and the
                    // helper's own limit still applies to it. Plays held behind the volume gate count too, so repeated
                    // clicks during the gate cannot queue without limit.
                    Some(DropReason::Busy)
                } else {
                    None
                };
                if let Some(reason) = reason {
                    if volume.is_some() {
                        // Local backpressure only: the newest level is kept and tried again once there is room.
                        self.volume_retry_at = Some(Instant::now() + VOLUME_RETRY);
                    }
                    // A command that never reached the helper still says what the user wants for the next restore. A busy
                    // refusal leaves the music as it is, so it changes nothing.
                    if let (Some(kind), DropReason::NotReady | DropReason::Unwritable) =
                        (transport, reason)
                    {
                        self.drive(Input::UserTransportDropped(kind));
                    }
                    self.notify(Notice::Dropped { id, reason });
                } else {
                    if let Some(kind) = transport {
                        // The user's command is newer than a restore that is still waiting for its track.
                        self.drive(Input::UserTransport(kind));
                        if kind == UserTransport::Pause {
                            // Stopping the music cancels a first or restored play still waiting for volume.
                            self.cancel_held_play();
                        }
                    }
                    if transport == Some(UserTransport::Play) && self.volume_gate_pending() {
                        // The first play (or a play after pause) waits behind the page's required volume write.
                        self.held.push_back(Held::UserPlay { id, command });
                    } else {
                        match self.process.as_ref().map(|p| p.send(command)) {
                            Some(Ok(())) => {
                                if serial {
                                    self.in_flight.push_back((id, Instant::now()));
                                }
                                if let Some(level) = volume {
                                    self.volume_in_flight = Some((id, level, Instant::now()));
                                    self.remember_volume_id(id);
                                    self.volume_retry_at = None;
                                }
                            }
                            Some(Err(SendError::Closed | SendError::Busy)) | None => {
                                if volume.is_some() {
                                    self.volume_retry_at = Some(Instant::now() + VOLUME_RETRY);
                                }
                                if let Some(kind) = transport {
                                    self.drive(Input::UserTransportDropped(kind));
                                }
                                self.notify(Notice::Dropped {
                                    id,
                                    reason: DropReason::Unwritable,
                                });
                            }
                        }
                    }
                }
            }
            Msg::RestoreTarget(target) => {
                // The owner no longer wants this item playing (a pause or a stop): a play still waiting for volume is
                // stale even when the helper already reports Paused and the engine sent no Pause command.
                if target.as_ref().is_none_or(|target| !target.playing) {
                    self.cancel_held_play();
                }
                self.drive(Input::SetRestoreTarget(target));
            }
            Msg::Retry => self.drive(Input::Retry),
            Msg::Shutdown => self.drive(Input::Shutdown),
            Msg::Helper(generation, wire) if generation == self.generation => match wire {
                Wire::Event(received) => {
                    let reply = received.reply_to;
                    let volume_reply = reply.is_some_and(|id| self.take_volume_id(id));
                    let busy_reply = match (&received.event, reply) {
                        (Event::Error(e), Some(id)) if e.code == ErrorCode::Busy => Some(id),
                        _ => None,
                    };
                    let mut forward = true;
                    if let Some(id) = busy_reply.filter(|id| *id < INTERNAL_ID_BASE) {
                        // A user command the helper refused as busy becomes a dropped command, and is never sent again.
                        self.in_flight.retain(|(f, _)| *f != id);
                        if self
                            .volume_in_flight
                            .is_some_and(|(volume_id, _, _)| volume_id == id)
                        {
                            self.volume_in_flight = None;
                            self.note_volume_failure();
                        }
                        self.notify(Notice::Dropped {
                            id,
                            reason: DropReason::Busy,
                        });
                    } else if volume_reply && matches!(received.event, Event::Error(_)) {
                        // A correlated refusal or failure of a volume write settles that write: it is retried with the
                        // newest level, and it never becomes a playback failure.
                        forward = false;
                        if let Some(id) = reply {
                            self.in_flight.retain(|(f, _)| *f != id);
                        }
                        if self
                            .volume_in_flight
                            .is_some_and(|(volume_id, _, _)| Some(volume_id) == reply)
                        {
                            self.volume_in_flight = None;
                            self.note_volume_failure();
                        }
                    } else {
                        if busy_reply.is_some()
                            && let Some(id) = reply
                            && self
                                .volume_in_flight
                                .is_some_and(|(volume_id, _, _)| volume_id == id)
                        {
                            self.volume_in_flight = None;
                            self.note_volume_failure();
                        }
                        self.settle_in_flight(&received);
                        self.notify(Notice::Event(received.clone()));
                    }
                    let state_volume = match &received.event {
                        Event::State(state) => Some(state.volume),
                        _ => None,
                    };
                    if let Some(volume) = state_volume {
                        self.observe_volume(volume);
                    }
                    if forward {
                        self.drive(Input::Event(received.event));
                    }
                }
                Wire::Malformed => self.drive(Input::Malformed),
                // It ends any moment now.
                Wire::StdoutClosed => self.stdout_closed = true,
            },
            Msg::Helper(..) => {}
        }
    }

    /// An abnormal exit: keep the end of the helper's stderr for the local diagnostics.
    fn record_exit(&self, code: Option<i32>) {
        // A requested shutdown, and a planned restart (token renewal) that ends cleanly, are not abnormal exits.
        if self.machine.status() == Status::ShuttingDown
            || (self.machine.is_planned_restart() && code == Some(0))
        {
            return;
        }
        let Some(p) = &self.process else { return };
        let mut lines = p.stderr_tail_after_exit();
        if lines.is_empty() {
            return;
        }
        let exit = code.map_or_else(|| "no exit code".to_owned(), |c| format!("exit code {c}"));
        lines.insert(0, format!("{STDERR_PREFIX}ended with {exit}"));
        self.record_diagnostics(lines);
    }

    fn record_diagnostics(&self, lines: Vec<String>) {
        if let Ok(mut ring) = self.diagnostics.lock() {
            ring.extend(lines);
            let excess = ring.len().saturating_sub(DIAGNOSTIC_RING);
            ring.drain(..excess);
        }
    }

    fn in_flight_expiry(&self) -> Duration {
        #[cfg(test)]
        {
            self.config.in_flight_expiry
        }
        #[cfg(not(test))]
        {
            IN_FLIGHT_EXPIRY
        }
    }

    /// Drops serial commands that showed no visible effect for the expiry time. A volume write that never confirms also
    /// settles here, so a missing state report cannot leave playback waiting for it for ever.
    fn expire_in_flight(&mut self) {
        let now = Instant::now();
        let expiry = self.in_flight_expiry();
        while self
            .in_flight
            .front()
            .is_some_and(|(_, at)| now.duration_since(*at) >= expiry)
        {
            self.in_flight.pop_front();
        }
        let volume_expiry = expiry.min(VOLUME_CONFIRM_TIMEOUT);
        if self
            .volume_in_flight
            .is_some_and(|(_, _, at)| now.duration_since(at) >= volume_expiry)
        {
            self.volume_in_flight = None;
            self.note_volume_failure();
        }
    }

    /// A volume write was refused, failed, or expired without confirming: retry it after a short pause with the newest
    /// level, or stop waiting for it on this page after [`VOLUME_ATTEMPTS`] tries so a broken volume control never blocks
    /// playback for ever. A new user level or a fresh page resets the tries.
    fn note_volume_failure(&mut self) {
        self.volume_failures = self.volume_failures.saturating_add(1);
        if self.volume_failures >= VOLUME_ATTEMPTS {
            self.volume_given_up = true;
            self.volume_retry_at = None;
        } else {
            self.volume_retry_at = Some(Instant::now() + VOLUME_RETRY);
        }
    }

    fn remember_volume_id(&mut self, id: u32) {
        const VOLUME_ID_MEMORY: usize = 32;
        if self.volume_ids.len() >= VOLUME_ID_MEMORY {
            self.volume_ids.pop_front();
        }
        self.volume_ids.push_back(id);
    }

    fn take_volume_id(&mut self, id: u32) -> bool {
        let Some(index) = self.volume_ids.iter().position(|sent| *sent == id) else {
            return false;
        };
        self.volume_ids.remove(index);
        true
    }

    fn reported_matches(&self, level: f64) -> bool {
        self.reported_volume
            .is_some_and(|reported| same_level(reported, level))
    }

    /// A play must wait until the current page has the desired volume, unless that level is already reported, the page
    /// gave up after repeated failures, or there is no desired level to apply.
    fn volume_gate_pending(&self) -> bool {
        if self.machine.status() != Status::Ready || self.volume_given_up {
            return false;
        }
        let Some(level) = self.machine.volume() else {
            return false;
        };
        self.volume_in_flight.is_some() || !self.reported_matches(level)
    }

    fn cancel_held_play(&mut self) {
        // Everything held is a play, so a pause makes all of them stale.
        self.held.clear();
    }

    /// Drops parked transport commands and held plays so a sign-out never lets an earlier play start after it.
    fn drop_pending_playback(&mut self) {
        let mut kept = VecDeque::with_capacity(self.parked.len());
        while let Some(msg) = self.parked.pop_front() {
            match msg {
                Msg::User {
                    id,
                    transport: Some(_),
                    ..
                } => self.notify(Notice::Dropped {
                    id,
                    reason: DropReason::NotReady,
                }),
                other => kept.push_back(other),
            }
        }
        self.parked = kept;
        while let Some(item) = self.held.pop_front() {
            if let Held::UserPlay { id, .. } = item {
                self.notify(Notice::Dropped {
                    id,
                    reason: DropReason::NotReady,
                });
            }
        }
    }

    /// The helper gives no acknowledgement for a transport command, so a command counts as done when the helper reports its
    /// effect: an event that answers it, or the next state, now-playing or queue change (not `time`, which flows all the time).
    /// A command with no visible effect expires after [`IN_FLIGHT_EXPIRY`].
    fn settle_in_flight(&mut self, received: &Received) {
        if let Some(id) = received.reply_to {
            self.in_flight.retain(|(f, _)| *f != id);
        }
        if matches!(
            received.event,
            Event::State(_) | Event::NowPlaying(_) | Event::Queue(_)
        ) {
            self.in_flight.pop_front();
        }
    }

    fn notify(&self, notice: Notice) {
        let _ = self.notices.try_send(notice);
    }

    fn internal_id(&mut self) -> u32 {
        let id = self.internal_id;
        self.internal_id = INTERNAL_ID_BASE | (self.internal_id.wrapping_add(1) % INTERNAL_ID_BASE);
        id
    }

    /// The helper reported its current volume. A state equal to the page's in-flight volume confirms that write; the
    /// report belongs to the current configured page only. Confirmation clears the failed tries and wakes held plays.
    fn observe_volume(&mut self, volume: f64) {
        self.reported_volume = Some(volume);
        let matches_desired = self
            .machine
            .volume()
            .is_some_and(|level| same_level(level, volume));
        let confirmed = self
            .volume_in_flight
            .is_some_and(|(_, level, _)| same_level(level, volume));
        if !confirmed && !matches_desired {
            return;
        }
        if confirmed && let Some((id, _, _)) = self.volume_in_flight.take() {
            self.take_volume_id(id);
        }
        if matches_desired {
            self.volume_retry_at = None;
            self.volume_failures = 0;
            self.volume_given_up = false;
        }
    }

    /// A fresh configure is a fresh page with MusicKit's own starting volume: forget the previous page's report, failed
    /// tries, and any play still waiting for that page.
    fn sync_volume_page(&mut self) {
        let generation = self.machine.config_generation();
        if generation != self.volume_generation {
            self.volume_generation = generation;
            self.reported_volume = None;
            self.volume_in_flight = None;
            self.volume_retry_at = None;
            self.volume_failures = 0;
            self.volume_given_up = false;
            self.volume_ids.clear();
            self.held.clear();
        }
    }

    /// Retries a pending volume write after a busy, failed or expired attempt, keeping the latest desired level until the
    /// page confirms it. A successfully written command stays pending (in flight) until a matching state report arrives.
    fn pump_volume(&mut self) {
        if self.machine.status() != Status::Ready
            || self.volume_in_flight.is_some()
            || self.volume_given_up
        {
            return;
        }
        let Some(level) = self.machine.volume() else {
            return;
        };
        if self.reported_matches(level) {
            return;
        }
        if self.volume_retry_at.is_some_and(|at| Instant::now() < at) {
            return;
        }
        // Volume is serial too: do not push it past the supervisor's own in-flight limit; wait for room or expiry.
        if self.in_flight.len() >= MAX_IN_FLIGHT {
            return;
        }
        let id = self.internal_id();
        let command = Command::Volume { level };
        if let (Ok(encoded), Some(process)) = (command.encode(id), self.process.as_ref())
            && process.send(encoded).is_ok()
        {
            self.volume_in_flight = Some((id, level, Instant::now()));
            self.remember_volume_id(id);
            self.volume_retry_at = None;
        } else {
            self.volume_retry_at = Some(Instant::now() + VOLUME_RETRY);
        }
    }

    /// Writes plays that were waiting for the page's volume once it settled, in arrival order. A user play also needs a
    /// free in-flight slot before it goes out.
    fn pump_held(&mut self) {
        while !self.volume_gate_pending() {
            let Some(front) = self.held.front() else {
                break;
            };
            if matches!(front, Held::UserPlay { .. }) && self.in_flight.len() >= MAX_IN_FLIGHT {
                break;
            }
            let Some(item) = self.held.pop_front() else {
                break;
            };
            match item {
                Held::UserPlay { id, command } => {
                    match self.process.as_ref().map(|p| p.send(command)) {
                        Some(Ok(())) => self.in_flight.push_back((id, Instant::now())),
                        Some(Err(SendError::Closed | SendError::Busy)) | None => {
                            self.notify(Notice::Dropped {
                                id,
                                reason: DropReason::Unwritable,
                            });
                            self.drive(Input::UserTransportDropped(UserTransport::Play));
                        }
                    }
                }
                Held::Play => {
                    let id = self.internal_id();
                    if let (Ok(encoded), Some(p)) =
                        (Command::Play.encode(id), self.process.as_ref())
                    {
                        let _ = p.send(encoded);
                    }
                }
            }
        }
    }

    /// Feeds one input to the machine and runs what it asks for, including the inputs those actions produce.
    fn drive(&mut self, first: Input) {
        let mut queue = VecDeque::from([first]);
        while let Some(input) = queue.pop_front() {
            let now = self.now();
            let actions = self.machine.step(now, input);
            self.sync_volume_page();
            for action in actions {
                match action {
                    Action::Spawn => queue.push_back(self.spawn()),
                    Action::ConfigureWithFreshToken => queue.push_back(self.configure()),
                    Action::Send(command) => self.send_internal(&command),
                    Action::CloseStdin => {
                        if let Some(p) = self.process.as_mut() {
                            p.close_stdin();
                        }
                    }
                    Action::Kill => {
                        if let Some(mut p) = self.process.take() {
                            if self.machine.status() != Status::ShuttingDown {
                                let lines = p.stderr_tail();
                                self.record_diagnostics(lines);
                            }
                            p.kill();
                        }
                        queue.push_back(Input::Exited(None));
                    }
                    Action::RestartSoon => self.notify(Notice::RestartSoon),
                    Action::Note(line) => self.record_diagnostics(vec![line.to_owned()]),
                    Action::Status(s) => {
                        if s != Status::Ready {
                            // A new helper run or page starts with an empty command queue and no play waiting for volume.
                            self.in_flight.clear();
                            self.held.clear();
                            self.volume_in_flight = None;
                            self.volume_retry_at = None;
                        }
                        if let Ok(mut slot) = self.status.lock() {
                            *slot = s;
                        }
                        self.notify(Notice::Status(s));
                    }
                }
            }
        }
    }

    fn spawn(&mut self) -> Input {
        // The previous process, if any, is fully reaped before the next one starts.
        self.process = None;
        self.generation += 1;
        let generation = self.generation;
        let tx = self.tx.clone();
        let sink: Sink = Arc::new(move |wire| {
            let _ = tx.send(Msg::Helper(generation, wire));
        });
        #[cfg(test)]
        let started = if self.ungated {
            HelperProcess::spawn_ungated(&self.config.spec, &mut self.files, sink)
        } else {
            HelperProcess::spawn(&self.config.spec, &mut self.files, sink)
        };
        #[cfg(not(test))]
        let started = HelperProcess::spawn(&self.config.spec, &mut self.files, sink);
        match started {
            Ok(p) => {
                self.spawned.fetch_add(1, Ordering::Relaxed);
                self.stdout_closed = false;
                self.process = Some(p);
                Input::Spawned
            }
            Err(error @ SpawnError::Untrusted(_)) => {
                self.record_diagnostics(vec![format!("{STDERR_PREFIX}{error}")]);
                Input::HelperAltered
            }
            Err(_) => Input::SpawnFailed,
        }
    }

    fn configure(&mut self) -> Input {
        let (developer_token, expires_in) = match self.tokens.mint() {
            Ok(issued) => (Some(issued.token), Some(issued.expires_in)),
            Err(TokenError) => (None, None),
        };
        let id = self.internal_id();
        let command = Command::Configure {
            developer_token,
            app_name: self.config.app_name.clone(),
            app_build: self.config.app_build.clone(),
        };
        let Ok(encoded) = command.encode(id) else {
            return Input::TokenFailed;
        };
        drop(command);
        match self.process.as_ref().map(|p| p.send(encoded)) {
            Some(Ok(())) => {
                expires_in.map_or(Input::Tick, |expires_in| Input::TokenIssued { expires_in })
            }
            // A process that is gone is reported by its exit; a full queue means it is stuck, which the deadline handles.
            Some(Err(SendError::Closed)) | None => Input::Tick,
            Some(Err(SendError::Busy)) => Input::TokenFailed,
        }
    }

    fn send_internal(&mut self, command: &Command) {
        if let Command::Volume { level } = command {
            let id = self.internal_id();
            let sent = match (command.encode(id), self.process.as_ref()) {
                (Ok(encoded), Some(p)) => p.send(encoded).is_ok(),
                _ => false,
            };
            if sent {
                self.volume_in_flight = Some((id, *level, Instant::now()));
                self.remember_volume_id(id);
                self.volume_retry_at = None;
            } else {
                self.volume_retry_at = Some(Instant::now() + VOLUME_RETRY);
            }
            return;
        }
        if matches!(command, Command::Play) && self.volume_gate_pending() {
            // A first or restored play waits behind the page's required volume write.
            self.held.push_back(Held::Play);
            return;
        }
        if matches!(command, Command::Pause) {
            // Stopping the audio never waits on volume, and makes a held play stale.
            self.cancel_held_play();
        }
        let id = self.internal_id();
        let _ = match (command.encode(id), self.process.as_ref()) {
            (Ok(encoded), Some(p)) => p.send(encoded).is_ok(),
            _ => false,
        };
    }
}
