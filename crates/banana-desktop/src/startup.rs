//! Opening Banana when Windows starts: the per-user `Run` registry entry, as the host's [`StartupRegistration`].
//!
//! The registry is the only record. Nothing is saved in preferences, so the switch always shows what Windows will really do,
//! and an entry another tool removed or changed is not shown as on. Only the page's switch reaches [`set`](StartupRegistration::set);
//! tests build this type over a throwaway key, never the real `Run` key.

use std::io;
use std::path::Path;

use banana_host::StartupRegistration;
use banana_win32::{RUN_KEY, delete_run_value, read_run_value, write_run_value};

/// The name of Banana's value under the `Run` key.
pub const VALUE_NAME: &str = "Banana";

/// The entry that opens one executable at sign in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowsStartup {
    key: String,
    name: String,
    command: String,
}

/// The command Windows runs: the executable's full path in quotes, so a path with spaces starts the right program. A
/// `\\?\` verbatim prefix is dropped because the Run key does not expand it the way the shell does.
pub fn command_for(executable: &Path) -> String {
    let text = executable.display().to_string();
    let plain = text.strip_prefix(r"\\?\").unwrap_or(&text);
    format!("\"{plain}\"")
}

impl WindowsStartup {
    /// The entry for the running program, under the real `Run` key. `None` when the program's own path is unknown.
    pub fn for_current_exe() -> Option<Self> {
        let executable = std::env::current_exe().ok()?;
        Some(Self::new(RUN_KEY, VALUE_NAME, &executable))
    }

    /// The entry for `executable` under `key`. Production uses [`WindowsStartup::for_current_exe`]; tests pass a throwaway key.
    pub fn new(key: &str, name: &str, executable: &Path) -> Self {
        Self {
            key: key.to_owned(),
            name: name.to_owned(),
            command: command_for(executable),
        }
    }
}

impl StartupRegistration for WindowsStartup {
    fn registered(&self) -> Option<bool> {
        match read_run_value(&self.key, &self.name) {
            // On only when the entry opens this program: another build's or a hand-edited value is not "on" for this one.
            Ok(Some(value)) => Some(value.trim().eq_ignore_ascii_case(&self.command)),
            Ok(None) => Some(false),
            Err(_) => None,
        }
    }

    fn set(&mut self, on: bool) -> io::Result<()> {
        if on {
            write_run_value(&self.key, &self.name, &self.command)
        } else {
            delete_run_value(&self.key, &self.name).map(|_| ())
        }
    }
}
