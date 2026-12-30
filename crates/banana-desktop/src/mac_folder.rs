//! The folder dialog on macOS.
//!
//! Windows shows a dialog that holds the window's thread until it closes. On macOS that would run a second event loop
//! inside tao's, which can freeze Banana. Here the dialog is a sheet on the window, the loop goes on, and the answer is
//! read once the dialog says that it closed.

use crate::{config, core_thread::CoreMsg, roots::validate_new_root};
use std::{
    fmt,
    future::{self, Future},
    path::{Path, PathBuf},
    pin::Pin,
    sync::Arc,
    task::{Context, Poll, Wake, Waker},
};
use tao::window::Window;

/// The picked folder, or `None` when the dialog was closed without one.
type Answer = Option<PathBuf>;

/// An open folder dialog. Keep it until [`poll`](Self::poll) gives the messages: the core ignores every further folder
/// request until it hears that the dialog closed.
pub struct FolderPicker {
    /// `None` once the answer went out.
    dialog: Option<Pin<Box<dyn Future<Output = Answer>>>>,
    waker: Waker,
    /// The saved folders, to check the pick against.
    roots: Vec<String>,
}

impl fmt::Debug for FolderPicker {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FolderPicker")
            .finish_non_exhaustive()
    }
}

impl FolderPicker {
    /// Opens the dialog on `window`. Call it from inside the running event loop: before the loop runs, rfd falls back to
    /// the dialog that holds the thread.
    ///
    /// `notify` runs once, when the dialog closes. All it may do is send an event to the loop, which then calls
    /// [`poll`](Self::poll). rfd still holds its own lock while `notify` runs, so reading the answer there would freeze
    /// Banana.
    ///
    /// In `cdp-test` builds `BANANA_TEST_PICK_FOLDER` answers instead of the dialog, so a test never waits for a person.
    pub fn open(
        window: &Window,
        roots: Vec<String>,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        if let Some(folder) = config::test_pick_folder(
            std::env::var_os("BANANA_TEST_PICK_FOLDER").as_deref(),
            cfg!(feature = "cdp-test"),
        ) {
            return Self::watch(future::ready(Some(folder)), roots, notify);
        }
        let dialog = rfd::AsyncFileDialog::new()
            .set_title("Add a music folder")
            .set_parent(window)
            .pick_folder();
        Self::watch(async { dialog.await.map(PathBuf::from) }, roots, notify)
    }

    pub(crate) fn watch(
        dialog: impl Future<Output = Answer> + 'static,
        roots: Vec<String>,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let waker = Waker::from(Arc::new(Notify(notify)));
        let mut dialog: Pin<Box<dyn Future<Output = Answer>>> = Box::pin(dialog);
        // rfd learns whom to wake from the first read, so it happens now. Without it nobody hears the dialog close.
        if let Poll::Ready(answer) = dialog.as_mut().poll(&mut Context::from_waker(&waker)) {
            // An answer that is already there wakes nobody. It waits for `poll`, as every other one does.
            dialog = Box::pin(future::ready(answer));
            waker.wake_by_ref();
        }
        Self {
            dialog: Some(dialog),
            waker,
            roots,
        }
    }

    /// The messages for the core, in order, once the dialog has closed. `None` while it is open and after the messages
    /// went out.
    pub fn poll(&mut self) -> Option<Vec<CoreMsg>> {
        let dialog = self.dialog.as_mut()?;
        let Poll::Ready(answer) = dialog.as_mut().poll(&mut Context::from_waker(&self.waker))
        else {
            return None;
        };
        self.dialog = None;
        Some(messages(&self.roots, answer.as_deref()))
    }
}

/// Runs `notify` when the dialog wakes it.
struct Notify<F>(F);

impl<F: Fn() + Send + Sync> Wake for Notify<F> {
    fn wake(self: Arc<Self>) {
        (self.0)();
    }
}

/// What the core is told about an answer, the same as on Windows: the new folder or why it was refused, and always that
/// the dialog closed.
fn messages(roots: &[String], picked: Option<&Path>) -> Vec<CoreMsg> {
    let mut messages = Vec::new();
    if let Some(picked) = picked {
        messages.push(match validate_new_root(roots, picked) {
            Ok(root) => CoreMsg::RootAdded(root),
            Err(reason) => CoreMsg::RootRefused(reason),
        });
    }
    messages.push(CoreMsg::PickerClosed);
    messages
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::roots::RootError;
    use std::{
        fs,
        sync::{
            Mutex,
            atomic::{AtomicUsize, Ordering},
        },
    };

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("banana-folder-{}-{tag}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn text(&self) -> String {
            self.0.to_str().unwrap().to_owned()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Stands in for rfd's dialog and keeps its habits: it learns whom to wake only when it is read, it wakes them while
    /// its own lock is held, and it gives the answer once.
    #[derive(Clone, Default)]
    pub(crate) struct FakeDialog(Arc<Mutex<FakeState>>);

    #[derive(Default)]
    struct FakeState {
        waker: Option<Waker>,
        answer: Option<Answer>,
    }

    impl FakeDialog {
        pub(crate) fn close(&self, answer: Answer) {
            let mut state = self.0.lock().unwrap();
            state.answer = Some(answer);
            if let Some(waker) = state.waker.take() {
                waker.wake();
            }
        }
    }

    impl Future for FakeDialog {
        type Output = Answer;

        fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Answer> {
            let mut state = self.0.lock().unwrap();
            if let Some(answer) = state.answer.take() {
                return Poll::Ready(answer);
            }
            state.waker = Some(context.waker().clone());
            Poll::Pending
        }
    }

    /// Counts how often the event loop was told.
    #[derive(Clone, Default)]
    struct Told(Arc<AtomicUsize>);

    impl Told {
        fn notify(&self) -> impl Fn() + Send + Sync + 'static {
            let told = Arc::clone(&self.0);
            move || {
                told.fetch_add(1, Ordering::SeqCst);
            }
        }

        fn times(&self) -> usize {
            self.0.load(Ordering::SeqCst)
        }
    }

    #[test]
    fn a_good_pick_adds_the_folder_and_says_that_the_dialog_closed() {
        let music = Scratch::new("good");
        let messages = messages(&[], Some(&music.0));
        assert!(
            matches!(&messages[..], [CoreMsg::RootAdded(root), CoreMsg::PickerClosed] if *root == music.text()),
            "{messages:?}"
        );
    }

    #[test]
    fn a_refused_pick_says_why_and_that_the_dialog_closed() {
        let music = Scratch::new("refused");
        let messages = messages(&[music.text()], Some(&music.0));
        assert!(
            matches!(
                messages[..],
                [
                    CoreMsg::RootRefused(RootError::AlreadyCovered),
                    CoreMsg::PickerClosed
                ]
            ),
            "{messages:?}"
        );
    }

    #[test]
    fn a_dialog_closed_without_a_pick_says_only_that_it_closed() {
        let messages = messages(&[], None);
        assert!(
            matches!(messages[..], [CoreMsg::PickerClosed]),
            "{messages:?}"
        );
    }

    #[test]
    fn nothing_comes_out_while_the_dialog_is_open_and_the_answer_comes_out_once() {
        let music = Scratch::new("once");
        let (dialog, told) = (FakeDialog::default(), Told::default());
        let mut picker = FolderPicker::watch(dialog.clone(), Vec::new(), told.notify());
        assert!(picker.poll().is_none());
        assert!(picker.poll().is_none());
        assert_eq!(told.times(), 0);

        dialog.close(Some(music.0.clone()));
        assert_eq!(told.times(), 1);
        let messages = picker.poll().unwrap();
        assert!(
            matches!(&messages[..], [CoreMsg::RootAdded(root), CoreMsg::PickerClosed] if *root == music.text()),
            "{messages:?}"
        );
        assert!(picker.poll().is_none());
        assert_eq!(told.times(), 1);
    }

    #[test]
    fn the_loop_is_told_even_when_nobody_read_the_dialog_before_it_closed() {
        let (dialog, told) = (FakeDialog::default(), Told::default());
        let mut picker = FolderPicker::watch(dialog.clone(), Vec::new(), told.notify());
        dialog.close(None);
        assert_eq!(told.times(), 1);
        assert!(matches!(
            picker.poll().as_deref(),
            Some([CoreMsg::PickerClosed])
        ));
    }

    /// The way of `BANANA_TEST_PICK_FOLDER`, and of rfd when it had to fall back to the dialog that holds the thread.
    #[test]
    fn an_answer_that_is_there_at_once_takes_the_same_way() {
        let music = Scratch::new("at-once");
        let told = Told::default();
        let answer = future::ready(Some(music.0.clone()));
        let mut picker = FolderPicker::watch(answer, vec![music.text()], told.notify());
        assert_eq!(told.times(), 1);
        assert!(matches!(
            picker.poll().as_deref(),
            Some([
                CoreMsg::RootRefused(RootError::AlreadyCovered),
                CoreMsg::PickerClosed
            ])
        ));
        assert!(picker.poll().is_none());
        assert_eq!(told.times(), 1);
    }
}
