//! Spotify playback through the listener's own Spotify Soloist, for accounts whose songs Spotify refuses through the
//! add-on.
//!
//! Soloist is Spotify's headless player. The listener downloads it from Spotify, makes their own key and pairs it from
//! the Spotify app. Banana never ships, fetches or copies it. Banana's host runs it, because the add-on's sandbox can
//! neither start a program nor reach 127.0.0.1, and talks to its local WebSocket.
//!
//! - [`runner`]: starts Soloist, saves the key, pairs, finds the port and keeps the connection.
//! - [`protocol`]: the commands and events of Soloist's WebSocket API.
//! - [`ws`]: the WebSocket client.
//! - [`player`]: plays Banana's songs through it, one at a time.
//! - [`route`]: sends a Spotify song to Soloist once it is set up, or to the add-on, and keeps the note that Spotify
//!   refuses the account.

pub mod player;
pub mod protocol;
pub mod route;
pub mod runner;
pub mod unpack;
pub mod ws;

#[cfg(test)]
mod player_tests;
#[cfg(test)]
mod tests;

pub use player::SoloistPlayer;
pub use route::{RouteView, SpotifyRoute};
pub use runner::{LaunchError, Launcher, Problem, Process, Soloist, State, View};

/// The folder in Banana's data folder that holds Soloist's data, cache and Banana's few settings for it.
pub const FOLDER: &str = "Soloist";

/// Lines about Soloist for Banana's log file. Only fixed words, states, exit codes and yes or no: never a key, an
/// account, a song, a Spotify URI or a port.
#[derive(Clone, Debug, Default)]
pub(crate) struct Notes(Option<crate::diag_log::DiagLog>);

impl Notes {
    fn new(data_dir: &std::path::Path) -> Self {
        Self(Some(crate::diag_log::DiagLog::new(data_dir)))
    }

    fn line(&self, line: &str) {
        let line = format!("soloist {line}");
        crate::core_thread::log_line(&line);
        if let Some(log) = &self.0 {
            log.write(std::time::SystemTime::now(), &line);
        }
    }
}

#[cfg(windows)]
pub use real::JobLauncher;

#[cfg(windows)]
mod real {
    use super::runner::{LaunchError, Launcher, Process, SIGNER_COUNTRY, SIGNER_ORGANIZATION};
    use banana_win32::code_signature::{HeldFile, verified_signer};
    use banana_win32::{ChildProcess, KillOnCloseJob, SpawnRequest, spawn_in_job};
    use std::ffi::OsString;
    use std::io::{Read, Write};
    use std::path::Path;
    use std::sync::{Arc, Mutex, PoisonError};
    use std::thread;

    /// What Soloist gets of Banana's environment: enough to find the user's folders and the sound output, nothing else.
    const PASSED: [&str; 9] = [
        "SystemRoot",
        "SystemDrive",
        "windir",
        "ProgramData",
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "TEMP",
        "TMP",
    ];

    /// Starts `soloist.exe` in a kill-on-close job after Windows confirms that Spotify signed it. The file stays open
    /// without write or delete sharing from the check until it has started, so the checked file is the started one.
    #[derive(Debug, Default)]
    pub struct JobLauncher;

    fn signed_by_spotify(exe: &Path) -> Result<HeldFile, LaunchError> {
        let held = HeldFile::open(exe).map_err(|_| LaunchError::NotFound)?;
        match verified_signer(&held) {
            Ok(signer)
                if signer.organization == SIGNER_ORGANIZATION
                    && signer.country == SIGNER_COUNTRY =>
            {
                Ok(held)
            }
            _ => Err(LaunchError::NotSpotify),
        }
    }

    impl Launcher for JobLauncher {
        fn check(&mut self, exe: &Path) -> Result<(), LaunchError> {
            signed_by_spotify(exe).map(drop)
        }

        fn launch(
            &mut self,
            exe: &Path,
            args: &[OsString],
            keep_output: bool,
        ) -> Result<Box<dyn Process>, LaunchError> {
            let held = signed_by_spotify(exe)?;
            let env: Vec<(OsString, OsString)> = PASSED
                .iter()
                .filter_map(|name| Some((OsString::from(*name), std::env::var_os(name)?)))
                .collect();
            let job = KillOnCloseJob::new().map_err(LaunchError::Failed)?;
            let spawned = spawn_in_job(
                &job,
                &SpawnRequest {
                    exe: held.path(),
                    args,
                    env: &env,
                },
            )
            .map_err(LaunchError::Failed)?;
            drop(held);
            // Soloist's own output can name the account, so it is thrown away, never logged. Only `--version` keeps
            // the start of it, to read the build date.
            let kept = Arc::new(Mutex::new(Vec::new()));
            let reader = read_out(spawned.stdout, keep_output.then(|| Arc::clone(&kept)));
            read_out(spawned.stderr, None);
            Ok(Box::new(JobProcess {
                child: spawned.process,
                job: Some(job),
                stdin: Some(spawned.stdin),
                kept,
                reader,
            }))
        }
    }

    /// Reads a pipe to its end, so the program never blocks on a full pipe. Keeps the first [`KEPT`] bytes in `keep`.
    fn read_out(
        mut output: impl Read + Send + 'static,
        keep: Option<Arc<Mutex<Vec<u8>>>>,
    ) -> Option<thread::JoinHandle<()>> {
        thread::Builder::new()
            .name("soloist-output".into())
            .spawn(move || {
                let mut chunk = [0u8; 1024];
                while let Ok(read) = output.read(&mut chunk) {
                    if read == 0 {
                        break;
                    }
                    if let Some(keep) = &keep {
                        let mut kept = keep.lock().unwrap_or_else(PoisonError::into_inner);
                        let room = KEPT.saturating_sub(kept.len()).min(read);
                        kept.extend_from_slice(&chunk[..room]);
                    }
                }
            })
            .ok()
    }

    const KEPT: usize = 4096;
    /// How long a killed Soloist may take to be gone. It takes milliseconds.
    const ENDING_LIMIT: std::time::Duration = std::time::Duration::from_secs(2);

    #[derive(Debug)]
    struct JobProcess {
        child: ChildProcess,
        job: Option<KillOnCloseJob>,
        stdin: Option<std::fs::File>,
        kept: Arc<Mutex<Vec<u8>>>,
        reader: Option<thread::JoinHandle<()>>,
    }

    impl Process for JobProcess {
        fn take_stdin(&mut self) -> Option<Box<dyn Write + Send>> {
            self.stdin
                .take()
                .map(|stdin| Box::new(stdin) as Box<dyn Write + Send>)
        }

        fn output(&mut self) -> Vec<u8> {
            // The program has ended, so the pipe ends soon after: give the reader up to half a second to get there.
            for _ in 0..50 {
                if self
                    .reader
                    .as_ref()
                    .is_none_or(thread::JoinHandle::is_finished)
                {
                    break;
                }
                thread::sleep(std::time::Duration::from_millis(10));
            }
            self.kept
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }

        fn try_wait(&mut self) -> Option<i32> {
            match self.child.try_wait() {
                Ok(code) => code,
                Err(_) => Some(-1),
            }
        }

        fn kill(&mut self) {
            self.stdin = None;
            // Waits, because Remove and an update touch the program's files right after.
            let _ = self.child.kill_and_wait(ENDING_LIMIT);
            self.job = None;
        }
    }

    impl Drop for JobProcess {
        fn drop(&mut self) {
            self.kill();
        }
    }
}
