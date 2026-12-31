//! Starts the listener's Soloist on a Mac, as `JobLauncher` does on Windows: only after macOS confirms that Spotify signed it,
//! with a small environment of its own, and with a [keeper](mac_keeper) that ends it when Banana ends.
//!
//! macOS can't hold a file against changes from the check until it runs, as Windows does. So the program is Banana's own
//! copy, in a folder that only this user can open, and it is checked twice: by Banana, which can say what is wrong, and by
//! the keeper right before it opens it. The keeper's requirement is fixed, so its argument opens no other program.

use super::output::{ENDING_LIMIT, FirstBytes, read_out};
use super::runner::{LaunchError, Launcher, Process, SLOW_CHECK};
use crate::addons::mac_keeper::{self, Asked, Kept};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fs;
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{self, ChildStdin, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// The program of macOS that checks signatures. Every Mac has it.
const CODESIGN: &str = "/usr/bin/codesign";
/// Who has to have signed `soloist`: a Developer ID that Apple gave to Spotify's team, for this one program. Read from
/// Spotify's own download (Soloist 2.1.1, 25 December 2026).
pub const REQUIREMENT: &str = r#"anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] exists and certificate leaf[field.1.2.840.113635.100.6.1.13] exists and certificate leaf[subject.OU] = "2FNC3A47ZF" and identifier "com.spotify.soloist""#;
/// How long the check may take. It takes 50 to 250 ms for Soloist's 26 MB, and codesign does not use the internet for it. It
/// took more than 5 s only while macOS was slow to open any program at all, because its service that checks new ones had
/// just crashed.
pub const CHECK_LIMIT: Duration = Duration::from_secs(15);
/// The keeper's exit code when its own check took longer: "try again later", as the programs of macOS say it.
pub const SLOW_EXIT: u8 = 75;
/// How long ending `--version` waits for it to end by itself. That is the first time a new program opens, and macOS checks it
/// then, before its first instruction. The check goes on when the program is killed. Remove deletes the program right after,
/// and when the file goes away during the check, the service of macOS that checks can crash. After some of those crashes nothing
/// opens on that Mac. The check of Soloist took 0.18 s. Of 1,689 others on the same Mac, nine in ten took up to 0.15 s, and the
/// longest took 0.53 s.
pub const FIRST_OPENING_LIMIT: Duration = Duration::from_secs(2);
/// What Soloist gets of Banana's environment: enough to find the user's folders, nothing else.
const PASSED: [&str; 2] = ["HOME", "TMPDIR"];

/// The real launcher.
#[derive(Debug)]
pub struct KeeperLauncher {
    /// Banana's own program, which is the keeper too.
    pub banana: PathBuf,
    /// [`REQUIREMENT`]. The tests have a program of their own, which Spotify did not sign.
    pub requirement: &'static str,
    /// [`CHECK_LIMIT`], but in the tests.
    pub limit: Duration,
}

impl KeeperLauncher {
    pub fn new() -> io::Result<Self> {
        Ok(Self {
            banana: std::env::current_exe()?,
            requirement: REQUIREMENT,
            limit: CHECK_LIMIT,
        })
    }
}

/// Whether `program` is a file, not a link, in a folder that only this user can open, and meets `requirement`.
fn check(program: &Path, requirement: &str, limit: Duration) -> Result<(), LaunchError> {
    let is_file = fs::symlink_metadata(program).is_ok_and(|about| about.is_file());
    if !program.is_absolute() || !is_file {
        return Err(LaunchError::NotFound);
    }
    let folder = program.parent().ok_or(LaunchError::NotFound)?;
    let about = fs::symlink_metadata(folder).map_err(LaunchError::Failed)?;
    if !about.is_dir() || about.permissions().mode() & 0o077 != 0 {
        return Err(LaunchError::Failed(ErrorKind::PermissionDenied.into()));
    }
    let mut asked = {
        let _guard = banana_win32::spawn_guard();
        Command::new(CODESIGN)
            .args(["--verify", "--strict", "--all-architectures", "-R"])
            .arg(format!("={requirement}"))
            .arg("--")
            .arg(program)
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(LaunchError::Failed)?
    };
    let until = Instant::now() + limit;
    loop {
        match asked.try_wait() {
            Ok(Some(how)) if how.success() => return Ok(()),
            Ok(Some(_)) => return Err(LaunchError::NotSpotify),
            Ok(None) if Instant::now() < until => thread::sleep(Duration::from_millis(2)),
            late => {
                let _ = asked.kill();
                let _ = asked.wait();
                return Err(late.map_or_else(LaunchError::Failed, |_| LaunchError::Slow));
            }
        }
    }
}

/// What Banana asks a keeper of Soloist to open. It never holds the key, which goes to Soloist's standard input.
#[derive(Debug, Serialize, Deserialize)]
pub struct Request {
    /// The number of Banana's process.
    pub banana: u32,
    pub program: PathBuf,
    pub args: Vec<String>,
    /// The whole environment of Soloist.
    pub env: Vec<(String, String)>,
}

impl Request {
    fn command(&self, requirement: &str, limit: Duration) -> io::Result<Command> {
        check(&self.program, requirement, limit).map_err(|error| match error {
            LaunchError::Slow => ErrorKind::TimedOut,
            _ => ErrorKind::PermissionDenied,
        })?;
        let mut command = Command::new(&self.program);
        command
            .args(&self.args)
            .env_clear()
            .envs(self.env.iter().map(|(name, value)| (name, value)))
            .current_dir("/");
        Ok(command)
    }
}

impl Asked for Request {
    fn banana(&self) -> u32 {
        self.banana
    }
}

/// What Banana's program does as the keeper of Soloist, with [`REQUIREMENT`] and [`CHECK_LIMIT`]. Gives Soloist's exit code,
/// or [`SLOW_EXIT`].
pub fn keep(requirement: &str, limit: Duration) -> io::Result<u8> {
    match mac_keeper::keep(|request: &Request| request.command(requirement, limit)) {
        Err(error) if error.kind() == ErrorKind::TimedOut => Ok(SLOW_EXIT),
        ended => ended,
    }
}

impl Launcher for KeeperLauncher {
    fn check(&mut self, exe: &Path) -> Result<(), LaunchError> {
        check(exe, self.requirement, self.limit)
    }

    fn launch(
        &mut self,
        exe: &Path,
        args: &[OsString],
        keep_output: bool,
    ) -> Result<Box<dyn Process>, LaunchError> {
        check(exe, self.requirement, self.limit)?;
        let text = |value: OsString| {
            value
                .into_string()
                .map_err(|_| LaunchError::Failed(ErrorKind::InvalidInput.into()))
        };
        let mut env = Vec::new();
        for name in PASSED {
            if let Some(value) = std::env::var_os(name) {
                env.push((name.to_owned(), text(value)?));
            }
        }
        let request = Request {
            banana: process::id(),
            program: exe.to_owned(),
            args: args.iter().cloned().map(text).collect::<Result<_, _>>()?,
            env,
        };
        // Soloist's own output can name the account, so it goes nowhere. Only `--version` keeps the start of it, to read
        // the build date. The keeper throws standard error away.
        let stdout = if keep_output {
            Stdio::piped()
        } else {
            Stdio::null()
        };
        let (kept, stdin, stdout) =
            Kept::start(&self.banana, mac_keeper::SOLOIST_ARGUMENT, &request, stdout)
                .map_err(LaunchError::Failed)?;
        let output = FirstBytes::default();
        let reader = stdout.and_then(|stdout| read_out(stdout, Some(output.clone())));
        Ok(Box::new(KeptSoloist {
            kept,
            stdin,
            output,
            reader,
        }))
    }
}

/// Soloist, by its keeper. Dropping it ends both.
#[derive(Debug)]
struct KeptSoloist {
    kept: Kept,
    stdin: Option<ChildStdin>,
    output: FirstBytes,
    reader: Option<thread::JoinHandle<()>>,
}

impl Process for KeptSoloist {
    fn take_stdin(&mut self) -> Option<Box<dyn Write + Send>> {
        self.stdin
            .take()
            .map(|stdin| Box::new(stdin) as Box<dyn Write + Send>)
    }

    fn output(&mut self) -> Vec<u8> {
        self.output.all(self.reader.as_ref())
    }

    fn try_wait(&mut self) -> Option<i32> {
        self.kept.code().map(|code| match code {
            slow if slow == i32::from(SLOW_EXIT) => SLOW_CHECK,
            code => code,
        })
    }

    fn kill(&mut self) {
        self.stdin = None;
        // Only `--version` has a reader.
        if self.reader.is_some() {
            let until = Instant::now() + FIRST_OPENING_LIMIT;
            while !self.kept.exited() && Instant::now() < until {
                thread::sleep(Duration::from_millis(2));
            }
        }
        // Waits, because Remove and an update touch the program's files right after.
        self.kept.end_and_wait(ENDING_LIMIT);
    }
}

impl Drop for KeptSoloist {
    fn drop(&mut self) {
        self.kill();
    }
}
