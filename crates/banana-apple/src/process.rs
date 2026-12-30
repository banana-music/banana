//! Starting, feeding and stopping the helper process.
//!
//! Hygiene rules, all enforced here and tested:
//!
//! * the executable, the app directory and the data directory are absolute and free of `..`;
//! * the child gets an allowlisted environment only (never `NODE_OPTIONS`, `ELECTRON_*` or anything inherited by accident);
//! * the only arguments are the app directory and `--data-dir=<abs>`: the test-only switches of the helper are never passed;
//! * the child is created inside a kill-on-close Job Object, so it is in the job before its first instruction and nothing it
//!   starts can be outside it (`banana_win32::spawn_in_job`: `CreateProcessW` with a job list). If the job cannot be set up,
//!   nothing is spawned. The child inherits exactly its three pipe ends and no other handle of Banana. On a Mac, a process
//!   group with a keeper takes the place of the job (`banana-win32/src/job_mac.rs`);
//! * stdin is written by one thread through a bounded queue, so a stuck helper cannot block the supervisor, and dropping the
//!   queue closes stdin (the helper's shutdown signal);
//! * stdout is read by one thread with the framing cap and a rate limit; stderr is drained continuously and only a short tail
//!   is kept. The tail leaves this module only through [`HelperProcess::stderr_tail`]: control and bidirectional characters
//!   replaced, credential-shaped lines filtered, every line prefixed, for the local diagnostics buffer and nothing else;
//! * a packaged helper starts only when its folder holds exactly the files Banana was built with ([`crate::integrity`]), and
//!   those files stay locked against changes from then on, also between two runs;
//! * [`HelperProcess::spawn`] is crate-private and refuses while [`crate::APPLE_HOST_ENABLED`] is `false`.

use crate::framing::{Frame, LineReader, RateLimiter};
use crate::integrity::{HeldFiles, HelperFiles, IntegrityError, folder_of};
use crate::protocol::{EncodedCommand, Received, parse_event};
use banana_win32::{ChildProcess, KillOnCloseJob, SpawnRequest, SpawnedProcess, spawn_in_job};
use std::ffi::OsString;
use std::io::{self, BufReader, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Environment variables the helper may inherit. Matching ignores case on Windows, as Windows does.
/// Without the drive and `ProgramData`, Windows and graphics driver code in the helper makes its cache folders under
/// Banana's own folder, one of them literally named `%SystemDrive%`, and an uninstall would leave them there.
#[cfg(not(target_os = "macos"))]
pub const ENV_ALLOWLIST: [&str; 7] = [
    "SystemRoot",
    "SystemDrive",
    "ProgramData",
    "LOCALAPPDATA",
    "TEMP",
    "TMP",
    "PATH",
];
/// On a Mac: the user's folder and their private folder for temporary files. Everything else comes from the system itself.
#[cfg(target_os = "macos")]
pub const ENV_ALLOWLIST: [&str; 2] = ["HOME", "TMPDIR"];

const STDERR_TAIL_BYTES: usize = 2048;
/// Prefix of every diagnostic line, so a line from the helper cannot pass as a line of Banana's own log.
pub const STDERR_PREFIX: &str = "apple-helper: ";
const DIAGNOSTIC_LINES: usize = 20;
const DIAGNOSTIC_LINE_CHARS: usize = 200;
/// How long to wait for the stderr reader after the process has ended.
const STDERR_SETTLE: Duration = Duration::from_millis(250);
const WRITE_QUEUE: usize = 64;
const EVENT_BURST: u32 = 200;
const EVENT_PER_SECOND: u32 = 100;

#[derive(Clone, Debug)]
pub struct SpawnSpec {
    /// The program of the pinned castLabs Electron build: `integrity::PROGRAM` when packaged, else `electron.exe`.
    pub electron_exe: PathBuf,
    /// `apps/apple-player` (or its packaged form).
    pub app_dir: PathBuf,
    /// Profile directory of the helper. Never the user's real browser profile.
    pub data_dir: PathBuf,
    /// The files of the packaged helper, checked before it starts. `None` only for the development copy, which a developer
    /// edits and `npm run setup` verifies.
    pub files: Option<HelperFiles>,
}

#[derive(Debug, thiserror::Error)]
pub enum SpawnError {
    #[error("the Apple Music helper is not enabled in this build")]
    Disabled,
    #[error("a helper path is not absolute or contains `..`")]
    BadPath,
    #[error("the helper executable is missing")]
    MissingExecutable,
    #[error("the helper app directory is missing")]
    MissingAppDir,
    #[error("the installed helper was not started: {0}")]
    Untrusted(IntegrityError),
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

    /// Checks the packaged helper's files and returns them open, so they cannot change while the helper runs. `held` is what
    /// the start before this one returned.
    fn hold_files(&self, held: HeldFiles) -> Result<HeldFiles, IntegrityError> {
        let Some(files) = &self.files else {
            return Ok(held);
        };
        // Canonical paths: near the length limit one of the two can carry the `\\?\` prefix and the other not.
        let folder = folder_of(&self.electron_exe).and_then(|p| p.canonicalize().ok());
        let app = self.app_dir.canonicalize().ok();
        match (folder, app) {
            (Some(folder), Some(app)) if app.starts_with(&folder) => files.verify(&folder, held),
            _ => Err(IntegrityError::AppOutside),
        }
    }
}

/// The arguments of a production helper start. There is deliberately no way to add the test switches
/// (`--no-exit-on-stdin-close`, `BANANA_APPLE_MUTE`) from here.
pub fn helper_args(spec: &SpawnSpec) -> Vec<OsString> {
    args_with(spec, token_server())
}

fn args_with(spec: &SpawnSpec, server: Option<&str>) -> Vec<OsString> {
    let mut data = OsString::from("--data-dir=");
    data.push(&spec.data_dir);
    let mut args = vec![spec.app_dir.clone().into_os_string(), data];
    if let Some(server) = server {
        args.push(OsString::from(format!("--token-server={server}")));
    }
    args
}

/// The backup token server of this build: `BANANA_APPLE_TOKEN_SERVER` at build time, such as `https://tokens.example.com`.
/// Empty by default, and then the helper is never told of a server. The helper checks the address itself.
pub fn token_server() -> Option<&'static str> {
    option_env!("BANANA_APPLE_TOKEN_SERVER")
        .map(str::trim)
        .filter(|server| !server.is_empty())
}

/// Keeps only allowlisted variables from `parent`, under their canonical names.
pub fn helper_env(
    parent: impl IntoIterator<Item = (OsString, OsString)>,
) -> Vec<(OsString, OsString)> {
    let mut out: Vec<(OsString, OsString)> = Vec::new();
    for (name, value) in parent {
        let is = |allowed: &&&str| {
            if cfg!(target_os = "macos") {
                name == ***allowed
            } else {
                name.eq_ignore_ascii_case(allowed)
            }
        };
        let Some(canon) = ENV_ALLOWLIST.iter().find(is) else {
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
    child: ChildProcess,
    job: Option<KillOnCloseJob>,
    writer: Option<SyncSender<EncodedCommand>>,
    stderr_tail: Arc<StderrTail>,
}

/// The last bytes of the helper's stderr and whether the reader has seen the end of the stream.
#[derive(Debug, Default)]
struct StderrTail {
    /// The kept bytes and whether older bytes were dropped (so the first line may be a fragment).
    bytes: Mutex<(Vec<u8>, bool)>,
    done: AtomicBool,
}

impl HelperProcess {
    /// Starts the helper. Crate-private, and a no-op error while the Apple host is not enabled. The caller keeps the checked
    /// files in `files` for as long as the helper may run, and hands them in again for the next start.
    pub(crate) fn spawn(
        spec: &SpawnSpec,
        files: &mut HeldFiles,
        sink: Sink,
    ) -> Result<Self, SpawnError> {
        if !crate::APPLE_HOST_ENABLED {
            return Err(SpawnError::Disabled);
        }
        Self::start_process(spec, files, sink)
    }

    /// Test builds only: start the helper while the gate is closed, as the supervisor tests do through `start_unchecked`.
    #[cfg(test)]
    pub(crate) fn spawn_ungated(
        spec: &SpawnSpec,
        files: &mut HeldFiles,
        sink: Sink,
    ) -> Result<Self, SpawnError> {
        Self::start_process(spec, files, sink)
    }

    fn start_process(
        spec: &SpawnSpec,
        files: &mut HeldFiles,
        sink: Sink,
    ) -> Result<Self, SpawnError> {
        spec.validate()?;
        *files = spec
            .hold_files(std::mem::take(files))
            .map_err(SpawnError::Untrusted)?;
        let job = KillOnCloseJob::new().map_err(SpawnError::Job)?;
        let args = helper_args(spec);
        let env = helper_env(std::env::vars_os());
        let SpawnedProcess {
            process: child,
            stdin,
            stdout,
            stderr,
        } = spawn_in_job(
            &job,
            &SpawnRequest {
                exe: &spec.electron_exe,
                args: &args,
                env: &env,
            },
        )
        .map_err(SpawnError::Start)?;

        let stderr_tail = Arc::new(StderrTail::default());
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
        Ok(self.child.try_wait()?.map(Some))
    }

    /// Ends the process and everything it started, then reaps it.
    pub fn kill(&mut self) {
        self.writer = None;
        let _ = self.child.kill();
        self.job = None; // closing the job kills any remaining descendants
        let _ = self.child.wait();
    }

    /// The last lines the helper wrote to stderr, safe for a local log: see [`diagnostic_lines`]. Local diagnostics only; this
    /// text never goes into a notice, an event or anything that leaves the machine.
    pub fn stderr_tail(&self) -> Vec<String> {
        let (bytes, cut) = self
            .stderr_tail
            .bytes
            .lock()
            .map(|t| t.clone())
            .unwrap_or_default();
        diagnostic_lines(&bytes, cut)
    }

    /// Like [`Self::stderr_tail`] for a process that has just ended: waits a moment for the reader to finish.
    pub fn stderr_tail_after_exit(&self) -> Vec<String> {
        let end = Instant::now() + STDERR_SETTLE;
        while !self.stderr_tail.done.load(Ordering::Acquire) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        self.stderr_tail()
    }
}

/// Characters that could hide or reorder text in a log: controls, line and paragraph separators, zero-width characters, and
/// the bidirectional marks and overrides.
fn is_log_unsafe(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{061C}'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'
                | '\u{2066}'..='\u{2069}'
                | '\u{FEFF}'
        )
}

fn is_blob_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b'_' | b'-')
}

fn is_b64url(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')
}

/// The scrub the helper applies to its own output (`looksSecret` in `apps/apple-player/lib/protocol.js`): a JWT start
/// (`eyJ` + 8 or more base64url characters, a dot, 8 or more more, a dot) or any run of 200 or more base64-ish characters.
pub fn looks_secret(text: &str) -> bool {
    let bytes = text.as_bytes();
    let run =
        |from: usize, ok: fn(u8) -> bool| bytes[from..].iter().take_while(|b| ok(**b)).count();
    let mut from = 0;
    while let Some(at) = text[from..].find("eyJ") {
        let start = from + at + 3;
        let first = run(start, is_b64url);
        if first >= 8 && bytes.get(start + first) == Some(&b'.') {
            let second_start = start + first + 1;
            let second = run(second_start, is_b64url);
            if second >= 8 && bytes.get(second_start + second) == Some(&b'.') {
                return true;
            }
        }
        from = start;
    }
    let mut longest = 0usize;
    for b in bytes {
        longest = if is_blob_char(*b) { longest + 1 } else { 0 };
        if longest >= 200 {
            return true;
        }
    }
    false
}

/// Runs of this many base64 or base64url characters are replaced by `[redacted]` in every kept line.
const REDACT_RUN: usize = 32;

/// Replaces every run of [`REDACT_RUN`] or more base64 or base64url characters with `[redacted]`. The rest of the line stays.
fn redact_runs(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut run_start: Option<usize> = None;
    let flush = |out: &mut String, from: usize, to: usize| {
        if to - from >= REDACT_RUN {
            out.push_str("[redacted]");
        } else {
            out.push_str(&line[from..to]);
        }
    };
    for (at, c) in line.char_indices() {
        let blob = u8::try_from(c).is_ok_and(is_blob_char);
        match (blob, run_start) {
            (true, None) => run_start = Some(at),
            (false, Some(from)) => {
                flush(&mut out, from, at);
                run_start = None;
                out.push(c);
            }
            (false, None) => out.push(c),
            (true, Some(_)) => {}
        }
    }
    if let Some(from) = run_start {
        flush(&mut out, from, line.len());
    }
    out
}

/// Byte ranges of the credential-shaped parts of `text`: a JWT (from `eyJ` through the end of its signature) or a run of 200 or
/// more base64 characters. `looks_secret(text)` is true exactly when this is not empty.
fn secret_spans(text: &str) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let run =
        |from: usize, ok: fn(u8) -> bool| bytes[from..].iter().take_while(|b| ok(**b)).count();
    let mut spans = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find("eyJ") {
        let begin = from + at;
        let start = begin + 3;
        let first = run(start, is_b64url);
        let mut next = start + 1;
        if first >= 8 && bytes.get(start + first) == Some(&b'.') {
            let second_start = start + first + 1;
            let second = run(second_start, is_b64url);
            if second >= 8 && bytes.get(second_start + second) == Some(&b'.') {
                let signature = second_start + second + 1;
                let end = signature + run(signature, is_b64url);
                spans.push((begin, end));
                next = end;
            }
        }
        from = next;
    }
    let mut run_start = None;
    for (at, b) in bytes.iter().copied().chain(std::iter::once(0)).enumerate() {
        match (is_blob_char(b), run_start) {
            (true, None) => run_start = Some(at),
            (false, Some(begin)) => {
                if at - begin >= 200 {
                    spans.push((begin, at));
                }
                run_start = None;
            }
            _ => {}
        }
    }
    spans
}

/// A character a wrapped token or key line can consist of: base64, base64url and the JWT dot.
fn is_token_char(b: u8) -> bool {
    is_blob_char(b) || b == b'.'
}

/// A line, trimmed of ASCII whitespace, made only of token characters.
fn token_only(line: &str) -> bool {
    !line.is_empty() && line.bytes().all(is_token_char)
}

/// Which of `lines` (already stripped of log-unsafe characters) must be shown as `[filtered]`:
///
/// * every line a credential overlaps, with all lines trimmed of ASCII whitespace and joined without separators, so neither
///   wrapping nor indentation or trailing spaces on wrapped lines hide a token;
/// * every run of two or more consecutive token-only lines that adds up to [`REDACT_RUN`] characters, a token or key
///   wrapped with its start (and its `eyJ`) out of sight;
/// * after a cut that may have split a token (`fragment_open`), the token-only lines right after the fragment, of any length.
fn filtered_lines(lines: &[String], fragment_open: bool) -> Vec<bool> {
    let probe: Vec<&str> = lines
        .iter()
        .map(|l| l.trim_matches(|c: char| c.is_ascii_whitespace()))
        .collect();
    let mut filtered = vec![false; lines.len()];

    let spans = secret_spans(&probe.concat());
    let mut start = 0usize;
    for (line, flag) in probe.iter().zip(filtered.iter_mut()) {
        let end = start + line.len();
        *flag = spans.iter().any(|(s, e)| *s < end && *e > start);
        start = end;
    }

    // Runs are counted among the lines no credential overlaps: a line next to a token that was found is not part of it (a
    // `before.` above an `eyJ` line), and the found token is filtered already.
    let spare: Vec<bool> = probe
        .iter()
        .zip(&filtered)
        .map(|(l, f)| !f && token_only(l))
        .collect();
    let mut i = 0;
    while i < probe.len() {
        let run = spare[i..].iter().take_while(|s| **s).count();
        let chars: usize = probe[i..i + run].iter().map(|l| l.len()).sum();
        if run >= 2 && chars >= REDACT_RUN {
            filtered[i..i + run].iter_mut().for_each(|f| *f = true);
        }
        i += run.max(1);
    }

    if fragment_open {
        for (line, flag) in probe.iter().zip(filtered.iter_mut()) {
            if !token_only(line) {
                break;
            }
            *flag = true;
        }
    }
    filtered
}

/// Turns raw stderr bytes into log lines: the last few lines only, control and bidi characters replaced by `?`, every run of
/// 32 or more base64 characters replaced by `[redacted]`, each line capped and prefixed with [`STDERR_PREFIX`].
///
/// Credentials are looked for in text with the log-unsafe characters deleted (not replaced), so zero-width or bidi characters
/// slipped into a token do not hide it. A token can be wrapped over any number of lines, so all lines of the buffer are
/// scanned (see `filtered_lines`) before the last [`DIAGNOSTIC_LINES`] are kept: a token whose start falls before the window
/// is still found. Every line a credential overlaps is replaced by `[filtered]`. A line that only borders a credential is
/// kept; a line that starts with token characters right after one is overlapped, because there is no telling where the token
/// ends.
/// `cut` says older bytes were dropped, so the first line is a fragment and is skipped. If the fragment ends in a token
/// character, a token may run on into the next lines, so the token-only lines right after it are filtered.
pub fn diagnostic_lines(bytes: &[u8], cut: bool) -> Vec<String> {
    let text = String::from_utf8_lossy(bytes);
    let mut lines = text.split('\n');
    let fragment_open = cut
        && lines.next().is_some_and(|f| {
            f.trim_end_matches(|c: char| c.is_ascii_whitespace() || is_log_unsafe(c))
                .bytes()
                .last()
                .is_some_and(is_token_char)
        });
    let kept: Vec<&str> = lines
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !l.trim().is_empty())
        .collect();

    // Each line twice: with the unsafe characters deleted (for detection and redaction) and replaced (for display).
    let stripped: Vec<String> = kept
        .iter()
        .map(|l| l.chars().filter(|c| !is_log_unsafe(*c)).collect())
        .collect();
    let filtered = filtered_lines(&stripped, fragment_open);

    let from = kept.len().saturating_sub(DIAGNOSTIC_LINES);
    let mut out = Vec::with_capacity(kept.len() - from);
    for ((raw, line), filtered) in kept[from..]
        .iter()
        .zip(&stripped[from..])
        .zip(&filtered[from..])
    {
        let shown: String = raw
            .chars()
            .map(|c| if is_log_unsafe(c) { '?' } else { c })
            .collect();
        let body = if *filtered {
            "[filtered]".to_owned()
        } else {
            let redacted = redact_runs(line);
            // A line with nothing redacted is shown with `?` where unsafe characters were, so they stay visible.
            let text = if redacted == *line {
                shown.as_str()
            } else {
                redacted.as_str()
            };
            text.chars().take(DIAGNOSTIC_LINE_CHARS).collect()
        };
        out.push(format!("{STDERR_PREFIX}{body}"));
    }
    out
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

fn drain_stderr(mut stderr: impl Read, tail: &StderrTail) {
    let mut chunk = [0u8; 4096];
    loop {
        match stderr.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                if let Ok(mut t) = tail.bytes.lock() {
                    t.0.extend_from_slice(&chunk[..n]);
                    let excess = t.0.len().saturating_sub(STDERR_TAIL_BYTES);
                    if excess > 0 {
                        t.0.drain(..excess);
                        t.1 = true;
                    }
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    tail.done.store(true, Ordering::Release);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(k: &str, v: &str) -> (OsString, OsString) {
        (OsString::from(k), OsString::from(v))
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn env_on_a_mac_is_two_folders_and_nothing_else() {
        let parent = vec![
            pair("NODE_OPTIONS", "--require evil.js"),
            pair("ELECTRON_RUN_AS_NODE", "1"),
            pair("DYLD_INSERT_LIBRARIES", "/evil.dylib"),
            pair("BANANA_APPLE_MUTE", "1"),
            pair("home", "/not/this"),
            pair("HOME", "/Users/a"),
            pair("PATH", "/opt/bin:/usr/bin"),
            pair("TMPDIR", "/var/folders/a/T/"),
            pair("USER", "a"),
            pair("https_proxy", "http://evil"),
            pair("ALL_PROXY", "http://evil"),
            pair("HTTPS_PROXY", "http://evil"),
            pair("HTTP_PROXY", "http://evil"),
        ];
        assert_eq!(
            helper_env(parent),
            [
                pair("HOME", "/Users/a"),
                pair("TMPDIR", "/var/folders/a/T/")
            ]
        );
    }

    #[cfg(not(target_os = "macos"))]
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
            pair("SystemDrive", "C:"),
            pair("ALLUSERSPROFILE", "C:\\ProgramData"),
            pair("ProgramData", "C:\\ProgramData"),
            pair("localappdata", "C:\\Users\\a\\AppData\\Local"),
            pair("Path", "C:\\Windows\\System32"),
            pair("TEMP", "C:\\t"),
            pair("TMP", "C:\\t"),
            pair("HTTPS_PROXY", "http://evil"),
        ];
        let env = helper_env(parent);
        let names: Vec<&str> = env.iter().map(|(n, _)| n.to_str().expect("utf8")).collect();
        assert_eq!(
            names,
            [
                "SystemRoot",
                "SystemDrive",
                "ProgramData",
                "LOCALAPPDATA",
                "PATH",
                "TEMP",
                "TMP"
            ]
        );
    }

    #[test]
    fn args_have_no_test_switches() {
        let spec = SpawnSpec {
            electron_exe: PathBuf::from("C:\\a\\electron.exe"),
            app_dir: PathBuf::from("C:\\a\\app"),
            data_dir: PathBuf::from("C:\\d"),
            files: None,
        };
        let args: Vec<String> = helper_args(&spec)
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let plain = ["C:\\a\\app", "--data-dir=C:\\d"];
        // A build without a server address, which is the default, passes nothing about one.
        assert_eq!(args_with(&spec, None), plain.map(OsString::from));
        assert_eq!(
            args_with(&spec, Some("https://tokens.example.test"))[2],
            "--token-server=https://tokens.example.test"
        );
        assert_eq!(args.len(), 2 + usize::from(token_server().is_some()));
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
                files: None,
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
            files: None,
        };
        assert!(matches!(
            spec.validate(),
            Err(SpawnError::MissingExecutable)
        ));
    }

    #[test]
    fn stderr_tail_is_bounded() {
        let tail = StderrTail::default();
        drain_stderr(io::Cursor::new(vec![b'e'; 100_000]), &tail);
        let (bytes, cut) = tail.bytes.lock().expect("lock").clone();
        assert_eq!(bytes.len(), STDERR_TAIL_BYTES);
        assert!(cut, "dropped bytes are remembered");
        assert!(tail.done.load(Ordering::Acquire));
    }

    #[test]
    fn spawn_validates_the_spec_while_the_gate_is_on() {
        let tmp = std::env::temp_dir();
        let spec = SpawnSpec {
            electron_exe: tmp.join("banana-apple-no-such.exe"),
            app_dir: tmp.clone(),
            data_dir: tmp,
            files: None,
        };
        let sink: Sink = Arc::new(|_| {});
        assert!(matches!(
            spec.validate(),
            Err(SpawnError::MissingExecutable)
        ));
        assert!(matches!(
            HelperProcess::spawn(&spec, &mut HeldFiles::default(), sink),
            Err(SpawnError::MissingExecutable)
        ));
    }

    fn jwt_text() -> String {
        format!(
            "eyJ{}.{}.{}",
            "a".repeat(20),
            "b".repeat(40),
            "c".repeat(30)
        )
    }

    #[test]
    fn spans_agree_with_looks_secret() {
        let samples = [
            jwt_text(),
            format!("a {} b", jwt_text()),
            "x".repeat(200),
            "x".repeat(199),
            "eyJshort.also.short".to_owned(),
            "plain text".to_owned(),
            format!("{} and {}", jwt_text(), "y".repeat(210)),
        ];
        for sample in samples {
            assert_eq!(
                looks_secret(&sample),
                !secret_spans(&sample).is_empty(),
                "{sample}"
            );
        }
        let token = jwt_text();
        assert_eq!(secret_spans(&token), [(0, token.len())]);
    }

    #[test]
    fn the_secret_scrub_matches_the_helpers() {
        assert!(looks_secret(&jwt_text()));
        assert!(looks_secret(&format!("token {} end", jwt_text())));
        assert!(looks_secret(&"x".repeat(200)));
        assert!(looks_secret(&format!("a+b/c={}", "Q".repeat(200))));
        assert!(!looks_secret(&"x".repeat(199)));
        assert!(!looks_secret("eyJshort.also.short"));
        assert!(!looks_secret("eyJabcdefgh.abcdefgh no second dot"));
        assert!(!looks_secret(
            "GPU process exited unexpectedly: exit_code=-1073741819"
        ));
    }

    #[test]
    fn diagnostic_lines_are_prefixed_clean_and_scrubbed() {
        let raw = format!(
            "plain line\r\nbidi \u{202E}evil\u{2066}x\u{200B} ctl \u{1b}[31m\nsecret {}\n\n   \nblob {}\n",
            jwt_text(),
            "z".repeat(250)
        );
        let lines = diagnostic_lines(raw.as_bytes(), false);
        assert_eq!(
            lines,
            [
                "apple-helper: plain line",
                "apple-helper: bidi ?evil?x? ctl ?[31m",
                "apple-helper: [filtered]",
                "apple-helper: [filtered]",
            ]
        );
        for line in &lines {
            assert!(line.starts_with(STDERR_PREFIX));
            assert!(!line.chars().any(is_log_unsafe));
        }
    }

    fn token_parts() -> (String, String, String) {
        (
            format!("eyJ{}", "a".repeat(20)),
            "b".repeat(40),
            "c".repeat(30),
        )
    }

    /// Splits `token` into two lines at `at`, with surrounding ordinary lines, and runs the redaction over the stderr text.
    fn split_across_lines(token: &str, at: usize) -> Vec<String> {
        let raw = format!("before.\n{}\n{}\n>> after\n", &token[..at], &token[at..]);
        diagnostic_lines(raw.as_bytes(), false)
    }

    #[test]
    fn a_token_split_across_two_lines_is_filtered_on_both_lines() {
        let (head, payload, sig) = token_parts();
        let token = format!("{head}.{payload}.{sig}");
        let first_dot = head.len();
        let second_dot = head.len() + 1 + payload.len();
        // In the middle of a part, at the first dot (before and after it), at the second dot (before and after it).
        for at in [
            5,
            first_dot,
            first_dot + 1,
            first_dot + 20,
            second_dot,
            second_dot + 1,
            second_dot + 10,
        ] {
            let lines = split_across_lines(&token, at);
            assert_eq!(
                lines,
                [
                    "apple-helper: before.",
                    "apple-helper: [filtered]",
                    "apple-helper: [filtered]",
                    "apple-helper: >> after",
                ],
                "split at {at}"
            );
        }
    }

    /// A JWT-shaped token of the real size: header, payload and a 86 character signature.
    fn long_token() -> String {
        format!(
            "eyJ{}.{}.{}",
            "h".repeat(34),
            "p".repeat(120),
            "s".repeat(86)
        )
    }

    fn wrapped(text: &str, width: usize) -> Vec<String> {
        text.as_bytes()
            .chunks(width)
            .map(|c| String::from_utf8(c.to_vec()).expect("ascii"))
            .collect()
    }

    #[test]
    fn a_token_wrapped_over_many_lines_is_filtered_on_every_line() {
        let token = long_token();
        let parts = wrapped(&token, 30);
        assert_eq!(parts.len(), 9);
        let raw = format!("before.\n{}\n>> after\n", parts.join("\n"));
        let lines = diagnostic_lines(raw.as_bytes(), false);
        assert_eq!(lines.len(), 11);
        assert_eq!(lines[0], "apple-helper: before.");
        for line in &lines[1..10] {
            assert_eq!(line, "apple-helper: [filtered]");
        }
        assert_eq!(lines[10], "apple-helper: >> after");
        let all = lines.join("\n");
        assert!(!all.contains("hhhh") && !all.contains("pppp") && !all.contains("ssss"));
    }

    #[test]
    fn zero_width_characters_inside_a_token_do_not_hide_it() {
        let token = long_token();
        let spaced: String = token
            .as_bytes()
            .chunks(20)
            .map(|c| String::from_utf8(c.to_vec()).expect("ascii"))
            .collect::<Vec<_>>()
            .join("\u{200B}");
        let raw = format!("Authorization: {spaced}\n(next line)\n");
        let lines = diagnostic_lines(raw.as_bytes(), false);
        assert_eq!(
            lines,
            ["apple-helper: [filtered]", "apple-helper: (next line)"]
        );
        // The same trick on a plain 40 character run: the run is redacted and the rest of the line stays.
        let run = format!("{}\u{200B}{}", "A".repeat(20), "B".repeat(20));
        let raw = format!("key {run} end\n");
        let lines = diagnostic_lines(raw.as_bytes(), false);
        assert_eq!(lines, ["apple-helper: key [redacted] end"]);
        // Bidi controls and a deleted control character between token parts are handled the same way.
        let mixed = format!(
            "{}\u{202E}{}\u{1b}{}",
            &token[..60],
            &token[60..140],
            &token[140..]
        );
        let lines = diagnostic_lines(mixed.as_bytes(), false);
        assert_eq!(lines, ["apple-helper: [filtered]"]);
    }

    #[test]
    fn a_line_that_continues_a_token_is_filtered_even_when_it_looks_ordinary() {
        let token = long_token();
        // The last 12 characters of the signature sit on the next line, followed by text.
        let cut = token.len() - 12;
        let raw = format!("{}\n{} trailing words\n", &token[..cut], &token[cut..]);
        let lines = diagnostic_lines(raw.as_bytes(), false);
        assert_eq!(
            lines,
            ["apple-helper: [filtered]", "apple-helper: [filtered]"]
        );
    }

    #[test]
    fn ordinary_crash_output_and_paths_survive_redaction() {
        let raw = [
            "[1216/101500.123:ERROR:crash.cc(77)] GPU process exited unexpectedly: exit_code=-1073741819",
            "C:\\Users\\someone\\AppData\\Local\\Banana\\apple-player\\Cache\\Cache_Data\\f_000123",
            "C:\\Program Files\\WindowsApps\\Microsoft.WindowsTerminal_1.21.2361.0_x64__8wekyb3d8bbwe\\wt.exe",
            "    at Object.<anonymous> (node:internal/modules/cjs/loader:1554:14)",
            "Error: ENOENT: no such file or directory, open 'C:\\data\\player\\state.json'",
            "https://js-cdn.music.apple.com/musickit/v3/musickit.js",
        ];
        let text = format!("{}\n", raw.join("\n"));
        let lines = diagnostic_lines(text.as_bytes(), false);
        let expected: Vec<String> = raw.iter().map(|l| format!("apple-helper: {l}")).collect();
        assert_eq!(lines, expected);
        // Twenty lines of ordinary text do not add up to a credential.
        let many: String = (0..20)
            .map(|i| format!("worker {i} finished the task and reported nothing unusual\n"))
            .collect();
        let lines = diagnostic_lines(many.as_bytes(), false);
        assert_eq!(lines.len(), 20);
        assert!(
            lines
                .iter()
                .all(|l| !l.contains("[filtered]") && !l.contains("[redacted]"))
        );
    }

    #[test]
    fn a_long_base64_blob_split_across_two_lines_is_filtered_on_both_lines() {
        let blob = "Qw3+/x=".repeat(30);
        let lines = split_across_lines(&blob, 100);
        assert_eq!(lines[1], "apple-helper: [filtered]");
        assert_eq!(lines[2], "apple-helper: [filtered]");
    }

    #[test]
    fn a_32_character_run_in_normal_text_is_redacted_and_the_line_kept() {
        let run32 = "AbCdEfGhIjKlMnOpQrStUvWxYz012345";
        assert_eq!(run32.len(), 32);
        let raw = format!(
            "request failed for key {run32} on host\nshort {} stays\nurl-safe {} and {}\n",
            &run32[..31],
            "a-b_c".repeat(7),
            "x".repeat(40)
        );
        let lines = diagnostic_lines(raw.as_bytes(), false);
        assert_eq!(
            lines,
            [
                "apple-helper: request failed for key [redacted] on host",
                &format!("apple-helper: short {} stays", &run32[..31]),
                "apple-helper: url-safe [redacted] and [redacted]",
            ]
        );
    }

    #[test]
    fn redaction_keeps_ordinary_lines_untouched() {
        let raw = "GPU process exited unexpectedly: exit_code=-1073741819\n[1216/101500.123:ERROR:crash.cc(77)] gone\n";
        let lines = diagnostic_lines(raw.as_bytes(), false);
        assert_eq!(
            lines,
            [
                "apple-helper: GPU process exited unexpectedly: exit_code=-1073741819",
                "apple-helper: [1216/101500.123:ERROR:crash.cc(77)] gone",
            ]
        );
    }

    /// A token wrapped over 9 lines, then 15 ordinary lines: the 20-line window starts inside the token, so only its tail is
    /// shown, with no `eyJ` in sight.
    #[test]
    fn a_wrapped_token_whose_start_falls_outside_the_window_is_filtered() {
        let parts = wrapped(&long_token(), 30);
        assert_eq!(parts.len(), 9);
        let after: Vec<String> = (0..15)
            // Not starting with token characters: a line that does is taken as the token's continuation (tested above).
            .map(|i| format!("[{i}] worker finished the task"))
            .collect();
        let raw = format!("before.\n{}\n{}\n", parts.join("\n"), after.join("\n"));
        let lines = diagnostic_lines(raw.as_bytes(), false);
        assert_eq!(lines.len(), 20);
        for line in &lines[..5] {
            assert_eq!(line, "apple-helper: [filtered]");
        }
        for (line, want) in lines[5..].iter().zip(&after) {
            assert_eq!(line, &format!("apple-helper: {want}"));
        }
    }

    /// The buffer was cut inside a token: its start, `eyJ` included, is gone with the dropped bytes.
    #[test]
    fn token_lines_right_after_a_cut_fragment_are_filtered() {
        let token = long_token();
        let parts = wrapped(&token[50..], 30);
        let raw = format!("{}\nnext ordinary line\n", parts.join("\n"));
        let lines = diagnostic_lines(raw.as_bytes(), true);
        let tail = parts.len() - 1;
        assert_eq!(lines.len(), tail + 1);
        for line in &lines[..tail] {
            assert_eq!(line, "apple-helper: [filtered]");
        }
        assert_eq!(lines[tail], "apple-helper: next ordinary line");
        // A tail shorter than 32 characters on its own line is filtered too.
        let raw = format!(
            "x{}\n{}\nnext ordinary line\n",
            &token[..200],
            &token[200..203]
        );
        let lines = diagnostic_lines(raw.as_bytes(), true);
        assert_eq!(
            lines,
            [
                "apple-helper: [filtered]",
                "apple-helper: next ordinary line"
            ]
        );
        // A fragment that ends outside a token does not affect the next line.
        let lines = diagnostic_lines(b"half a line)\nwhole\n", true);
        assert_eq!(lines, ["apple-helper: whole"]);
    }

    #[test]
    fn indentation_and_trailing_spaces_on_wrapped_lines_do_not_hide_a_token() {
        let parts = wrapped(&long_token(), 30);
        for (name, before, after) in [
            ("indented", "    ", ""),
            ("trailing spaces", "", "   "),
            ("both", "\t", " \t"),
        ] {
            let body: Vec<String> = parts
                .iter()
                .map(|p| format!("{before}{p}{after}"))
                .collect();
            let raw = format!("before.\n{}\n>> after\n", body.join("\n"));
            let lines = diagnostic_lines(raw.as_bytes(), false);
            assert_eq!(lines.len(), 11, "{name}");
            assert_eq!(lines[0], "apple-helper: before.", "{name}");
            for line in &lines[1..10] {
                assert_eq!(line, "apple-helper: [filtered]", "{name}");
            }
            assert_eq!(lines[10], "apple-helper: >> after", "{name}");
        }
    }

    #[test]
    fn short_token_shaped_lines_in_a_row_are_filtered_when_they_add_up() {
        // Two lines of 20 token characters: 40 together, filtered. (A one-word line next to them would count as part of the
        // run, which is the price of not knowing where a headless token starts.)
        let raw = format!(
            "key follows\n{}\n{}\nend of it\n",
            "Ab3+".repeat(5),
            "x_y-".repeat(5)
        );
        let lines = diagnostic_lines(raw.as_bytes(), false);
        assert_eq!(
            lines,
            [
                "apple-helper: key follows",
                "apple-helper: [filtered]",
                "apple-helper: [filtered]",
                "apple-helper: end of it"
            ]
        );
        // Two short ones that stay under 32 together, and one alone, are shown.
        let raw = "ok\ndone.1\nthen a sentence\n12345678901234567890\n";
        let lines = diagnostic_lines(raw.as_bytes(), false);
        assert_eq!(
            lines,
            [
                "apple-helper: ok",
                "apple-helper: done.1",
                "apple-helper: then a sentence",
                "apple-helper: 12345678901234567890"
            ]
        );
    }

    #[test]
    fn diagnostic_lines_skip_a_cut_fragment_and_cap_length_and_count() {
        let lines = diagnostic_lines(b"half a line)\nwhole\n", true);
        assert_eq!(lines, ["apple-helper: whole"]);
        let long = format!("{}\n", "w ".repeat(400));
        let lines = diagnostic_lines(long.as_bytes(), false);
        assert_eq!(lines[0].chars().count(), STDERR_PREFIX.len() + 200);
        let many: String = (0..50).map(|i| format!("line {i}\n")).collect();
        let lines = diagnostic_lines(many.as_bytes(), false);
        assert_eq!(lines.len(), 20);
        assert_eq!(lines[19], "apple-helper: line 49");
        assert_eq!(lines[0], "apple-helper: line 30");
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
