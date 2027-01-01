//! Runs the listener's own Soloist and keeps one connection to it.
//!
//! Everything here is quick and never waits: [`Soloist::poll`] moves things on. Starting a program, reading `ws.port`
//! and connecting on 127.0.0.1 take milliseconds.
//!
//! Banana's own folder for Soloist (`Soloist` in Banana's data folder) holds the program the listener gave it
//! (`program\soloist.exe`, on a Mac `program/soloist`), Soloist's data folder (its device identity, the saved key and the
//! paired session), its cache, and `soloist.json` with Banana's few choices. The key goes to `soloist setup-api-key` on
//! standard input, once, and Banana keeps no copy of it.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use super::protocol::{self, Command, Event};
use super::unpack;
use super::ws::{Connection, Incoming};
#[cfg(target_os = "macos")]
use crate::addons::mac_data::private;

/// The name the listener picks in the Spotify app.
pub const DEVICE_NAME: &str = "Banana";
/// Soloist's program in Banana's folder for it.
#[cfg(not(target_os = "macos"))]
pub(super) const PROGRAM: &str = "soloist.exe";
#[cfg(target_os = "macos")]
pub(super) const PROGRAM: &str = "soloist";
/// Who signs `soloist.exe`: read from Spotify's own download (Soloist 2.1.1, 24 December 2026). For a Mac it is
/// `mac_launch::REQUIREMENT`.
pub const SIGNER_ORGANIZATION: &str = "Spotify AB";
pub const SIGNER_COUNTRY: &str = "SE";
/// Soloist's exit code for a build older than 90 days.
pub const EXPIRED_EXIT: i32 = 10;
/// How long a build runs after its build date.
pub const BUILD_DAYS: i64 = 90;
/// What a [`Process`] gives in the place of an exit code when its signature was checked again and that took too long. No
/// program ends with it.
pub const SLOW_CHECK: i32 = -75;

/// `setup-api-key` reads one line and exits.
const SETUP_LIMIT: Duration = Duration::from_secs(30);
/// Pairing waits for the listener to pick the device in the Spotify app.
const PAIR_LIMIT: Duration = Duration::from_secs(10 * 60);
/// `--version` prints and exits.
const VERSION_LIMIT: Duration = Duration::from_secs(10);
/// How long a starting Soloist may take to write `ws.port`.
const PORT_LIMIT: Duration = Duration::from_secs(15);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
/// How long after [`PORT_LIMIT`] a connected Soloist may take to say whether it is signed in.
const AUTH_LIMIT: Duration = Duration::from_secs(15);
/// How long a Soloist that was signed in may take to sign in again. Spotify's documentation: a replaced session is
/// announced too, not only a logout.
const LOGIN_AGAIN_LIMIT: Duration = Duration::from_secs(10);
/// Events kept for the player between two polls. Far more than Soloist sends in that time.
const MAX_EVENTS: usize = 256;
const SETTINGS_FILE: &str = "soloist.json";

/// Where Soloist stands, for Settings and for the choice of player.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    /// No program taken in yet, or no key saved.
    NotSetUp,
    /// Set up, but no Spotify account paired yet, or the pairing was lost.
    NotPaired,
    /// The program was just taken in and Banana reads its build date.
    Checking,
    /// `setup-api-key` runs.
    SavingKey,
    /// Waiting for the listener to pick "Banana" in the Spotify app.
    Pairing,
    /// Soloist starts and Banana connects to it.
    Starting,
    /// Connected and signed in: Spotify songs can play through it.
    Ready,
    /// The build is older than 90 days. A newer one has to come from Spotify's page.
    Expired,
    /// Set up and paired, but not running: not started yet, turned off, or it ended.
    Stopped,
    /// Soloist runs, but Banana could not reach its WebSocket.
    NoWebSocket,
}

/// What went wrong last, if anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Problem {
    /// The picked file is gone or can't be read.
    NotFound,
    /// The picked zip, or on a Mac the `.tar.gz`, holds no Soloist, or a damaged one.
    NotSoloist,
    /// The program is not signed by Spotify.
    NotSpotify,
    /// macOS took too long to say who signed the program, so it was not opened. It says nothing about the program.
    CheckSlow,
    /// The key is not 1 to 4096 printable characters without spaces.
    KeyInvalid,
    /// `setup-api-key` did not save the key.
    KeyNotSaved,
    /// Pairing ended without a session, or the listener did not pick the device in time.
    PairFailed,
    /// Soloist could not be started.
    StartFailed,
    /// Soloist ended by itself.
    Ended,
    /// Banana's Soloist folder could not be deleted, so the key may still be on this PC.
    RemoveFailed,
}

/// What Settings and the guide show. Holds no key, no account and no device name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub state: State,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<Problem>,
    /// The saved "Use Soloist" choice. On by default.
    pub use_soloist: bool,
    /// Guide step 1: a program signed by Spotify was taken in.
    pub program: bool,
    /// Guide step 3: `setup-api-key` saved a key. Soloist does not check it then; a wrong one shows at pairing.
    pub key_saved: bool,
    /// Guide step 4: paired.
    pub paired: bool,
    /// The build date `--version` printed, as `YYYY-MM-DD`, when Banana could read one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build_date: Option<String>,
    /// Days until the build stops, from the build date. Negative once it has.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub days_left: Option<i64>,
}

/// Saved in `Soloist\soloist.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Settings {
    program: bool,
    key_saved: bool,
    paired: bool,
    use_soloist: bool,
    build_date: Option<String>,
    /// The last start never got signed in. A second one in a row means that the pairing is gone.
    login_missed: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            program: false,
            key_saved: false,
            paired: false,
            use_soloist: true,
            build_date: None,
            login_missed: false,
        }
    }
}

/// Why a program was not started.
#[derive(Debug)]
pub enum LaunchError {
    NotFound,
    NotSpotify,
    /// The check of the signature took too long.
    Slow,
    Failed(io::Error),
}

/// Starts Soloist. The real one checks Spotify's signature first (`JobLauncher`, on a Mac `KeeperLauncher`); the tests
/// use a fake.
pub trait Launcher: Send {
    /// Whether `exe` is there and signed by Spotify.
    fn check(&mut self, exe: &Path) -> Result<(), LaunchError>;
    /// Checks `exe` the same way and starts it with exactly `args`. Its output is thrown away unless `keep_output`.
    fn launch(
        &mut self,
        exe: &Path,
        args: &[OsString],
        keep_output: bool,
    ) -> Result<Box<dyn Process>, LaunchError>;
}

/// A started Soloist.
pub trait Process: Send + fmt::Debug {
    /// Its standard input, once. Dropping it is the end of the input.
    fn take_stdin(&mut self) -> Option<Box<dyn Write + Send>>;
    /// The first 4 KiB of its standard output, when it was started to keep it.
    fn output(&mut self) -> Vec<u8>;
    /// Its exit code once it has ended, `None` while it runs.
    fn try_wait(&mut self) -> Option<i32>;
    fn kill(&mut self);
}

#[derive(Debug)]
enum Job {
    Version {
        process: Box<dyn Process>,
        until: Instant,
    },
    Setup {
        process: Box<dyn Process>,
        until: Instant,
    },
    Pair {
        process: Box<dyn Process>,
        until: Instant,
    },
    Daemon {
        process: Box<dyn Process>,
        port_until: Instant,
    },
}

impl Job {
    fn kill(&mut self) {
        match self {
            Self::Version { process, .. }
            | Self::Setup { process, .. }
            | Self::Pair { process, .. }
            | Self::Daemon { process, .. } => process.kill(),
        }
    }
}

/// The listener's Soloist.
pub struct Soloist {
    dir: PathBuf,
    settings: Settings,
    launcher: Box<dyn Launcher>,
    job: Option<Job>,
    state: State,
    problem: Option<Problem>,
    connection: Option<Connection>,
    port: Option<u16>,
    /// The one reconnect a run may use.
    reconnected: bool,
    /// This run said that nobody is signed in. Soloist says so to a client that connects before it has restored its
    /// session, so it only counts when no login follows.
    signed_out: bool,
    /// Set while a Soloist that was signed in signs in again.
    login_by: Option<Instant>,
    /// This run ended by itself with an error: not a normal shutdown, not an old build, not stopped by Banana.
    failed: bool,
    events: VecDeque<Event>,
    volume: u8,
    /// The state and problem in the last log line.
    noted: (State, Option<Problem>),
    log: super::Notes,
}

impl fmt::Debug for Soloist {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Soloist")
            .field("state", &self.state)
            .field("problem", &self.problem)
            .finish_non_exhaustive()
    }
}

impl Soloist {
    /// `dir` is Banana's own folder for Soloist. Reads what was saved there; starts nothing.
    pub fn new(dir: PathBuf, launcher: Box<dyn Launcher>) -> Self {
        let settings = fs::read(dir.join(SETTINGS_FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let mut soloist = Self {
            log: super::Notes::new(dir.parent().unwrap_or(&dir)),
            dir,
            settings,
            launcher,
            job: None,
            state: State::NotSetUp,
            problem: None,
            connection: None,
            port: None,
            reconnected: false,
            signed_out: false,
            login_by: None,
            failed: false,
            events: VecDeque::new(),
            volume: 40,
            noted: (State::NotSetUp, None),
        };
        soloist.state = soloist.resting();
        soloist.note_state();
        soloist
    }

    pub fn view(&self) -> View {
        let days_left = self
            .settings
            .build_date
            .as_deref()
            .and_then(day_number)
            .map(|built| built + BUILD_DAYS - today());
        View {
            state: self.state,
            problem: self.problem,
            use_soloist: self.settings.use_soloist,
            program: self.settings.program,
            key_saved: self.settings.key_saved,
            paired: self.settings.paired,
            build_date: self.settings.build_date.clone(),
            days_left,
        }
    }

    pub fn state(&self) -> State {
        self.state
    }

    /// Whether the listener wants Soloist used when Spotify refuses their account.
    pub fn wanted(&self) -> bool {
        self.settings.use_soloist
    }

    /// Whether a program runs for it or is about to: it checks a download, saves the key, pairs, starts or is ready.
    pub fn runs(&self) -> bool {
        matches!(
            self.state,
            State::Checking | State::SavingKey | State::Pairing | State::Starting | State::Ready
        )
    }

    /// Whether Soloist is connected and signed in.
    pub fn is_ready(&self) -> bool {
        self.state == State::Ready
    }

    /// Whether the last run went away on its own, with an error: it ended with a code other than a normal shutdown's
    /// or an old build's, or Banana lost its connection twice. Not when it was stopped, turned off or quit normally.
    pub fn went_wrong(&self) -> bool {
        self.failed || self.state == State::NoWebSocket
    }

    /// Whether everything is in place to start it: a program, a key and a pairing.
    pub fn is_set_up(&self) -> bool {
        self.settings.program && self.settings.key_saved && self.settings.paired
    }

    /// Whether a song may start it, or it is starting: set up, and the last run did not go wrong.
    pub fn may_start(&self) -> bool {
        self.is_set_up()
            && match self.state {
                State::Starting => true,
                State::Stopped => self.problem.is_none(),
                _ => false,
            }
    }

    /// Logs the state when it is another one than in the last line.
    fn note_state(&mut self) {
        let now = (self.state, self.problem);
        if std::mem::replace(&mut self.noted, now) != now {
            self.log.line(&format!(
                "state={:?} problem={:?} program={} key_saved={} paired={}",
                self.state,
                self.problem,
                self.settings.program,
                self.settings.key_saved,
                self.settings.paired
            ));
        }
    }

    fn program_dir(&self) -> PathBuf {
        self.dir.join("program")
    }

    fn program_path(&self) -> PathBuf {
        self.program_dir().join(PROGRAM)
    }

    fn data_dir(&self) -> PathBuf {
        self.dir.join("data")
    }

    fn cache_dir(&self) -> PathBuf {
        self.dir.join("cache")
    }

    /// An error when something else is in the place of one of Soloist's folders. Every start of the program asks this, and
    /// so does whatever Banana makes, writes or deletes in them before one.
    fn check_folders(&self) -> io::Result<()> {
        let (program, data, cache) = (self.program_dir(), self.data_dir(), self.cache_dir());
        real_folders(&[&self.dir, &program, &data, &cache])
    }

    /// The state when nothing runs.
    fn resting(&self) -> State {
        if !self.settings.program || !self.settings.key_saved {
            State::NotSetUp
        } else if !self.settings.paired {
            State::NotPaired
        } else {
            State::Stopped
        }
    }

    /// Writes `soloist.json`. With a link in the place of the folder it writes nothing.
    fn save(&self) {
        if real_folders(&[&self.dir]).is_err() {
            return;
        }
        let _ = fs::create_dir_all(&self.dir);
        let path = self.dir.join(SETTINGS_FILE);
        let temp = self.dir.join("soloist.json.tmp");
        if let Ok(bytes) = serde_json::to_vec(&self.settings)
            && write_new(&temp, &bytes, 0o600).is_ok()
        {
            let _ = fs::rename(&temp, &path);
        }
    }

    /// Turns "Use Soloist" on or off. Off stops Soloist.
    pub fn set_use(&mut self, on: bool) {
        self.settings.use_soloist = on;
        self.save();
        if !on {
            self.stop();
        }
    }

    /// Guide step 1 and the 90-day update: takes the program from what the listener downloaded into Banana's folder. Kept
    /// only when Spotify signed it. The key and the pairing stay.
    pub fn take_download(&mut self, file: &Path, now: Instant) -> Result<(), Problem> {
        let result = self.unpack(file);
        if let Err(problem) = result {
            self.problem = Some(problem);
            return Err(problem);
        }
        self.settings.program = true;
        self.settings.build_date = None;
        self.save();
        self.problem = None;
        self.state = self.resting();
        // The build date, for the days left. A program that can't say it still works.
        if let Ok(process) = self.launch(&self.program_path(), &["--version".into()], true) {
            self.job = Some(Job::Version {
                process,
                until: now + VERSION_LIMIT,
            });
            self.state = State::Checking;
        }
        Ok(())
    }

    fn unpack(&mut self, file: &Path) -> Result<(), Problem> {
        let mut bytes = Vec::new();
        fs::File::open(file)
            .and_then(|f| f.take(unpack::MAX_ZIP + 1).read_to_end(&mut bytes))
            .map_err(|_| Problem::NotFound)?;
        if bytes.len() as u64 > unpack::MAX_ZIP {
            return Err(Problem::NotSoloist);
        }
        let exe = program_in(bytes).map_err(|_| Problem::NotSoloist)?;
        self.check_folders().map_err(|_| Problem::StartFailed)?;
        let folder = self.program_dir();
        own_folders([&self.dir, &folder]).map_err(|_| Problem::StartFailed)?;
        let fresh = folder.join(format!("{PROGRAM}.new"));
        write_new(&fresh, &exe, 0o700).map_err(|_| Problem::StartFailed)?;
        if let Err(error) = self.launcher.check(&fresh) {
            let _ = fs::remove_file(&fresh);
            return Err(match error {
                LaunchError::NotSpotify => Problem::NotSpotify,
                LaunchError::Slow => Problem::CheckSlow,
                _ => Problem::NotFound,
            });
        }
        // The old program may be running, and it is about to be replaced.
        self.stop();
        fs::rename(&fresh, self.program_path()).map_err(|_| {
            let _ = fs::remove_file(&fresh);
            Problem::StartFailed
        })
    }

    /// Guide step 3: saves the listener's key in Soloist's data folder through `setup-api-key`. The key is written to
    /// its standard input and to nothing else.
    pub fn save_key(&mut self, key: Zeroizing<String>, now: Instant) -> Result<(), Problem> {
        if !valid_key(&key) {
            self.problem = Some(Problem::KeyInvalid);
            return Err(Problem::KeyInvalid);
        }
        if !self.settings.program {
            self.problem = Some(Problem::NotFound);
            return Err(Problem::NotFound);
        }
        self.stop();
        if let Err(error) = self.check_folders() {
            return Err(self.not_started(LaunchError::Failed(error)));
        }
        let args = [
            OsString::from("setup-api-key"),
            "--data-dir".into(),
            self.data_dir().into_os_string(),
        ];
        let _ = fs::create_dir_all(self.data_dir());
        let mut process = self.launch(&self.program_path(), &args, false)?;
        let written = process.take_stdin().is_some_and(|mut stdin| {
            let mut line = Zeroizing::new(Vec::with_capacity(key.len() + 1));
            line.extend_from_slice(key.as_bytes());
            line.push(b'\n');
            stdin.write_all(&line).and_then(|()| stdin.flush()).is_ok()
        });
        if !written {
            process.kill();
            self.problem = Some(Problem::KeyNotSaved);
            self.state = self.resting();
            return Err(Problem::KeyNotSaved);
        }
        self.job = Some(Job::Setup {
            process,
            until: now + SETUP_LIMIT,
        });
        self.state = State::SavingKey;
        self.problem = None;
        Ok(())
    }

    /// Guide step 4: starts Soloist's pairing. The listener picks "Banana" in the Spotify app on the same network.
    pub fn pair(&mut self, now: Instant) -> Result<(), Problem> {
        if !self.settings.program || !self.settings.key_saved {
            self.problem = Some(Problem::NotFound);
            return Err(Problem::NotFound);
        }
        self.stop();
        let mut args = self.device_args();
        args.push("--pair".into());
        let process = self.launch(&self.program_path(), &args, false)?;
        self.job = Some(Job::Pair {
            process,
            until: now + PAIR_LIMIT,
        });
        self.state = State::Pairing;
        self.problem = None;
        Ok(())
    }

    /// Starts Soloist with its WebSocket on 127.0.0.1, when it is set up and paired and nothing else runs.
    pub fn start(&mut self, now: Instant) -> Result<(), Problem> {
        if self.job.is_some() {
            return Ok(());
        }
        if !self.is_set_up() {
            self.state = self.resting();
            return Ok(());
        }
        if let Err(error) = self.check_folders() {
            return Err(self.not_started(LaunchError::Failed(error)));
        }
        // Left behind when Soloist did not end by itself.
        let _ = fs::remove_file(self.data_dir().join("ws.port"));
        let _ = fs::remove_file(self.data_dir().join("ws.addr"));
        let mut args = self.device_args();
        args.extend([
            "--ws".into(),
            "127.0.0.1:0".into(),
            "--initial-volume".into(),
            self.volume.to_string().into(),
        ]);
        let process = self.launch(&self.program_path(), &args, false)?;
        self.job = Some(Job::Daemon {
            process,
            port_until: now + PORT_LIMIT,
        });
        self.state = State::Starting;
        self.problem = None;
        self.port = None;
        self.reconnected = false;
        self.signed_out = false;
        self.login_by = None;
        self.failed = false;
        self.note_state();
        Ok(())
    }

    /// Stops whatever runs: Soloist itself, a pairing, a key that is being saved, a version check.
    pub fn stop(&mut self) {
        self.connection = None;
        self.port = None;
        self.events.clear();
        self.failed = false;
        if let Some(mut job) = self.job.take() {
            self.log
                .line(&format!("ended by Banana in state={:?}", self.state));
            job.kill();
        }
        self.state = self.resting();
    }

    /// Stops Soloist and deletes Banana's Soloist folder: the program, the saved key, the paired session and the cache.
    /// Keeps the "Use Soloist" choice.
    pub fn remove(&mut self) -> io::Result<()> {
        self.stop();
        // The data folder first: it holds the key. With a link in the place of Banana's folder there is none of Banana's
        // behind it, and only the link goes.
        let data = match real_folders(&[&self.dir]) {
            Ok(()) => delete(&self.data_dir()),
            Err(_) => Ok(()),
        };
        if let Err(error) = data.and_then(|()| delete(&self.dir)) {
            // Settings goes on saying that there is something to remove.
            self.save();
            self.problem = Some(Problem::RemoveFailed);
            return Err(error);
        }
        self.settings = Settings {
            use_soloist: self.settings.use_soloist,
            ..Settings::default()
        };
        if !self.settings.use_soloist {
            self.save();
        }
        self.problem = None;
        self.state = self.resting();
        Ok(())
    }

    /// Forgets the last problem, so that a Soloist that ended by itself may be started again. A removal that failed
    /// stays until it works.
    pub fn clear_problem(&mut self) {
        if self.problem != Some(Problem::RemoveFailed) {
            self.problem = None;
        }
    }

    /// The volume Soloist starts with next time, 0 to 100.
    pub fn set_start_volume(&mut self, percent: u8) {
        self.volume = percent.min(100);
    }

    /// Sends a command. False when there is no connection to send it on.
    pub fn send(&mut self, command: &Command) -> bool {
        self.connection
            .as_ref()
            .is_some_and(|connection| connection.send(&command.to_json()).is_ok())
    }

    /// What Soloist said since the last call, while it is ready.
    pub fn take_events(&mut self) -> Vec<Event> {
        self.events.drain(..).collect()
    }

    /// Moves things on. True when [`Soloist::view`] changed.
    pub fn poll(&mut self, now: Instant) -> bool {
        let before = self.view();
        match self.job.take() {
            Some(Job::Version { mut process, until }) => match process.try_wait() {
                None if now < until => self.job = Some(Job::Version { process, until }),
                None => {
                    process.kill();
                    self.rest(None);
                }
                Some(EXPIRED_EXIT) => self.expired(),
                Some(_) => {
                    let output = process.output();
                    self.settings.build_date = build_date(&String::from_utf8_lossy(&output));
                    self.save();
                    self.rest(None);
                }
            },
            Some(Job::Setup { mut process, until }) => match process.try_wait() {
                None if now < until => self.job = Some(Job::Setup { process, until }),
                None => {
                    process.kill();
                    self.rest(Some(Problem::KeyNotSaved));
                }
                Some(0) => {
                    self.settings.key_saved = true;
                    self.save();
                    self.rest(None);
                }
                Some(EXPIRED_EXIT) => self.expired(),
                Some(SLOW_CHECK) => self.rest(Some(Problem::CheckSlow)),
                Some(_) => self.rest(Some(Problem::KeyNotSaved)),
            },
            Some(Job::Pair { mut process, until }) => match process.try_wait() {
                None if now < until => self.job = Some(Job::Pair { process, until }),
                None => {
                    process.kill();
                    self.rest(Some(Problem::PairFailed));
                }
                Some(0) => {
                    self.settings.paired = true;
                    self.settings.login_missed = false;
                    self.save();
                    self.rest(None);
                }
                Some(EXPIRED_EXIT) => self.expired(),
                Some(SLOW_CHECK) => self.rest(Some(Problem::CheckSlow)),
                Some(_) => self.rest(Some(Problem::PairFailed)),
            },
            Some(Job::Daemon {
                mut process,
                port_until,
            }) => match process.try_wait() {
                None => {
                    self.job = Some(Job::Daemon {
                        process,
                        port_until,
                    });
                    self.watch(now, port_until);
                }
                Some(code) => {
                    self.log.line(&format!("ended by itself code={code}"));
                    self.connection = None;
                    // 0 is a normal shutdown, such as somebody quitting it.
                    self.failed = code != 0 && code != EXPIRED_EXIT;
                    match code {
                        EXPIRED_EXIT => self.expired(),
                        SLOW_CHECK => self.rest(Some(Problem::CheckSlow)),
                        _ => self.rest(Some(Problem::Ended)),
                    }
                }
            },
            None => {}
        }
        self.note_state();
        before != self.view()
    }

    fn rest(&mut self, problem: Option<Problem>) {
        self.state = self.resting();
        self.problem = problem;
    }

    fn expired(&mut self) {
        self.state = State::Expired;
        self.problem = None;
    }

    /// Finds the port, connects, and reads what Soloist says.
    fn watch(&mut self, now: Instant, port_until: Instant) {
        if self.connection.is_none() {
            if self.port.is_none() {
                self.port = read_port(&self.data_dir().join("ws.port"));
            }
            let Some(port) = self.port else {
                if now >= port_until {
                    self.log.line("gave up: no port file");
                    // Soloist runs, but without its WebSocket Banana can't control it.
                    self.give_up();
                }
                return;
            };
            match Connection::open(port, CONNECT_TIMEOUT) {
                Ok(connection) => {
                    self.log.line("connected");
                    self.connection = Some(connection);
                }
                Err(_) if !self.reconnected => {
                    self.reconnected = true;
                    return;
                }
                Err(_) => {
                    self.log.line("gave up: no connection");
                    self.give_up();
                    return;
                }
            }
        }
        while let Some(message) = self.connection.as_mut().and_then(Connection::try_next) {
            match message {
                Incoming::Text(text) => {
                    if let Some(event) = protocol::parse(&text) {
                        self.heard(event, now);
                    }
                }
                Incoming::Closed => {
                    self.connection = None;
                    self.log.line("connection closed");
                    if self.reconnected {
                        self.give_up();
                    } else {
                        self.reconnected = true;
                    }
                    return;
                }
            }
        }
        if self.state == State::Starting && now >= self.login_by.unwrap_or(port_until + AUTH_LIMIT)
        {
            if self.signed_out {
                self.never_signed_in();
            } else {
                self.log
                    .line("gave up: it never said whether it is signed in");
                self.give_up();
            }
        }
    }

    /// Soloist runs but no login came. Without internet that happens to a good pairing too, so it is only taken as gone
    /// when it happens at two starts in a row, or right after Soloist said that it was signed out.
    fn never_signed_in(&mut self) {
        let gone = self.login_by.is_some() || self.settings.login_missed;
        self.log
            .line(&format!("gave up: not signed in, pairing_gone={gone}"));
        self.settings.login_missed = !gone;
        if gone {
            self.settings.paired = false;
        }
        self.save();
        self.stop();
        if !gone {
            self.problem = Some(Problem::StartFailed);
        }
    }

    fn heard(&mut self, event: Event, now: Instant) {
        match event {
            Event::Auth {
                logged_in: true, ..
            } => {
                self.log.line("says signed_in=true");
                self.state = State::Ready;
                self.problem = None;
                self.signed_out = false;
                self.login_by = None;
                if std::mem::take(&mut self.settings.login_missed) {
                    self.save();
                }
            }
            Event::Auth {
                logged_in: false, ..
            } => {
                self.log.line("says signed_in=false");
                self.signed_out = true;
                if self.state == State::Ready {
                    self.state = State::Starting;
                    self.login_by = Some(now + LOGIN_AGAIN_LIMIT);
                    self.events.clear();
                }
            }
            event if self.state == State::Ready => {
                if self.events.len() == MAX_EVENTS {
                    self.events.pop_front();
                }
                self.events.push_back(event);
            }
            _ => {}
        }
    }

    fn give_up(&mut self) {
        self.connection = None;
        if let Some(mut job) = self.job.take() {
            job.kill();
        }
        self.state = State::NoWebSocket;
        self.problem = None;
    }

    fn device_args(&self) -> Vec<OsString> {
        vec![
            "--device-name".into(),
            DEVICE_NAME.into(),
            "--data-dir".into(),
            self.data_dir().into_os_string(),
            "--cache-dir".into(),
            self.cache_dir().into_os_string(),
        ]
    }

    fn launch(
        &mut self,
        exe: &Path,
        args: &[OsString],
        keep_output: bool,
    ) -> Result<Box<dyn Process>, Problem> {
        // Before the launcher checks the signature: until the folders are closed, somebody else could still change the program.
        self.check_folders()
            .and_then(|()| close_folders([&self.dir, &self.program_dir()]))
            .map_err(LaunchError::Failed)
            .and_then(|()| self.launcher.launch(exe, args, keep_output))
            .map_err(|error| self.not_started(error))
    }

    fn not_started(&mut self, error: LaunchError) -> Problem {
        let problem = match error {
            LaunchError::NotFound => Problem::NotFound,
            LaunchError::NotSpotify => Problem::NotSpotify,
            LaunchError::Slow => Problem::CheckSlow,
            LaunchError::Failed(_) => Problem::StartFailed,
        };
        self.problem = Some(problem);
        self.state = self.resting();
        problem
    }
}

#[cfg(test)]
impl Soloist {
    pub(super) fn events_is_empty_for_tests(&self) -> bool {
        self.events.is_empty()
    }
    pub(super) fn reconnected_for_tests(&self) -> bool {
        self.reconnected
    }
    pub(super) fn signed_out_for_tests(&self) -> bool {
        self.signed_out
    }
    pub(super) fn connected_for_tests(&self) -> bool {
        self.connection.is_some()
    }
}

impl Drop for Soloist {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The program in what the listener downloaded.
#[cfg(not(target_os = "macos"))]
fn program_in(download: Vec<u8>) -> io::Result<Vec<u8>> {
    // Only the zip: any other program Spotify signed would pass the check of the signature.
    if !unpack::is_zip(&download) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    unpack::soloist_exe(&download)
}

/// The program in what the listener downloaded. The signature that a Mac asks for names Soloist, so the program itself
/// is taken too.
#[cfg(target_os = "macos")]
fn program_in(download: Vec<u8>) -> io::Result<Vec<u8>> {
    unpack::mac_program(download)
}

/// Only a Mac looks for links in the place of Soloist's folders.
#[cfg(not(target_os = "macos"))]
pub(crate) fn real_folders(_folders: &[&Path]) -> io::Result<()> {
    Ok(())
}

/// Whether each of `folders` is a folder or not there yet, a folder before those in it. Anything else in the place of one,
/// such as a link, is an error: what a link leads to is not Banana's to close, to write in or to delete.
#[cfg(target_os = "macos")]
pub(crate) fn real_folders(folders: &[&Path]) -> io::Result<()> {
    for folder in folders {
        let there = match fs::symlink_metadata(folder) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            found => found?,
        };
        if !there.is_dir() {
            return Err(io::ErrorKind::NotADirectory.into());
        }
    }
    Ok(())
}

/// Makes the two folders of Banana's for the program, one in the other. Banana's data folder is only the user's on
/// Windows.
#[cfg(not(target_os = "macos"))]
fn own_folders(folders: [&Path; 2]) -> io::Result<()> {
    folders.into_iter().try_for_each(fs::create_dir_all)
}

/// Makes the two folders of Banana's for the program, one in the other, after [`real_folders`]. Nobody else on this Mac
/// can look into them, also when they were there already.
#[cfg(target_os = "macos")]
fn own_folders(folders: [&Path; 2]) -> io::Result<()> {
    for folder in folders {
        fs::create_dir_all(folder)?;
        private(folder.to_owned())?;
    }
    Ok(())
}

/// Only a Mac closes the two folders again before each start.
#[cfg(not(target_os = "macos"))]
fn close_folders(_folders: [&Path; 2]) -> io::Result<()> {
    Ok(())
}

/// Closes the two folders to everybody else once more, after [`real_folders`]: somebody can have opened them since the program
/// was taken in. One that is missing stays missing, and then there is no program to start.
#[cfg(target_os = "macos")]
fn close_folders(folders: [&Path; 2]) -> io::Result<()> {
    for folder in folders {
        match private(folder.to_owned()) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            closed => drop(closed?),
        }
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn write_new(to: &Path, bytes: &[u8], _mode: u32) -> io::Result<()> {
    fs::write(to, bytes)
}

/// Writes a new file with the permissions `mode`, which nobody else can have open. What had its name goes first, and of a
/// link only the link.
#[cfg(target_os = "macos")]
pub(crate) fn write_new(to: &Path, bytes: &[u8], mode: u32) -> io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    match fs::remove_file(to) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(to)?
        .write_all(bytes)
}

/// Deletes `dir`, trying again for a moment: a program that just ended, or a virus scanner, can still hold a file.
/// Of a link, there or in it, only the link goes.
fn delete(dir: &Path) -> io::Result<()> {
    let mut tries = 0;
    loop {
        match fs::remove_dir_all(dir) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) if tries == 10 => return Err(error),
            Err(_) => {
                tries += 1;
                thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

/// Soloist takes 1 to 4096 printable ASCII characters without spaces.
pub fn valid_key(key: &str) -> bool {
    (1..=4096).contains(&key.len()) && key.bytes().all(|b| (0x21..=0x7E).contains(&b))
}

/// The port Soloist wrote, once it has.
fn read_port(path: &Path) -> Option<u16> {
    let text = fs::read_to_string(path).ok()?;
    text.trim().parse::<u16>().ok().filter(|port| *port != 0)
}

/// The first `YYYY-MM-DD` in what `--version` printed. Spotify's docs say only that it includes the build timestamp,
/// so this takes the first real date in it and nothing else.
pub fn build_date(output: &str) -> Option<String> {
    // Soloist 2.1.1 for a Mac prints "soloist 2.1.1.16 build 1798221707 (20261225) (gf827bc67b2) (macos/aarch64)".
    if cfg!(target_os = "macos")
        && let Some(date) = date_in_brackets(output)
    {
        return Some(date);
    }
    let bytes = output.as_bytes();
    (0..bytes.len().saturating_sub(9)).find_map(|at| {
        let candidate = output.get(at..at + 10)?;
        // By bytes: the text may hold characters of more than one byte anywhere.
        let shaped = candidate.bytes().enumerate().all(|(i, byte)| match i {
            4 | 7 => byte == b'-',
            _ => byte.is_ascii_digit(),
        });
        let alone = at == 0 || !bytes[at - 1].is_ascii_digit();
        (shaped && alone && day_number(candidate).is_some()).then(|| candidate.to_owned())
    })
}

/// The first real date in `output` that stands as `(YYYYMMDD)`, as `YYYY-MM-DD`.
fn date_in_brackets(output: &str) -> Option<String> {
    output.split('(').skip(1).find_map(|rest| {
        let (digits, _) = rest.split_once(')')?;
        if digits.len() != 8 || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let date = format!("{}-{}-{}", &digits[..4], &digits[4..6], &digits[6..]);
        day_number(&date).map(|_| date)
    })
}

/// Days since 1970-01-01 for a `YYYY-MM-DD` date.
fn day_number(date: &str) -> Option<i64> {
    let year: i64 = date.get(0..4)?.parse().ok()?;
    let month: i64 = date.get(5..7)?.parse().ok()?;
    let day: i64 = date.get(8..10)?.parse().ok()?;
    if !(2020..=2200).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Howard Hinnant's days_from_civil.
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

fn today() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_secs() / 86_400).unwrap_or(0)
        })
}

#[cfg(test)]
mod date_tests {
    use super::*;

    #[test]
    #[cfg(target_os = "macos")]
    fn a_macs_soloist_prints_its_build_date_in_brackets() {
        assert_eq!(
            build_date(
                "soloist 2.1.1.16 build 1798221707 (20261225) (gf827bc67b2) (macos/aarch64)\n"
            )
            .as_deref(),
            Some("2026-12-25")
        );
        assert_eq!(
            build_date("(20261341) (202612250) (2026\u{fffd}5) (20260102").as_deref(),
            None
        );
    }

    #[test]
    fn the_build_date_is_the_first_real_date_printed() {
        assert_eq!(
            build_date("soloist 2.1.1 (built 2026-12-20T10:31:00Z, abc123) windows x86_64"),
            Some("2026-12-20".into())
        );
        assert_eq!(
            build_date("version 2.1.1\nbuild timestamp: 2026-09-01 08:00"),
            Some("2026-09-01".into())
        );
        assert_eq!(build_date("id 12026-12-20"), None);
        assert_eq!(
            build_date("2026-13-40 then 2026-01-02"),
            Some("2026-01-02".into())
        );
        assert_eq!(build_date("no date here"), None);
    }

    #[test]
    fn day_numbers_match_the_calendar() {
        assert_eq!(day_number("2026-01-01"), Some(20_454));
        assert_eq!(
            day_number("2026-03-01").unwrap() - day_number("2026-02-28").unwrap(),
            1
        );
        assert_eq!(
            day_number("2028-03-01").unwrap() - day_number("2028-02-28").unwrap(),
            2
        );
        assert_eq!(day_number("1999-01-01"), None);
    }
}
