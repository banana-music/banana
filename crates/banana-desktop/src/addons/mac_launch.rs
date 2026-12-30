//! Starts an add-on on a Mac, as [`launch`](super) does on Windows: in a sandbox of its own (`mac_sandbox.sb`), with a clean
//! environment, and with a [keeper](mac_keeper) that ends it when Banana ends. It can read the folder it came in and write
//! only to its own folder for data ([`mac_data`]).

use super::{
    AddonProcess, Launched, Launcher, mac_data,
    mac_keeper::{self, Kept},
};
use banana_addon::{Discovered, FEATURES, FEATURES_ENV};
use std::{
    env, fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    process::{self, Stdio},
};

/// The real launcher.
#[derive(Debug)]
pub struct SandboxLauncher {
    /// Banana's data folder, which holds the folders for the data of the add-ons.
    pub data_dir: PathBuf,
    /// Banana's own program, which is the keeper of an add-on too.
    pub banana: PathBuf,
    /// The proxy an add-on is told about, asked for each time one starts.
    pub proxy: fn() -> Option<banana_api::AddonProxy>,
}

impl SandboxLauncher {
    /// The launcher of this Banana, which keeps its data in `data_dir`.
    pub fn new(data_dir: &Path) -> io::Result<Self> {
        Ok(Self {
            data_dir: data_dir.to_owned(),
            banana: env::current_exe()?,
            proxy: banana_api::addon_proxy,
        })
    }
}

/// The add-on's whole environment: its own folder as the home folder and as `BANANA_ADDON_DATA`, a folder for temporary files
/// in it, and what an add-on gets on Windows too: the protocol version, the optional fields this Banana reads, and the proxy
/// when there is one that an add-on can reach ([`banana_api::addon_proxy`]), or else `NO_PROXY=*`. Nothing else of Banana or
/// the listener.
pub fn environment(
    data: &Path,
    proxy: Option<banana_api::AddonProxy>,
) -> io::Result<Vec<(String, String)>> {
    let text = |path: &Path| {
        path.to_str()
            .map(str::to_owned)
            .ok_or(io::Error::from(ErrorKind::InvalidInput))
    };
    let mut env = vec![
        ("HOME".into(), text(data)?),
        ("TMPDIR".into(), text(&data.join(mac_data::TEMP_DIR))?),
        ("BANANA_ADDON_DATA".into(), text(data)?),
        ("BANANA_ADDON_PROTOCOL".into(), "1".into()),
        (FEATURES_ENV.into(), FEATURES.into()),
    ];
    if let Some(proxy) = proxy {
        env.push(("HTTPS_PROXY".into(), proxy.https_proxy));
    } else {
        env.push(("NO_PROXY".into(), "*".into()));
    }
    Ok(env)
}

impl Launcher for SandboxLauncher {
    fn launch(&mut self, found: &Discovered, exe: &Path, sound: bool) -> io::Result<Launched> {
        let data = mac_data::open(&self.data_dir, &found.id)?;
        let request = mac_keeper::Request {
            banana: process::id(),
            data_dir: fs::canonicalize(&self.data_dir)?,
            id: found.id.clone(),
            program: exe.to_owned(),
            sound,
            env: environment(&data, (self.proxy)())?,
        };
        let (process, stdin, stdout) =
            Kept::start(&self.banana, mac_keeper::ARGUMENT, &request, Stdio::piped())?;
        let (Some(stdin), Some(stdout)) = (stdin, stdout) else {
            return Err(ErrorKind::BrokenPipe.into());
        };
        Ok(Launched {
            stdin: Box::new(stdin),
            stdout: Box::new(stdout),
            // The keeper reads it and throws it away, as Banana does on Windows.
            stderr: Box::new(io::empty()),
            process: Box::new(process),
        })
    }

    fn remove_sandbox(&mut self, id: &str) -> io::Result<()> {
        mac_data::remove(&self.data_dir, id)
    }
}

impl AddonProcess for Kept {
    fn exited(&mut self) -> bool {
        Kept::exited(self)
    }

    fn kill(&mut self) {
        self.end();
    }
}
