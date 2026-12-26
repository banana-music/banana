//! Scripted runs of the window on macOS, where the web view has no remote debugging port to drive it through. A `cdp-test`
//! build runs the JavaScript file named by `BANANA_TEST_SCRIPT` in the page and ends with what that file leaves in
//! `window.__bananaTestResult`. No other build has any of this.

use std::{ffi::OsStr, fs, io, path::Path, time::Duration};

#[cfg(all(target_os = "macos", feature = "cdp-test"))]
pub use on_screen::TestScript;

/// How often the page is asked for the result.
const ASK_EVERY: Duration = Duration::from_millis(500);

/// How long a run may take. It counts from the start of Banana, so a page that never loads ends the run too.
const LIMIT: Duration = Duration::from_secs(60);

// The exit codes of a run. Banana's own are 4 to 7 (shell.rs).
const PASSED: u8 = 0;
const FAILED: u8 = 20;
const NO_RESULT: u8 = 21;

/// What a run does next. Times count from its start.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// Nothing before this time.
    WaitUntil(Duration),
    /// Ask the page for the result.
    Ask,
    /// Write the text to the terminal and close Banana with this exit code.
    End(u8, String),
}

/// What a run does `now`. `asked` is when the page was last asked, or when it loaded, and `None` before that. `answer` is
/// the last one it gave, as JSON. `closing` is true when Banana is about to end anyway, for example because its window was
/// closed.
pub fn next_step(now: Duration, asked: Option<Duration>, answer: &str, closing: bool) -> Step {
    // The script is still busy while the answer is anything but a text with something in it.
    let result: String = serde_json::from_str(answer).unwrap_or_default();
    if !result.is_empty() {
        let code = if result.starts_with("ok") {
            PASSED
        } else {
            FAILED
        };
        return Step::End(code, result);
    }
    let why = match asked {
        _ if closing => "Banana closed before the script left a result",
        None if now >= LIMIT => "the page did not load in 60 seconds",
        Some(_) if now >= LIMIT => "the script left no result in 60 seconds",
        None => return Step::WaitUntil(LIMIT),
        Some(at) if now < at + ASK_EVERY => return Step::WaitUntil(LIMIT.min(at + ASK_EVERY)),
        Some(_) => return Step::Ask,
    };
    Step::End(NO_RESULT, why.into())
}

/// Reads the script that `BANANA_TEST_SCRIPT` names, if it is set. As for `BANANA_TEST_PICK_FOLDER` the path must be
/// absolute. A script that cannot be read is an error, because a run without one would never end.
pub fn read_script(path: Option<&OsStr>) -> io::Result<Option<String>> {
    let Some(path) = path.map(Path::new) else {
        return Ok(None);
    };
    if !path.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "BANANA_TEST_SCRIPT needs an absolute path",
        ));
    }
    fs::read_to_string(path).map(Some)
}

/// The part that needs the window. mac.rs calls it.
#[cfg(all(target_os = "macos", feature = "cdp-test"))]
mod on_screen {
    use super::{ASK_EVERY, Step, next_step, read_script};
    use std::{
        io::{self, Write},
        sync::{Arc, Mutex, PoisonError},
        time::{Duration, Instant},
    };
    use tao::event_loop::ControlFlow;
    use wry::WebView;

    /// Always gives a text: wry panics on a value that JSON cannot hold.
    const RESULT: &str = "String(window.__bananaTestResult ?? '')";

    /// One scripted run.
    #[derive(Debug)]
    pub struct TestScript {
        /// Taken when it runs, so a page that loads again does not run it twice.
        script: Option<String>,
        start: Instant,
        asked: Option<Duration>,
        /// The page's last answer. It comes on a later turn of the event loop than the question.
        answer: Arc<Mutex<String>>,
        ended: bool,
    }

    impl TestScript {
        /// The run that `BANANA_TEST_SCRIPT` asks for, if any. Called before the window is made, so a script that cannot
        /// be read stops the start.
        pub fn from_env() -> io::Result<Option<Self>> {
            let path = std::env::var_os("BANANA_TEST_SCRIPT");
            let script = read_script(path.as_deref())?;
            Ok(script.map(|script| Self {
                script: Some(script),
                start: Instant::now(),
                asked: None,
                answer: Arc::default(),
                ended: false,
            }))
        }

        /// Runs the script in the page that has just loaded. Not earlier: until then wry queues what it is given and never
        /// answers it.
        pub fn page_loaded(&mut self, webview: &WebView) {
            if let Some(script) = self.script.take() {
                let _ = webview.evaluate_script(&script);
                self.asked = Some(self.start.elapsed());
            }
        }

        /// Takes the run further. Called last in every turn of the event loop. The run ends through `control_flow`, so
        /// Banana closes the way it always does, with the last save.
        pub fn step(&mut self, webview: &WebView, control_flow: &mut ControlFlow) {
            if self.ended {
                return;
            }
            let now = self.start.elapsed();
            let closing = matches!(control_flow, ControlFlow::ExitWithCode(_));
            let answer = locked(&self.answer).clone();
            match next_step(now, self.asked, &answer, closing) {
                Step::WaitUntil(time) => *control_flow = ControlFlow::WaitUntil(self.start + time),
                Step::Ask => {
                    let answer = Arc::clone(&self.answer);
                    let _ = webview.evaluate_script_with_callback(RESULT, move |json| {
                        *locked(&answer) = json;
                    });
                    self.asked = Some(now);
                    *control_flow = ControlFlow::WaitUntil(self.start + now + ASK_EVERY);
                }
                Step::End(code, text) => {
                    self.ended = true;
                    let _ = writeln!(io::stdout().lock(), "{text}");
                    *control_flow = ControlFlow::ExitWithCode(code.into());
                }
            }
        }
    }

    fn locked(answer: &Mutex<String>) -> std::sync::MutexGuard<'_, String> {
        answer.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn the_page_is_asked_every_half_second_once_it_has_loaded() {
        let ms = Duration::from_millis;
        assert_eq!(
            next_step(SECOND, None, "", false),
            Step::WaitUntil(LIMIT),
            "a page that has not loaded is not asked"
        );
        let asked = Some(SECOND);
        assert_eq!(
            next_step(SECOND, asked, "", false),
            Step::WaitUntil(ms(1_500))
        );
        assert_eq!(
            next_step(ms(1_499), asked, "", false),
            Step::WaitUntil(ms(1_500))
        );
        assert_eq!(next_step(ms(1_500), asked, "", false), Step::Ask);
        // The last wait stops at the limit, not half a second after it.
        assert_eq!(
            next_step(ms(59_800), Some(ms(59_700)), "", false),
            Step::WaitUntil(LIMIT)
        );
    }

    #[test]
    fn a_text_that_starts_with_ok_passes_and_any_other_fails() {
        // Nothing of a long text may be missing in the terminal.
        let long = "one more step\n".repeat(1_000) + "the last song did not start";
        for (text, code) in [
            ("ok", 0),
            ("ok, two songs played", 0),
            ("the song did not start", 20),
            ("not ok", 20),
            ("OK", 20),
            (" ok", 20),
            ("\"ok\"", 20),
            ("two\nlines", 20),
            (long.as_str(), 20),
        ] {
            let answer = serde_json::to_string(text).unwrap();
            let end = Step::End(code, text.into());
            assert_eq!(next_step(SECOND, Some(SECOND), &answer, false), end);
            // A result that is there counts, however late it is and even when the window is closing.
            assert_eq!(next_step(LIMIT, Some(SECOND), &answer, true), end);
        }
    }

    #[test]
    fn an_answer_without_a_text_is_not_a_result() {
        // wry gives nothing at all for a failed question, and JSON for the rest.
        for answer in ["", "\"\"", "null", "true", "20", "{\"ok\":true}", "ok"] {
            assert_eq!(
                next_step(2 * SECOND, Some(SECOND), answer, false),
                Step::Ask,
                "{answer}"
            );
        }
    }

    #[test]
    fn a_run_without_a_result_ends_after_a_minute() {
        let almost = Duration::from_millis(59_999);
        let minute = Duration::from_secs(60);
        assert_eq!(next_step(almost, Some(SECOND), "", false), Step::Ask);
        assert_eq!(
            next_step(minute, Some(SECOND), "\"\"", false),
            Step::End(21, "the script left no result in 60 seconds".into())
        );
        assert_eq!(next_step(almost, None, "", false), Step::WaitUntil(minute));
        assert_eq!(
            next_step(minute, None, "", false),
            Step::End(21, "the page did not load in 60 seconds".into())
        );
    }

    #[test]
    fn a_window_closed_before_the_result_does_not_pass() {
        for asked in [None, Some(SECOND)] {
            assert_eq!(
                next_step(SECOND, asked, "", true),
                Step::End(21, "Banana closed before the script left a result".into())
            );
        }
    }

    #[test]
    fn a_script_that_is_named_but_cannot_be_read_is_an_error() {
        let read = |path: &Path| read_script(Some(path.as_os_str()));
        assert_eq!(read_script(None).unwrap(), None, "a run without a script");

        let folder = std::env::temp_dir().join(format!("banana-script-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("script.js");
        let missing = read(&file).unwrap_err();
        // A real script has many lines, and the page gets them all.
        let text = "const row = document.querySelector('tr');\nrow.click();\n\nwindow.__bananaTestResult = 'ok';\n";
        fs::write(&file, text).unwrap();
        let script = read(&file).unwrap();
        fs::write(&file, [0xff, 0xfe]).unwrap();
        let not_text = read(&file).unwrap_err();
        let not_a_file = read(&folder);
        fs::remove_dir_all(&folder).unwrap();

        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
        assert_eq!(script.as_deref(), Some(text));
        assert_eq!(not_text.kind(), io::ErrorKind::InvalidData);
        assert!(not_a_file.is_err());
        // These tests run in the crate's folder, so this file is there. Only a full path is taken.
        assert_eq!(
            read(Path::new("Cargo.toml")).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }
}
