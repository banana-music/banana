//! The supervisor thread: owns the helper process, drives the [`Machine`] and carries out its actions.
//!
//! One thread, one channel. Reader threads of the current process generation, the public [`Handle`] and the clock all feed the
//! same loop, so the machine is only ever touched from here. Output goes out as [`Notice`]s on a bounded channel; a slow
//! consumer loses notices rather than stalling the helper, and the latest status is always available from [`Handle::status`].
//!
//! The developer token never leaves this file: the machine asks for `ConfigureWithFreshToken`, [`TokenSource::mint`] returns a
//! [`Secret`], and it lives only inside the encoded `configure` line, which is zeroised after it is written.

use crate::machine::{Action, Input, Machine, Policy, Status, UserTransport};
use crate::process::{HelperProcess, SendError, Sink, SpawnSpec, Wire};
use crate::protocol::{Command, ErrorCode, Event, ProtocolError, Received, RestoreTarget};
use banana_core::secret::Secret;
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
const IN_FLIGHT_EXPIRY: Duration = Duration::from_secs(15);
/// Lines kept in the local diagnostics buffer.
const DIAGNOSTIC_RING: usize = 100;
const POLL: Duration = Duration::from_millis(50);
/// Ids at or above this belong to the supervisor (`configure`, queue restore, `retryCdm`); callers get the ids below it.
const INTERNAL_ID_BASE: u32 = 0x8000_0000;

/// A fresh Apple Music developer token and how long it stays valid.
#[derive(Debug)]
pub struct IssuedToken {
    pub token: Secret,
    pub expires_in: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TokenError;

/// Mints developer tokens. Called on the supervisor thread, so it should return promptly; a minting failure is final until
/// the user retries.
pub trait TokenSource: Send + 'static {
    fn mint(&mut self) -> Result<IssuedToken, TokenError>;
}

#[derive(Clone, Debug)]
pub struct SupervisorConfig {
    pub spec: SpawnSpec,
    pub policy: Policy,
    pub app_name: String,
    pub app_build: String,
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
    Dropped { id: u32, reason: DropReason },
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
    },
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
        self.tx
            .send(Msg::User {
                id,
                command: encoded,
                transport: UserTransport::of(command),
                serial: command.is_serial(),
            })
            .map_err(|_| CommandError::Stopped)?;
        Ok(id)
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
        generation: 0,
        internal_id: INTERNAL_ID_BASE,
        started: Instant::now(),
        in_flight: VecDeque::new(),
        #[cfg(test)]
        ungated: false,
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
    generation: u64,
    internal_id: u32,
    started: Instant,
    /// Serial commands sent to this helper run that have shown no effect yet, oldest first.
    in_flight: VecDeque<(u32, Instant)>,
    /// Test builds only: start the helper even though the gate is closed.
    #[cfg(test)]
    ungated: bool,
}

impl<T: TokenSource> Core<T> {
    fn now(&self) -> Duration {
        self.started.elapsed()
    }

    fn run(&mut self) {
        self.drive(Input::Start);
        loop {
            let now = self.now();
            let mut wait = Duration::from_secs(1);
            if self.process.is_some() {
                wait = POLL;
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
            if self.machine.status() == Status::Stopped {
                break;
            }
        }
        self.process = None;
    }

    fn on_msg(&mut self, msg: Msg) {
        match msg {
            Msg::User {
                id,
                command,
                transport,
                serial,
            } => {
                self.expire_in_flight();
                let reason = if !self.machine.accepts_commands() {
                    Some(DropReason::NotReady)
                } else if serial
                    && transport != Some(UserTransport::Pause)
                    && self.in_flight.len() >= MAX_IN_FLIGHT
                {
                    // Pause is exempt: stopping the audio never waits on this guess. It still counts as in flight, and the
                    // helper's own limit still applies to it.
                    Some(DropReason::Busy)
                } else {
                    if let Some(kind) = transport {
                        // The user's command is newer than a restore that is still waiting for its track.
                        self.drive(Input::UserTransport(kind));
                    }
                    match self.process.as_ref().map(|p| p.send(command)) {
                        Some(Ok(())) => {
                            if serial {
                                self.in_flight.push_back((id, Instant::now()));
                            }
                            None
                        }
                        Some(Err(SendError::Closed | SendError::Busy)) | None => {
                            Some(DropReason::Unwritable)
                        }
                    }
                };
                if let Some(reason) = reason {
                    // A command that never reached the helper still says what the user wants for the next restore. A busy
                    // refusal leaves the music as it is, so it changes nothing.
                    if let (Some(kind), DropReason::NotReady | DropReason::Unwritable) =
                        (transport, reason)
                    {
                        self.drive(Input::UserTransportDropped(kind));
                    }
                    self.notify(Notice::Dropped { id, reason });
                }
            }
            Msg::RestoreTarget(target) => self.drive(Input::SetRestoreTarget(target)),
            Msg::Retry => self.drive(Input::Retry),
            Msg::Shutdown => self.drive(Input::Shutdown),
            Msg::Helper(generation, wire) if generation == self.generation => match wire {
                Wire::Event(received) => {
                    // A user command the helper refused as busy becomes a dropped command, and is never sent again.
                    if let (Event::Error(e), Some(id)) = (&received.event, received.reply_to)
                        && e.code == ErrorCode::Busy
                        && id < INTERNAL_ID_BASE
                    {
                        self.in_flight.retain(|(f, _)| *f != id);
                        self.notify(Notice::Dropped {
                            id,
                            reason: DropReason::Busy,
                        });
                    } else {
                        self.settle_in_flight(&received);
                        self.notify(Notice::Event(received.clone()));
                    }
                    self.drive(Input::Event(received.event));
                }
                Wire::Malformed => self.drive(Input::Malformed),
                Wire::StdoutClosed => {}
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
        lines.insert(
            0,
            format!("{}ended with {exit}", crate::process::STDERR_PREFIX),
        );
        self.record_diagnostics(lines);
    }

    fn record_diagnostics(&self, lines: Vec<String>) {
        if let Ok(mut ring) = self.diagnostics.lock() {
            ring.extend(lines);
            let excess = ring.len().saturating_sub(DIAGNOSTIC_RING);
            ring.drain(..excess);
        }
    }

    fn expire_in_flight(&mut self) {
        let now = Instant::now();
        while self
            .in_flight
            .front()
            .is_some_and(|(_, at)| now.duration_since(*at) >= IN_FLIGHT_EXPIRY)
        {
            self.in_flight.pop_front();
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

    /// Feeds one input to the machine and runs what it asks for, including the inputs those actions produce.
    fn drive(&mut self, first: Input) {
        let mut queue = VecDeque::from([first]);
        while let Some(input) = queue.pop_front() {
            let now = self.now();
            for action in self.machine.step(now, input) {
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
                    Action::Status(s) => {
                        if s != Status::Ready {
                            // A new helper run or page starts with an empty command queue.
                            self.in_flight.clear();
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
            HelperProcess::spawn_ungated(&self.config.spec, sink)
        } else {
            HelperProcess::spawn(&self.config.spec, sink)
        };
        #[cfg(not(test))]
        let started = HelperProcess::spawn(&self.config.spec, sink);
        match started {
            Ok(p) => {
                self.spawned.fetch_add(1, Ordering::Relaxed);
                self.process = Some(p);
                Input::Spawned
            }
            Err(_) => Input::SpawnFailed,
        }
    }

    fn configure(&mut self) -> Input {
        let Ok(issued) = self.tokens.mint() else {
            return Input::TokenFailed;
        };
        let id = self.internal_id();
        let command = Command::Configure {
            developer_token: issued.token,
            app_name: self.config.app_name.clone(),
            app_build: self.config.app_build.clone(),
        };
        let Ok(encoded) = command.encode(id) else {
            return Input::TokenFailed;
        };
        drop(command);
        match self.process.as_ref().map(|p| p.send(encoded)) {
            Some(Ok(())) => Input::TokenIssued {
                expires_in: issued.expires_in,
            },
            // A process that is gone is reported by its exit; a full queue means it is stuck, which the deadline handles.
            Some(Err(SendError::Closed)) | None => Input::Tick,
            Some(Err(SendError::Busy)) => Input::TokenFailed,
        }
    }

    fn send_internal(&mut self, command: &Command) {
        let id = self.internal_id();
        if let (Ok(encoded), Some(p)) = (command.encode(id), self.process.as_ref()) {
            let _ = p.send(encoded);
        }
    }
}
