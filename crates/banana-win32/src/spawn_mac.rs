//! Starting a helper on a Mac so that it cannot outlive Banana: in the group of a [`KillOnCloseJob`], with its three pipes and
//! nothing else that Banana has open.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, ErrorKind};
use std::os::fd::OwnedFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;

use crate::KillOnCloseJob;
use crate::job::{CLOSE_FILES, Keeper, SHELL};

/// The program of macOS that starts another one with exactly the environment it is told. The shell would add some of its own,
/// and `env` takes a program with a `=` in its path for a variable.
const ARCH: &str = "/usr/bin/arch";

/// Nothing to hold on a Mac: every program that stays open with Banana closes the files it was not given.
#[derive(Debug)]
pub struct SpawnGuard;

/// Empty on purpose: shared code ends the guard early with `drop`, as Windows needs, and clippy refuses that for a type
/// without `Drop`.
impl Drop for SpawnGuard {
    fn drop(&mut self) {}
}

pub fn spawn_guard() -> SpawnGuard {
    SpawnGuard
}

/// What to start. Same shape as on Windows.
#[derive(Clone, Debug)]
pub struct SpawnRequest<'a> {
    pub exe: &'a Path,
    pub args: &'a [OsString],
    /// The whole environment of the program.
    pub env: &'a [(OsString, OsString)],
}

/// A started process and the parent's ends of its pipes.
#[derive(Debug)]
pub struct SpawnedProcess {
    pub process: ChildProcess,
    pub stdin: File,
    pub stdout: File,
    pub stderr: File,
}

/// A process started by [`spawn_in_job`]. Dropping it leaves the process running; the job ends it.
#[derive(Debug)]
pub struct ChildProcess {
    child: Child,
    keeper: Arc<Keeper>,
}

impl ChildProcess {
    pub fn id(&self) -> u32 {
        self.child.id()
    }

    /// The exit code, or `None` while the process runs. Without its keeper it does not go on, because nothing would end it with
    /// Banana any more.
    pub fn try_wait(&mut self) -> io::Result<Option<i32>> {
        if self.keeper.ended() {
            self.child.kill()?;
        }
        Ok(self.child.try_wait()?.map(exit_code))
    }

    /// Waits for the process to end and returns its exit code.
    pub fn wait(&mut self) -> io::Result<i32> {
        self.child.wait().map(exit_code)
    }

    /// Ends the process. One that has already ended is fine. What it started ends with the job.
    pub fn kill(&mut self) -> io::Result<()> {
        self.child.kill()
    }
}

/// The exit code. For a process that a signal ended, 128 and the signal's number, as shells say it.
fn exit_code(how: ExitStatus) -> i32 {
    how.code()
        .unwrap_or_else(|| 128 + how.signal().unwrap_or_default())
}

/// Starts `request.exe` in the group of `job`, so it and everything it starts end when the job closes. It gets exactly the
/// arguments and the environment of `request`, and of Banana's open files only its three pipes.
pub fn spawn_in_job(
    job: &KillOnCloseJob,
    request: &SpawnRequest<'_>,
) -> io::Result<SpawnedProcess> {
    let mut command = command(request)?;
    let group = i32::try_from(job.keeper.group).map_err(io::Error::other)?;
    let _guard = spawn_guard();
    let mut child = command
        .process_group(group)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let pipe = |end: Option<OwnedFd>| end.map(File::from).ok_or(ErrorKind::BrokenPipe);
    Ok(SpawnedProcess {
        stdin: pipe(child.stdin.take().map(OwnedFd::from))?,
        stdout: pipe(child.stdout.take().map(OwnedFd::from))?,
        stderr: pipe(child.stderr.take().map(OwnedFd::from))?,
        process: ChildProcess {
            child,
            keeper: Arc::clone(&job.keeper),
        },
    })
}

/// The program of `request`, ready to start. The shell closes the files and becomes [`ARCH`], which becomes the program, so all
/// three are one process with one number.
pub(crate) fn command(request: &SpawnRequest<'_>) -> io::Result<Command> {
    if !request.exe.is_absolute() {
        return Err(ErrorKind::InvalidInput.into());
    }
    // The shell starts in any case, so what can't start has to be found out here.
    let exe = request.exe.metadata()?;
    if !exe.is_file() {
        return Err(ErrorKind::NotFound.into());
    }
    if exe.permissions().mode() & 0o111 == 0 {
        return Err(ErrorKind::PermissionDenied.into());
    }
    let mut command = Command::new(SHELL);
    command
        .args(["-c", &format!("{CLOSE_FILES}\nexec \"$@\""), "banana"])
        .args([ARCH, "-arm64", "-c"])
        .env_clear()
        .current_dir("/");
    for (name, value) in request.env {
        if name.is_empty() || name.as_encoded_bytes().contains(&b'=') {
            return Err(ErrorKind::InvalidInput.into());
        }
        let mut variable = name.clone();
        variable.push(OsStr::new("="));
        variable.push(value);
        command.arg("-e").arg(variable);
    }
    command.arg(request.exe).args(request.args);
    Ok(command)
}
