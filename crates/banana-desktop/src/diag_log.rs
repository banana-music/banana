//! A small log file for what the window thread does about its web view: slow answers, rebuilds, WebView2 process
//! failures and the reason for a forced exit. The Apple Music worker adds why a list or a cover failed
//! (apple/wiring.rs), and Soloist how far a song got (soloist.rs). A release build has no console, so without this file nothing would be
//! left to read after a failure.
//!
//! The file is `webview.log` in the folder `logs` of Banana's data folder ([`crate::config::app_data_directory`]). Once
//! it passes [`MAX_LOG_BYTES`] it becomes `webview.old.log`, replacing the older one, so the two together stay under
//! about half a megabyte. Lines hold times, counts and fixed words only: no song, path or account.

use std::{
    fs::{self, OpenOptions},
    io::Write as _,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

/// The folder inside Banana's data folder that holds the log.
pub const LOG_DIR: &str = "logs";
pub const LOG_FILE: &str = "webview.log";
pub const OLD_LOG_FILE: &str = "webview.old.log";
/// The size at which the log starts over.
pub const MAX_LOG_BYTES: u64 = 256 * 1024;

#[derive(Debug, Clone)]
pub struct DiagLog {
    dir: PathBuf,
    max_bytes: u64,
}

impl DiagLog {
    /// A log in `data_dir\logs`. Nothing is created until the first line.
    pub fn new(data_dir: &Path) -> Self {
        Self::with_limit(data_dir, MAX_LOG_BYTES)
    }

    pub fn with_limit(data_dir: &Path, max_bytes: u64) -> Self {
        Self {
            dir: data_dir.join(LOG_DIR),
            max_bytes,
        }
    }

    pub fn path(&self) -> PathBuf {
        self.dir.join(LOG_FILE)
    }

    /// Adds one line, stamped with `now` in UTC. A log that cannot be written is skipped: it must never stop the app.
    pub fn write(&self, now: SystemTime, line: &str) {
        let _ = self.try_write(now, line);
    }

    fn try_write(&self, now: SystemTime, line: &str) -> std::io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let path = self.path();
        let text = format!("{} {}\n", utc_stamp(now), line.replace(['\r', '\n'], " "));
        let size = fs::metadata(&path).map_or(0, |meta| meta.len());
        if size > 0 && size + text.len() as u64 > self.max_bytes {
            fs::rename(&path, self.dir.join(OLD_LOG_FILE))?;
        }
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)?
            .write_all(text.as_bytes())
    }
}

/// `2026-12-20T23:14:31Z`: the time in UTC to the second.
pub fn utc_stamp(now: SystemTime) -> String {
    let secs = now.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (days, rest) = (secs / 86_400, secs % 86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// The calendar date of a day count since 1970-01-01 (Howard Hinnant's `civil_from_days`, for days after 1970).
fn civil_from_days(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    (year, month, day)
}
