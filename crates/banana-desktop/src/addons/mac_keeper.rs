//! The keeper of an add-on on a Mac: Banana's own program, started with a hidden argument. It opens the add-on in its sandbox
//! and ends it when Banana is gone. macOS has nothing like the job object of Windows, which does that by itself.
//!
//! The keeper gets three pipes. The add-on takes over the first two, its standard input and output. The third one, in the
//! place of standard error, is the lifeline. Banana writes on it what to open, and holds its end after that. However Banana
//! ends, macOS closes that end, and then the keeper ends the add-on. A keeper that is killed along with Banana, as by
//! `killall -9 Banana`, can't do that. Then only an add-on that ends when its standard input closes does not go on.
//!
//! The listener's Soloist has a keeper too, with another argument. It has no sandbox, and its keeper opens nothing that
//! Spotify did not sign (`soloist/mac_launch.rs`).

use super::mac_data;
use crate::soloist::mac_launch;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    env,
    fs::File,
    io::{self, BufRead, BufReader, ErrorKind, PipeWriter, Read, Write},
    os::{
        fd::AsFd,
        unix::process::{CommandExt, ExitStatusExt, parent_id},
    },
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, ExitCode, Stdio},
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

/// The hidden argument. With it, Banana's program is a keeper and never opens a window.
pub const ARGUMENT: &str = "--addon-keeper";
/// The same for a keeper of Soloist.
pub const SOLOIST_ARGUMENT: &str = "--soloist-keeper";
/// The program of macOS that puts another one in a sandbox. Without it no add-on opens.
pub const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";
/// What an add-on may do. It is part of the program, so nobody can give an add-on another one.
pub const PROFILE: &str = include_str!("mac_sandbox.sb");
/// The longest request. Two paths and three more in the environment fit in it.
const MAX_REQUEST: u64 = 64 * 1024;
/// Once an add-on is quiet, the longest time between two looks at whether it has ended.
const LONGEST_PAUSE: Duration = Duration::from_secs(1);

/// Closes every file but the first three, and then becomes the program that its arguments name. The system's libraries leave
/// some open in Banana, and Rust would hand them to the add-on, whose sandbox does not look at what is open already.
/// It also ignores the polite signals: a `killall Banana` reaches the keeper too, which then still has an add-on to end.
const CLOSE_FILES: &str = r#"trap '' HUP INT TERM
for file in /dev/fd/*; do
  case ${file#/dev/fd/} in
    [012]) ;;
    *[!0-9]*) exit 1 ;;
    *) eval "exec ${file#/dev/fd/}>&-" ;;
  esac
done
exec "$@""#;

/// What Banana asks a keeper to open. It names no folder that the add-on may see: the keeper knows the two by the add-on's id,
/// so nobody can have it open another one, such as a music folder that macOS lets only Banana read.
#[derive(Debug, Serialize, Deserialize)]
pub struct Request {
    /// The number of Banana's process.
    pub banana: u32,
    /// The real path of Banana's data folder, and the add-on in it.
    pub data_dir: PathBuf,
    pub id: String,
    /// The real path of the add-on's program.
    pub program: PathBuf,
    /// Whether the sandbox lets it play sound.
    pub sound: bool,
    /// The whole environment of the add-on.
    pub env: Vec<(String, String)>,
}

/// What a keeper can be asked for.
pub(crate) trait Asked: Serialize + DeserializeOwned {
    /// The number of the Banana that asks.
    fn banana(&self) -> u32;
}

impl Asked for Request {
    fn banana(&self) -> u32 {
        self.banana
    }
}

fn from_line<R: Asked>(from: impl Read) -> io::Result<R> {
    let mut line = String::new();
    BufReader::new(from.take(MAX_REQUEST)).read_line(&mut line)?;
    Ok(serde_json::from_str(&line)?)
}

/// The keeper, ready to start. `banana` is Banana's own program.
fn command(banana: &Path, argument: &str) -> Command {
    let mut command = Command::new("/bin/bash");
    command
        .args(["-c", CLOSE_FILES, "banana"])
        .arg(banana)
        .arg(argument)
        .env_clear()
        .current_dir("/")
        // Ctrl+C in the terminal that Banana was started from is for Banana.
        .process_group(0);
    command
}

/// The add-on of `request` in the sandbox that `profile` describes, ready to start with `tool`, which is [`SANDBOX_EXEC`].
/// When the tool is missing, or refuses the profile, the add-on's program never runs.
pub fn sandboxed(tool: &Path, profile: &str, request: &Request) -> io::Result<Command> {
    let folder = mac_data::addon_folder(&request.data_dir, &request.id)?;
    let data = mac_data::open(&request.data_dir, &request.id)?;
    let mut command = Command::new(tool);
    command.args(["-p", profile]);
    for (name, path) in [
        ("PROGRAM", &request.program),
        ("FOLDER", &folder),
        ("DATA", &data),
    ] {
        let mut value = std::ffi::OsString::from(name);
        value.push("=");
        value.push(path);
        command.arg("-D").arg(value);
    }
    let sound = if request.sound { "yes" } else { "no" };
    command
        .args(["-D", &format!("SOUND={sound}")])
        .arg(&request.program)
        .env_clear()
        .envs(request.env.iter().map(|(name, value)| (name, value)))
        .current_dir("/");
    Ok(command)
}

/// The first thing Banana's program does. `None` when it was not started as a keeper.
pub fn run_if_asked() -> Option<ExitCode> {
    let first = env::args_os().nth(1)?;
    let ended = if first == ARGUMENT {
        keep(|request: &Request| sandboxed(Path::new(SANDBOX_EXEC), PROFILE, request))
    } else if first == SOLOIST_ARGUMENT {
        mac_launch::keep(mac_launch::REQUIREMENT, mac_launch::CHECK_LIMIT)
    } else {
        return None;
    };
    Some(ExitCode::from(ended.unwrap_or(1)))
}

/// What the keeper waits for.
enum News {
    /// The lifeline is closed: Banana is gone, or wants the add-on to end.
    Over,
    /// The add-on's standard error is closed, which is what happens when it ends.
    Quiet,
}

/// Opens the add-on, or Soloist, and stays until it has ended. Gives its exit code. `open` makes the program of a request
/// ready to start, with the keeper's standard input and output. When Banana wants the end before that, it opens nothing and
/// gives an error of the kind `BrokenPipe`.
pub(crate) fn keep<R: Asked>(open: impl FnOnce(&R) -> io::Result<Command>) -> io::Result<u8> {
    let mut lifeline = File::from(io::stderr().as_fd().try_clone_to_owned()?);
    let request: R = from_line(&lifeline)?;
    // Only for the Banana that started it. When another program has the system start a keeper, process 1 is the parent.
    if request.banana() <= 1 || parent_id() != request.banana() {
        return Err(ErrorKind::PermissionDenied.into());
    }

    // Everything that can fail comes before the add-on. After it, only its end counts.
    let (over, news) = mpsc::channel();
    let quiet = over.clone();
    thread::Builder::new().spawn(move || {
        let _ = io::copy(&mut lifeline, &mut io::sink());
        let _ = over.send(News::Over);
    })?;
    let (mut errors, for_addon) = io::pipe()?;
    thread::Builder::new().spawn(move || {
        let _ = io::copy(&mut errors, &mut io::sink());
        let _ = quiet.send(News::Quiet);
    })?;
    let mut addon = {
        let mut program = open(&request)?;
        // `open` can take a while to check a signature, and macOS can hold the keeper itself back. A program that is opened after
        // the lifeline was closed is killed at once, and Banana may delete it as soon as the keeper has ended, while macOS still
        // checks it (`FIRST_OPENING_LIMIT` in `soloist/mac_launch.rs`). So it is not opened any more. The millisecond is for the
        // thread that tells of it, which may have only just started.
        if matches!(news.recv_timeout(Duration::from_millis(1)), Ok(News::Over)) {
            return Err(ErrorKind::BrokenPipe.into());
        }
        let _guard = banana_win32::spawn_guard();
        program.stderr(for_addon).spawn()?
    };

    if matches!(news.recv(), Ok(News::Quiet)) {
        // It can also have closed its standard error and go on.
        let mut pause = Duration::from_millis(1);
        while let Ok(None) = addon.try_wait() {
            match news.recv_timeout(pause) {
                Err(RecvTimeoutError::Timeout) => pause = (pause * 2).min(LONGEST_PAUSE),
                _ => break,
            }
        }
    }
    let _ = addon.kill();
    let ended = addon.wait()?;
    Ok(ended
        .code()
        .and_then(|code| u8::try_from(code).ok())
        .unwrap_or(1))
}

/// An add-on or Soloist, by its keeper. Dropping it ends both.
#[derive(Debug)]
pub(crate) struct Kept {
    /// `None` once it has ended.
    keeper: Option<Child>,
    /// The keeper ends what it keeps when this closes.
    lifeline: Option<PipeWriter>,
    /// The exit code, once both have ended.
    code: Option<i32>,
}

impl Kept {
    /// Starts a keeper with Banana's own program and asks it for `request`. Gives the standard input of what it opens, and
    /// the standard output when `stdout` is a pipe.
    pub(crate) fn start(
        banana: &Path,
        argument: &str,
        request: &impl Asked,
        stdout: Stdio,
    ) -> io::Result<(Self, Option<ChildStdin>, Option<ChildStdout>)> {
        let mut line = serde_json::to_vec(request)?;
        line.push(b'\n');
        let (end, mut lifeline) = io::pipe()?;
        let mut keeper = {
            let _guard = banana_win32::spawn_guard();
            command(banana, argument)
                .stdin(Stdio::piped())
                .stdout(stdout)
                .stderr(end)
                .spawn()?
        };
        let (stdin, stdout) = (keeper.stdin.take(), keeper.stdout.take());
        let sent = lifeline.write_all(&line);
        // From here on dropping it ends the keeper, also when something else failed.
        let kept = Self {
            keeper: Some(keeper),
            lifeline: Some(lifeline),
            code: None,
        };
        sent?;
        Ok((kept, stdin, stdout))
    }

    /// Whether both have ended: the keeper ends after what it keeps.
    pub(crate) fn exited(&mut self) -> bool {
        let Some(keeper) = &mut self.keeper else {
            return true;
        };
        self.code = Some(match keeper.try_wait() {
            Ok(None) => return false,
            Ok(Some(how)) => {
                if how.signal().is_some() {
                    // Somebody ended the keeper by force, and it ended nothing any more. The other one is in the same group.
                    end_group(keeper.id());
                }
                how.code().unwrap_or(-1)
            }
            Err(_) => -1,
        });
        self.keeper = None;
        true
    }

    /// The exit code once both have ended.
    pub(crate) fn code(&mut self) -> Option<i32> {
        self.exited();
        self.code
    }

    /// Has the keeper end what it keeps. It does not wait for that.
    pub(crate) fn end(&mut self) {
        self.lifeline = None;
        self.exited();
    }

    /// The same, and waits until both are gone. After `limit` it ends them by force.
    pub(crate) fn end_and_wait(&mut self, limit: Duration) {
        self.end();
        let until = Instant::now() + limit;
        while !self.exited() {
            if Instant::now() >= until {
                if let Some(keeper) = &self.keeper {
                    end_group(keeper.id());
                }
                return;
            }
            thread::sleep(Duration::from_millis(2));
        }
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        self.end();
        // A process that ended stays in the system's list until its parent asks how it went.
        if let Some(mut keeper) = self.keeper.take() {
            let _ = thread::Builder::new()
                .name("banana-keeper-end".into())
                .spawn(move || keeper.wait());
        }
    }
}

/// Ends the processes of `group`.
fn end_group(group: u32) {
    let _guard = banana_win32::spawn_guard();
    let _ = Command::new("/bin/kill")
        .args(["-KILL", "--", &format!("-{group}")])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}
