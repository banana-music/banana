//! Watches the start of the app until the page has loaded. The window stays hidden until then, and WebView2 is waited
//! for without a limit, so without this a start that got stuck would leave Banana running with nothing to see.

use crate::diag_log::DiagLog;
use std::{
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel},
    time::{Duration, Instant, SystemTime},
};

/// How long a start may take before Banana asks. A cold WebView2 on a slow disk can take well over 15 s.
const LATE_TICKS: u32 = 45;
/// Counted in short ticks, so time the PC spent asleep does not count.
const TICK: Duration = Duration::from_secs(1);

pub const LATE_MESSAGE: &str = "Banana's window hasn't opened yet. If this keeps happening, restart your PC.\n\nClose Banana now? Choose No to keep waiting.";

/// Writes each step of the start to the log as it begins, so the last line names the step that got stuck.
#[derive(Debug)]
pub struct StartLog {
    diag: DiagLog,
    clock: Instant,
}

impl StartLog {
    pub fn new(diag: DiagLog) -> Self {
        Self {
            diag,
            clock: Instant::now(),
        }
    }

    pub fn step(&self, name: &'static str) {
        self.write(&format!("start step={name}"));
    }

    /// A step that ended the start. `error` is only searched for its Windows error code.
    pub fn failed(&self, name: &'static str, error: &str) {
        let code = error_code(error).unwrap_or("none");
        self.write(&format!("start failed step={name} code={code}"));
    }

    fn write(&self, line: &str) {
        let ms = self.clock.elapsed().as_millis();
        self.diag
            .write(SystemTime::now(), &format!("{line} at_ms={ms}"));
    }
}

/// The `0x80070005` in an error text such as `Error { code: HRESULT(0x80070005), message: ".." }`. The rest of the text
/// comes from Windows in the user's language and stays out of the log.
fn error_code(error: &str) -> Option<&str> {
    let code = error.split_once("HRESULT(")?.1.split_once(')')?.0;
    let digits = code.strip_prefix("0x")?;
    (digits.len() <= 8 && digits.bytes().all(|b| b.is_ascii_hexdigit())).then_some(code)
}

/// Held until the page has loaded. Dropping it ends the watch.
#[derive(Debug)]
pub struct StartWatch(#[allow(dead_code)] Sender<()>);

impl StartWatch {
    /// Runs `ask` on a thread of its own when the page is late, and `quit` when it answers yes and the page still has
    /// not come by then.
    pub fn spawn(
        diag: DiagLog,
        ask: impl FnOnce() -> bool + Send + 'static,
        quit: impl FnOnce() + Send + 'static,
    ) -> Option<Self> {
        let (loaded, waiting) = channel();
        std::thread::Builder::new()
            .name("start-watch".into())
            .spawn(move || {
                if !is_late(&waiting, LATE_TICKS, TICK) {
                    return;
                }
                diag.write(SystemTime::now(), "start late, asking");
                if ask() && still_waiting(&waiting) {
                    diag.write(SystemTime::now(), "start given up");
                    quit();
                }
            })
            .ok()
            .map(|_| Self(loaded))
    }
}

fn is_late(waiting: &Receiver<()>, ticks: u32, tick: Duration) -> bool {
    (0..ticks).all(|_| waiting.recv_timeout(tick) == Err(RecvTimeoutError::Timeout))
}

fn still_waiting(waiting: &Receiver<()>) -> bool {
    waiting.try_recv() == Err(TryRecvError::Empty)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_start_is_late_only_while_the_page_is_missing() {
        let (loaded, waiting) = channel::<()>();
        assert!(is_late(&waiting, 3, Duration::from_millis(1)));
        assert!(still_waiting(&waiting));
        // The page came while the question was open: a yes must not close it any more.
        drop(loaded);
        assert!(!is_late(&waiting, 3, Duration::from_millis(1)));
        assert!(!still_waiting(&waiting));
    }

    #[test]
    fn only_the_code_of_an_error_reaches_the_log() {
        let error = r#"WebView2 error: WindowsError(Error { code: HRESULT(0x80070005), message: "C:\\Users\\x" })"#;
        assert_eq!(error_code(error), Some("0x80070005"));
        assert_eq!(error_code("HRESULT(C:\\Users)"), None);
        assert_eq!(error_code("no code"), None);
    }
}
