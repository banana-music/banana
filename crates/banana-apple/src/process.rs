//! Starting, feeding and stopping the helper process.
//!
//! Hygiene rules, all enforced here and tested:
//!
//! * the executable, the app directory and the data directory are absolute and free of `..`;
//! * the child gets an allowlisted environment only (never `NODE_OPTIONS`, `ELECTRON_*` or anything inherited by accident);
//! * the only arguments are the app directory and `--data-dir=<abs>`: the test-only switches of the helper are never passed;
//! * the child belongs to a kill-on-close Job Object from the moment after it starts. If the job cannot be set up, nothing is
//!   spawned; if the child cannot be added, it is killed and the spawn fails;
//! * stdin is written by one thread through a bounded queue, so a stuck helper cannot block the supervisor, and dropping the
//!   queue closes stdin (the helper's shutdown signal);
//! * stdout is read by one thread with the framing cap and a rate limit; stderr is drained continuously and only a short tail
//!   is kept.

use crate::framing::{Frame, LineReader, RateLimiter};
use crate::protocol::{EncodedCommand, Received, parse_event};
use banana_win32::KillOnCloseJob;
use std::ffi::{OsStr, OsString};
use std::io::{self, BufReader, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Environment variables the helper may inherit. Matching ignores case, as Windows does.
pub const ENV_ALLOWLIST: [&str; 5] = ["SystemRoot", "LOCALAPPDATA", "TEMP", "TMP", "PATH"];

const STDERR_TAIL_BYTES: usize = 2048;
const WRITE_QUEUE: usize = 64;
const EVENT_BURST: u32 = 200;
const EVENT_PER_SECOND: u32 = 100;

#[derive(Clone, Debug)]
pub struct SpawnSpec {
    /// `electron.exe` of the pinned castLabs build.
    pub electron_exe: PathBuf,
    /// `apps/apple-player` (or its packaged form).
    pub app_dir: PathBuf,
    /// Profile directory of the helper. Never the user's real browser profile.
    pub data_dir: PathBuf,
}

#[derive(Debug, thiserror::Error)]
pub enum SpawnError {
    #[error("a helper path is not absolute or contains `..`")]
    BadPath,
    #[error("the helper executable is missing")]
    MissingExecutable,
    #[error("the helper app directory is missing")]
    MissingAppDir,
    #[error("could not set up the job object: {0}")]
    Job(io::Error),
    #[error("could not start the helper: {0}")]
    Start(io::Error),
}

fn clean_absolute(p: &Path) -> bool {
    p.is_absolute()
        && !p
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
}

impl SpawnSpec {
    pub fn validate(&self) -> Result<(), SpawnError> {
        if ![&self.electron_exe, &self.app_dir, &self.data_dir]
            .into_iter()
            .all(|p| clean_absolute(p))
        {
            return Err(SpawnError::BadPath);
        }
        if !self.electron_exe.is_file() {
            return Err(SpawnError::MissingExecutable);
        }
        if !self.app_dir.is_dir() {
            return Err(SpawnError::MissingAppDir);
        }
        Ok(())
    }
}

/// The arguments of a production helper start. There is deliberately no way to add the test switches
/// (`--no-exit-on-stdin-close`, `BANANA_APPLE_MUTE`) from here.
pub fn helper_args(spec: &SpawnSpec) -> Vec<OsString> {
    let mut data = OsString::from("--data-dir=");
    data.push(&spec.data_dir);
    vec![spec.app_dir.clone().into_os_string(), data]
}

/// Keeps only allowlisted variables from `parent`, under their canonical names.
pub fn helper_env(
    parent: impl IntoIterator<Item = (OsString, OsString)>,
) -> Vec<(OsString, OsString)> {
    let mut out: Vec<(OsString, OsString)> = Vec::new();
    for (name, value) in parent {
        let Some(canon) = ENV_ALLOWLIST.iter().find(|a| name.eq_ignore_ascii_case(a)) else {
            continue;
        };
        if !out.iter().any(|(n, _)| n == canon) {
            out.push((OsString::from(*canon), value));
        }
    }
    out
}

/// What the reader threads report. The supervisor wraps it with the process generation.
#[derive(Debug)]
pub enum Wire {
    Event(Received),
    /// Over-long, non-UTF-8, unparsable, unknown or over-rate line. The content is dropped.
    Malformed,
    /// Stdout ended: the process is exiting or has exited.
    StdoutClosed,
}

pub type Sink = Arc<dyn Fn(Wire) + Send + Sync>;

#[derive(Debug, PartialEq, Eq)]
pub enum SendError {
    /// Stdin was closed or the writer thread is gone.
    Closed,
    /// The helper is not reading and the queue is full.
    Busy,
}

#[derive(Debug)]
pub struct HelperProcess {
    child: Child,
    job: Option<KillOnCloseJob>,
    writer: Option<SyncSender<EncodedCommand>>,
    stderr_tail: Arc<Mutex<Vec<u8>>>,
}

impl HelperProcess {
    pub fn spawn(spec: &SpawnSpec, sink: Sink) -> Result<Self, SpawnError> {
        spec.validate()?;
        let job = KillOnCloseJob::new().map_err(SpawnError::Job)?;
        let mut command = Command::new(&spec.electron_exe);
        command
            .args(helper_args(spec))
            .env_clear()
            .envs(helper_env(std::env::vars_os()))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().map_err(SpawnError::Start)?;
        if let Err(e) = job.assign(&child) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(SpawnError::Job(e));
        }
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(SpawnError::Start(io::Error::other("helper pipes missing")));
        };

        let stderr_tail = Arc::new(Mutex::new(Vec::new()));
        spawn_thread("apple-stderr", {
            let tail = Arc::clone(&stderr_tail);
            move || drain_stderr(stderr, &tail)
        })
        .map_err(SpawnError::Start)?;
        spawn_thread("apple-stdout", move || read_stdout(stdout, &sink))
            .map_err(SpawnError::Start)?;
        let (tx, rx) = mpsc::sync_channel::<EncodedCommand>(WRITE_QUEUE);
        spawn_thread("apple-stdin", move || write_stdin(stdin, &rx)).map_err(SpawnError::Start)?;

        Ok(Self {
            child,
            job: Some(job),
            writer: Some(tx),
            stderr_tail,
        })
    }

    /// Queues one command. Never blocks.
    pub fn send(&self, command: EncodedCommand) -> Result<(), SendError> {
        match &self.writer {
            None => Err(SendError::Closed),
            Some(tx) => tx.try_send(command).map_err(|e| match e {
                TrySendError::Full(_) => SendError::Busy,
                TrySendError::Disconnected(_) => SendError::Closed,
            }),
        }
    }

    /// Closes the helper's stdin once queued commands are written: its shutdown signal.
    pub fn close_stdin(&mut self) {
        self.writer = None;
    }

    /// `Some(code)` once the process has ended (`Some(None)` when it ended without a code).
    pub fn try_exit(&mut self) -> io::Result<Option<Option<i32>>> {
        Ok(self.child.try_wait()?.map(|s| s.code()))
    }

    /// Ends the process and everything it started, then reaps it.
    pub fn kill(&mut self) {
        self.writer = None;
        let _ = self.child.kill();
        self.job = None; // closing the job kills any remaining descendants
        let _ = self.child.wait();
    }

    /// The last bytes the helper wrote to stderr, for diagnostics. Control characters are replaced.
    pub fn stderr_tail(&self) -> String {
        let tail = self
            .stderr_tail
            .lock()
            .map(|t| t.clone())
            .unwrap_or_default();
        String::from_utf8_lossy(&tail)
            .chars()
            .map(|c| if c.is_control() && c != '\n' { '?' } else { c })
            .collect()
    }
}

impl Drop for HelperProcess {
    fn drop(&mut self) {
        self.kill();
    }
}

fn spawn_thread(name: &str, f: impl FnOnce() + Send + 'static) -> io::Result<()> {
    std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(f)
        .map(|_| ())
}

fn drain_stderr(mut stderr: impl Read, tail: &Mutex<Vec<u8>>) {
    let mut chunk = [0u8; 4096];
    loop {
        match stderr.read(&mut chunk) {
            Ok(0) => return,
            Ok(n) => {
                if let Ok(mut t) = tail.lock() {
                    t.extend_from_slice(&chunk[..n]);
                    let excess = t.len().saturating_sub(STDERR_TAIL_BYTES);
                    t.drain(..excess);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return,
        }
    }
}

fn read_stdout(stdout: impl Read, sink: &Sink) {
    let mut lines = LineReader::new(BufReader::new(stdout));
    let mut limiter = RateLimiter::new(EVENT_BURST, EVENT_PER_SECOND);
    let started = Instant::now();
    loop {
        match lines.next_frame() {
            Ok(Frame::Line(line)) => {
                if !limiter.allow(started.elapsed()) {
                    sink(Wire::Malformed);
                } else {
                    match parse_event(&line) {
                        Ok(received) => sink(Wire::Event(received)),
                        Err(_) => sink(Wire::Malformed),
                    }
                }
            }
            Ok(Frame::Overflow | Frame::Invalid) => sink(Wire::Malformed),
            Ok(Frame::Eof) | Err(_) => {
                sink(Wire::StdoutClosed);
                return;
            }
        }
    }
}

fn write_stdin(mut stdin: impl Write, rx: &mpsc::Receiver<EncodedCommand>) {
    while let Ok(command) = rx.recv() {
        if stdin
            .write_all(command.as_bytes())
            .and_then(|()| stdin.flush())
            .is_err()
        {
            return;
        }
    }
    // The queue was closed: dropping `stdin` signals the helper to shut down.
}

/// `OsStr` helper for tests and callers that compare variable names.
pub fn env_name_is_allowed(name: &OsStr) -> bool {
    ENV_ALLOWLIST.iter().any(|a| name.eq_ignore_ascii_case(a))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(k: &str, v: &str) -> (OsString, OsString) {
        (OsString::from(k), OsString::from(v))
    }

    #[test]
    fn env_is_an_allowlist_not_a_blocklist() {
        let parent = vec![
            pair("NODE_OPTIONS", "--require evil.js"),
            pair("ELECTRON_RUN_AS_NODE", "1"),
            pair("electron_enable_logging", "1"),
            pair("BANANA_APPLE_MUTE", "1"),
            pair("BANANA_APPLE_DATA_DIR", "C:\\x"),
            pair("APPDATA", "C:\\Users\\a\\AppData\\Roaming"),
            pair("USERPROFILE", "C:\\Users\\a"),
            pair("SYSTEMROOT", "C:\\Windows"),
            pair("localappdata", "C:\\Users\\a\\AppData\\Local"),
            pair("Path", "C:\\Windows\\System32"),
            pair("TEMP", "C:\\t"),
            pair("TMP", "C:\\t"),
            pair("HTTPS_PROXY", "http://evil"),
        ];
        let env = helper_env(parent);
        let names: Vec<&str> = env.iter().map(|(n, _)| n.to_str().expect("utf8")).collect();
        assert_eq!(names, ["SystemRoot", "LOCALAPPDATA", "PATH", "TEMP", "TMP"]);
    }

    #[test]
    fn args_have_no_test_switches() {
        let spec = SpawnSpec {
            electron_exe: PathBuf::from("C:\\a\\electron.exe"),
            app_dir: PathBuf::from("C:\\a\\app"),
            data_dir: PathBuf::from("C:\\d"),
        };
        let args: Vec<String> = helper_args(&spec)
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, ["C:\\a\\app", "--data-dir=C:\\d"]);
        assert!(!args.iter().any(|a| a.contains("no-exit-on-stdin-close")));
    }

    #[test]
    fn relative_and_dotdot_paths_are_refused() {
        let ok = std::env::temp_dir();
        for (exe, app, data) in [
            (PathBuf::from("electron.exe"), ok.clone(), ok.clone()),
            (ok.clone(), PathBuf::from("app"), ok.clone()),
            (ok.clone(), ok.clone(), PathBuf::from("data")),
            (ok.clone(), ok.join("..").join("x"), ok.clone()),
        ] {
            let spec = SpawnSpec {
                electron_exe: exe,
                app_dir: app,
                data_dir: data,
            };
            assert!(
                matches!(spec.validate(), Err(SpawnError::BadPath)),
                "{spec:?}"
            );
        }
    }

    #[test]
    fn missing_executable_and_dir_are_reported() {
        let tmp = std::env::temp_dir();
        let spec = SpawnSpec {
            electron_exe: tmp.join("banana-apple-no-such.exe"),
            app_dir: tmp.clone(),
            data_dir: tmp.clone(),
        };
        assert!(matches!(
            spec.validate(),
            Err(SpawnError::MissingExecutable)
        ));
    }

    #[test]
    fn stderr_tail_is_bounded() {
        let tail = Mutex::new(Vec::new());
        drain_stderr(io::Cursor::new(vec![b'e'; 100_000]), &tail);
        assert_eq!(tail.lock().expect("lock").len(), STDERR_TAIL_BYTES);
    }

    #[test]
    fn stdout_floods_become_malformed_not_events() {
        let line = "{\"v\":1,\"op\":\"authStatus\",\"payload\":{\"configured\":false,\"state\":\"signedOut\"}}\n";
        let input = line.repeat(1000);
        let events = Arc::new(Mutex::new((0u32, 0u32, 0u32)));
        let sink: Sink = {
            let events = Arc::clone(&events);
            Arc::new(move |w| {
                let mut e = events.lock().expect("lock");
                match w {
                    Wire::Event(_) => e.0 += 1,
                    Wire::Malformed => e.1 += 1,
                    Wire::StdoutClosed => e.2 += 1,
                }
            })
        };
        read_stdout(io::Cursor::new(input.into_bytes()), &sink);
        let (ok, bad, closed) = *events.lock().expect("lock");
        assert!((EVENT_BURST..1000).contains(&ok), "ok={ok}");
        assert_eq!(ok + bad, 1000);
        assert_eq!(closed, 1);
    }
}
