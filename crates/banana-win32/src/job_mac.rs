//! What takes the place of the kill-on-close job on a Mac, which has no such thing: a process group, and a keeper that ends
//! the whole group when Banana is gone.
//!
//! The keeper is a shell of the system with nothing to do but wait. It starts first, in a group of its own, and
//! [`crate::spawn_in_job`] puts the helper in that group before the helper's first instruction. What the helper starts is in
//! the group too. The lifeline is a pipe from Banana to the keeper, next to the three pipes of the helper, which stay the
//! helper's alone. Nothing is ever written on it. However Banana ends, macOS closes Banana's end, and then the keeper ends the
//! group and itself with it.
//!
//! The keepers of add-ons and of Soloist are Banana's own program, and open what they keep. This one opens nothing, so nobody
//! can have it start a program in Banana's name.
//!
//! One thing differs from Windows: a process that asks macOS for a group or a session of its own leaves this one. The helper
//! must not start such a process. Electron's crash reporter is one, and `apps/apple-player/test/static.test.js` keeps it off.

use std::io;
use std::os::unix::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};
#[cfg(test)]
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// The shell that is the keeper, and that prepares the helper. Every Mac has it.
pub(crate) const SHELL: &str = "/bin/bash";

/// Closes every file but the first three. The system's libraries leave some open in Banana, and Rust closes only its own.
pub(crate) const CLOSE_FILES: &str = r#"for file in /dev/fd/*; do
  case ${file#/dev/fd/} in
    [012]) ;;
    *[!0-9]*) exit 1 ;;
    *) eval "exec ${file#/dev/fd/}>&-" ;;
  esac
done"#;

/// How long the keeper may take to end the group before Banana does it. It takes a few milliseconds.
const ENDING_LIMIT: Duration = Duration::from_secs(2);

/// A process group that ends when this value drops, and when Banana ends in any way.
#[derive(Debug)]
pub struct KillOnCloseJob {
    pub(crate) keeper: Arc<Keeper>,
    /// `None` only while this drops.
    lifeline: Option<ChildStdin>,
}

impl KillOnCloseJob {
    /// Starts the keeper.
    pub fn new() -> io::Result<Self> {
        // It waits for the end of its standard input, which is the lifeline. Process 0 is the whole group. It ignores the polite
        // signals, because a `killall bash` must not leave the helper without it.
        let keep = format!("trap '' HUP INT TERM\n{CLOSE_FILES}\nread -r _\nkill -KILL 0");
        let _guard = crate::spawn_guard();
        let mut keeper = Command::new(SHELL)
            .args(["-c", &keep, "banana-keeper"])
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            // A new group, with the keeper's own number.
            .process_group(0)
            .spawn()?;
        let lifeline = keeper.stdin.take();
        Ok(Self {
            keeper: Arc::new(Keeper {
                group: keeper.id(),
                state: Mutex::new(State {
                    process: Some(keeper),
                    closing: false,
                }),
                #[cfg(test)]
                told: AtomicU32::new(0),
            }),
            lifeline,
        })
    }
}

impl Drop for KillOnCloseJob {
    /// Returns once every process of the group was told to end, as closing a job does.
    fn drop(&mut self) {
        if self.keeper.ended() {
            return;
        }
        self.keeper.state().closing = true;
        self.lifeline = None;
        if !self.keeper.ends_in_time() {
            self.keeper.end_with_group();
            self.keeper.ends_in_time();
        }
    }
}

/// The keeper as Banana sees it.
#[derive(Debug)]
pub(crate) struct Keeper {
    /// The number of the group, and of the keeper itself.
    pub(crate) group: u32,
    state: Mutex<State>,
    /// How often Banana ended the group itself.
    #[cfg(test)]
    pub(crate) told: AtomicU32,
}

#[derive(Debug)]
struct State {
    /// `None` once macOS was asked how the keeper ended. Up to then it holds the number of the group.
    process: Option<Child>,
    /// Banana closed the lifeline, so the keeper ends the group.
    closing: bool,
}

impl Keeper {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the keeper is gone. While its job is open, only somebody else can have ended it, and then this ends the group in
    /// its place. It does so once and at once: later the number can be the one of another program's group.
    pub(crate) fn ended(&self) -> bool {
        let mut state = self.state();
        let Some(process) = &mut state.process else {
            return true;
        };
        if matches!(process.try_wait(), Ok(None)) {
            return false;
        }
        state.process = None;
        if !state.closing {
            self.end_group();
        }
        true
    }

    fn ends_in_time(&self) -> bool {
        let until = Instant::now() + ENDING_LIMIT;
        while !self.ended() {
            if Instant::now() >= until {
                return false;
            }
            thread::sleep(Duration::from_millis(1));
        }
        true
    }

    /// Ends a keeper that hangs, and its group. The keeper ends also when `kill` can't start.
    fn end_with_group(&self) {
        let mut state = self.state();
        if state.process.is_some() {
            self.end_group();
        }
        if let Some(process) = &mut state.process {
            let _ = process.kill();
        }
    }

    /// `kill` fails when nothing of the group is left, which is fine. When it can't start, the helper still ends, because
    /// [`crate::ChildProcess`] ends that one itself.
    fn end_group(&self) {
        #[cfg(test)]
        self.told.fetch_add(1, Ordering::Relaxed);
        let _guard = crate::spawn_guard();
        let _ = Command::new("/bin/kill")
            .args(["-KILL", "--", &format!("-{}", self.group)])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}
