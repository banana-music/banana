//! Starts an add-on inside its own AppContainer (`Banana.Addon.<id>`), in a kill-on-close job, with a clean
//! environment. The container can read its own add-on folder and write only its own AppContainer folder.

use super::{AddonProcess, Launched, Launcher};
use banana_addon::{Discovered, FEATURES, FEATURES_ENV};
use banana_win32::{
    ChildProcess, KillOnCloseJob, SpawnRequest, sandbox::Sandbox, spawn_sandboxed_in_job,
};
use std::{
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
};

/// The real launcher.
#[derive(Debug, Default)]
pub struct SandboxLauncher {
    /// [`crate::config::test_suffix`]: a test run's add-ons get sandboxes of their own.
    pub name_suffix: &'static str,
}

/// The AppContainer name of add-on `id`.
pub fn container_name(id: &str) -> String {
    format!("Banana.Addon.{id}")
}

/// The add-on's whole environment: the Windows folder, its own container folder as `LOCALAPPDATA` and
/// `BANANA_ADDON_DATA`, a temp folder inside it, the protocol version, the optional fields this Banana reads, and the proxy
/// Banana uses itself when an add-on can reach it ([`banana_api::addon_proxy`]). Nothing else of Banana's own environment.
/// Read when the add-on starts: one that runs keeps it.
/// Windows refuses to start an AppContainer process whose environment has no `LOCALAPPDATA`, `TEMP` or `TMP`.
pub fn environment(
    system_root: OsString,
    data: &Path,
    proxy: Option<banana_api::AddonProxy>,
) -> Vec<(OsString, OsString)> {
    let temp: PathBuf = data.join("Temp");
    let mut env = vec![
        ("SystemRoot".into(), system_root),
        ("LOCALAPPDATA".into(), data.as_os_str().to_owned()),
        ("TEMP".into(), temp.clone().into_os_string()),
        ("TMP".into(), temp.into_os_string()),
        ("BANANA_ADDON_DATA".into(), data.as_os_str().to_owned()),
        ("BANANA_ADDON_PROTOCOL".into(), "1".into()),
        (FEATURES_ENV.into(), FEATURES.into()),
    ];
    if let Some(proxy) = proxy {
        env.push(("HTTPS_PROXY".into(), proxy.https_proxy.into()));
        if !proxy.no_proxy.is_empty() {
            env.push(("NO_PROXY".into(), proxy.no_proxy.into()));
        }
    }
    env
}

impl Launcher for SandboxLauncher {
    fn launch(&mut self, found: &Discovered, exe: &Path) -> io::Result<Launched> {
        let sandbox = Sandbox::open(
            &(container_name(&found.id) + self.name_suffix),
            &format!("Banana add-on {}", found.id),
        )?;
        sandbox.grant_read(&found.folder)?;
        let data = sandbox.data_dir().to_path_buf();
        fs::create_dir_all(data.join("Temp"))?;
        let system_root = std::env::var_os("SystemRoot")
            .filter(|root| Path::new(root).is_absolute())
            .unwrap_or_else(|| r"C:\Windows".into());
        let env = environment(system_root, &data, banana_api::addon_proxy());
        let job = KillOnCloseJob::new()?;
        let spawned = spawn_sandboxed_in_job(
            &job,
            &SpawnRequest {
                exe,
                args: &[],
                env: &env,
            },
            &sandbox,
        )?;
        Ok(Launched {
            stdin: Box::new(spawned.stdin),
            stdout: Box::new(spawned.stdout),
            stderr: Box::new(spawned.stderr),
            process: Box::new(JobProcess {
                child: spawned.process,
                job: Some(job),
            }),
        })
    }

    fn remove_sandbox(&mut self, id: &str) -> io::Result<()> {
        banana_win32::sandbox::delete_sandbox(&(container_name(id) + self.name_suffix))
    }
}

/// The process and its job. Dropping the job ends the process and anything it started.
#[derive(Debug)]
struct JobProcess {
    child: ChildProcess,
    job: Option<KillOnCloseJob>,
}

impl AddonProcess for JobProcess {
    fn exited(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    fn kill(&mut self) {
        let _ = self.child.kill();
        self.job = None;
    }
}

impl Drop for JobProcess {
    fn drop(&mut self) {
        self.kill();
    }
}
