//! The message that Banana shows on macOS when it cannot start or go on. A listener who opens Banana from the Finder never
//! sees what it writes to a terminal.

use rfd::{MessageDialog, MessageLevel};

/// Shows `message` under the name Banana and returns once the listener has closed it. macOS draws it outside Banana, so it
/// needs neither a window nor a running event loop: it works before the loop starts and after it ends.
///
/// Call it on the main thread, the only one rfd takes when no loop runs. Banana does nothing else in the meantime, so hide
/// its window first.
///
/// `cdp-test` builds show nothing, so a test run never waits for a person.
pub fn show(message: &str) {
    show_with(message, cfg!(feature = "cdp-test"), |dialog| {
        dialog.show();
    });
}

/// [`show`] with the way to open the dialog given, so a test never opens one.
fn show_with(message: &str, test_build: bool, open: impl FnOnce(MessageDialog)) {
    if test_build {
        return;
    }
    // Without a window to belong to, rfd leaves the dialog to macOS.
    open(
        MessageDialog::new()
            .set_level(MessageLevel::Error)
            .set_title("Banana")
            .set_description(message),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_message_has_bananas_name_the_reason_and_one_button_and_belongs_to_no_window() {
        let mut opened = String::new();
        show_with("Banana could not start (window).", false, |dialog| {
            opened = format!("{dialog:?}");
        });
        assert_eq!(
            opened,
            "MessageDialog { title: \"Banana\", description: \"Banana could not start (window).\", level: Error, \
             buttons: Ok, parent: None, parent_display: None }"
        );
    }

    #[test]
    fn a_test_build_has_no_message_to_show() {
        show_with("Banana could not start (window).", true, |dialog| {
            panic!("{dialog:?}");
        });
        // On the thread of a test rfd would panic instead of opening anything.
        #[cfg(feature = "cdp-test")]
        show("Banana could not start (window).");
    }

    /// Nothing can open in a unit test, so this looks for the words that pass a message on.
    #[test]
    fn main_hands_the_message_to_the_dialog() {
        let code = |file: &str| {
            let lines = file.lines().filter_map(|line| line.split("//").next());
            let words: Vec<_> = lines.flat_map(str::split_whitespace).collect();
            words.join(" ")
        };
        let main = code(include_str!("main.rs"));
        assert!(main.contains("exit_code(run(), &mut io::stderr(), show)"));
        assert!(main.contains("use banana_desktop::mac_alert::show;"));
        let show = code(include_str!("mac_alert.rs"));
        assert!(show.contains("cfg!(feature = \"cdp-test\"), |dialog| { dialog.show(); })"));
    }
}
