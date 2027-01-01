//! The sign-in to SoundCloud on a Mac, as soundcloud_signin.rs is on Windows: SoundCloud's own page in a window of its own,
//! and where the session is kept that somebody got there.
//!
//! A window cannot open in a unit test, so it is a [`View`] for [`SoundCloudSignIn`], which decides when it opens, is read and
//! closes. `mac.rs` passes it every event of its loop.
//!
//! The window differs from the one on Windows where WebKit does:
//!
//! - Its pages are in a private session, of which nothing is on the disk and which is gone with them. So there is no folder
//!   to delete, not after a crash either.
//! - wry says of an address that a page wants to go to, but not whether that is for the window or for a frame in it. The
//!   frames need other sites, such as the one that asks whether somebody is a robot. So the window's own address is checked
//!   once a page is there, and the sign-in ends when it is not SoundCloud's.
//! - wry does not tell when a page closed its own window. The popup's page is asked.
//! - While wry waits for the cookies it lets macOS hand out other events, and tao stops for good when a click in the Dock, a
//!   link or the end of Banana comes in the middle of one that it is passing on. So the cookies are not read in an event of
//!   the loop but in the answer to a question that the page gets, and what they say comes back as an event.

use crate::{
    addons::{SessionStore, SignInWindowCommand},
    core_thread::CoreMsg,
    diag_log::DiagLog,
    mac_secret,
    mac_window::{BEAT_MS, UserEvent, log_both},
    soundcloud_signin_rules::{
        COOKIE_URL, POPUP_SIZE, POPUP_TITLE, SESSION_TARGET, SETTLE, SIGN_IN_URL, SessionToken,
        SignInPoll, WINDOW_MIN, WINDOW_SIZE, WINDOW_TITLE, allowed_navigation,
        allowed_popup_navigation, popup_size, popup_title, session_cookie,
    },
};
use banana_addon::AccountToken;
use std::{
    cell::{Cell, RefCell},
    fmt, fs, io,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::EventLoopWindowTarget,
    window::{Window, WindowBuilder, WindowId},
};
use wry::{
    NewWindowFeatures, NewWindowResponse, PageLoadEvent, PermissionResponse, WebView,
    WebViewBuilder, WebViewBuilderExtDarwin as _, WebViewBuilderExtMacos as _,
    WebViewExtMacOS as _,
};

/// The way to the loop, from a page's answer too.
type Tell = Arc<dyn Fn(PageSays) + Send + Sync>;

/// How often the popup is asked whether it closed itself. Until then it is there empty, and the page gets no other.
const POPUP_BEAT_MS: u64 = 100;

/// Something for the sign-in window, or from it.
#[derive(Debug)]
pub enum SignInEvent {
    /// From the core.
    Command(SignInWindowCommand),
    /// From the pages of the window with this number. That one may be closed by now, and another be open.
    Page(u64, PageSays),
}

/// What comes from the pages of a sign-in window.
#[derive(Debug)]
pub enum PageSays {
    /// SoundCloud's session cookie as it is now. Its `Debug` does not show it.
    Session(Option<SessionToken>),
    /// The window shows a page that is not SoundCloud's.
    Strayed,
    /// macOS ended the process of the window's page, which leaves the window empty.
    Lost,
    PopupOpened,
    /// The page of the popup with this number closed its window, or its process ended.
    PopupClosed(u32),
}

/// Which of the sign-in's windows an event is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Main,
    Popup,
}

/// The sign-in window with its popup, as far as [`SoundCloudSignIn`] needs them. Both close when it is dropped.
pub trait View {
    /// What a new window is made with.
    type Target;
    /// `None` for a window that is not of this sign-in.
    fn which(&self, window: WindowId) -> Option<Which>;
    /// Brings the window to the front, also out of the Dock, and the popup before it.
    fn focus(&self);
    /// Asks for SoundCloud's session cookie. The answer comes as an event, or not at all: before the first page, for one.
    fn ask_session(&self);
    /// The number of the popup that is open.
    fn popup(&self) -> Option<u32>;
    /// Asks the popup's page whether it closed its window. The answer comes as an event.
    fn ask_popup(&self);
    /// Closes the popup and has a hidden window ready for the next one.
    fn close_popup(&self, target: &Self::Target);
}

/// Tells a sign-in from what the session cookie was before it.
#[derive(Default)]
struct Baseline(Option<Option<String>>);

impl Baseline {
    /// Takes the session cookie as it is now. The first call records the signed-out value; a later `oauth_token` that
    /// appears or differs from it is a sign-in. Not to be called before [`SETTLE`] is over.
    fn next(&mut self, current: Option<String>) -> SignInPoll {
        let Some(baseline) = &self.0 else {
            self.0 = Some(current);
            return SignInPoll::Waiting;
        };
        match current {
            Some(token) if baseline.as_ref() != Some(&token) => {
                SignInPoll::SignedIn(SessionToken::new(token))
            }
            _ => SignInPoll::Waiting,
        }
    }
}

struct Open<V> {
    number: u64,
    /// The add-on that it signs in to.
    id: String,
    view: V,
    baseline: Baseline,
    /// When to ask for the cookie.
    look_ms: u64,
}

/// The sign-in window while there is one, and the time at which the loop has to look at it.
pub struct SoundCloudSignIn<V: View> {
    open: Option<Open<V>>,
    /// How many there were, so each has a number of its own.
    opened: u64,
    /// In milliseconds from the start. `None` without a window, so nothing wakes the Mac up for it.
    next_ms: Option<u64>,
    /// The way back to the core.
    tell: Box<dyn Fn(CoreMsg)>,
    diag: DiagLog,
}

impl<V: View> fmt::Debug for SoundCloudSignIn<V> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SoundCloudSignIn")
            .field("open", &self.open.is_some())
            .field("next_ms", &self.next_ms)
            .finish_non_exhaustive()
    }
}

impl<V: View> SoundCloudSignIn<V> {
    pub fn new(tell: impl Fn(CoreMsg) + 'static, diag: DiagLog) -> Self {
        Self {
            open: None,
            opened: 0,
            next_ms: None,
            tell: Box::new(tell),
            diag,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// When the loop has to wake up for the window.
    pub fn next_ms(&self) -> Option<u64> {
        self.next_ms
    }

    /// One turn of the loop. `open` makes the window with the number that its events have to bear, and says why when it cannot.
    pub fn turn(
        &mut self,
        event: &Event<'_, UserEvent>,
        target: &V::Target,
        now_ms: u64,
        open: impl FnOnce(u64) -> Result<V, String>,
    ) {
        match event {
            Event::UserEvent(UserEvent::SoundCloudSignIn(event)) => {
                self.hear(event, target, now_ms, open);
            }
            Event::NewEvents(_) if self.next_ms.is_some_and(|next_ms| now_ms >= next_ms) => {
                self.beat(now_ms);
            }
            Event::WindowEvent {
                window_id, event, ..
            } => {
                let which = self.open.as_ref();
                let which = which.and_then(|open| open.view.which(*window_id));
                self.window_event(which, event, target);
            }
            // Banana ends.
            Event::LoopDestroyed => drop(self.close()),
            _ => {}
        }
    }

    /// `which` is `None` for a window that is not of this sign-in.
    fn window_event(&mut self, which: Option<Which>, event: &WindowEvent<'_>, target: &V::Target) {
        if !matches!(event, WindowEvent::CloseRequested | WindowEvent::Destroyed) {
            return;
        }
        if which == Some(Which::Main) {
            self.end(false);
        } else if let (Some(Which::Popup), Some(open)) = (which, &self.open) {
            open.view.close_popup(target);
        }
    }

    fn hear(
        &mut self,
        event: &SignInEvent,
        target: &V::Target,
        now_ms: u64,
        open: impl FnOnce(u64) -> Result<V, String>,
    ) {
        match event {
            SignInEvent::Command(SignInWindowCommand::Open(id)) => {
                self.opened += 1;
                match open(self.opened) {
                    Ok(view) => {
                        // The first look says what the cookie is before the sign-in.
                        let settle = u64::try_from(SETTLE.as_millis()).unwrap_or(u64::MAX);
                        let look_ms = now_ms.saturating_add(settle);
                        self.open = Some(Open {
                            number: self.opened,
                            id: id.clone(),
                            view,
                            baseline: Baseline::default(),
                            look_ms,
                        });
                        self.next_ms = Some(look_ms);
                    }
                    Err(reason) => {
                        let line = format!("soundcloud sign-in window unavailable reason={reason}");
                        log_both(&self.diag, &line);
                        let id = id.clone();
                        (self.tell)(CoreMsg::SoundCloudSignInClosed { id, failed: true });
                    }
                }
            }
            // The window may have closed while this was on its way: then there is nothing to raise.
            SignInEvent::Command(SignInWindowCommand::Raise) => {
                if let Some(open) = &self.open {
                    open.view.focus();
                }
            }
            SignInEvent::Command(SignInWindowCommand::Close) => {
                self.close();
                (self.tell)(CoreMsg::SoundCloudSignInCleared);
            }
            SignInEvent::Page(number, says) => self.hear_page(*number, says, target, now_ms),
        }
    }

    fn hear_page(&mut self, number: u64, says: &PageSays, target: &V::Target, now_ms: u64) {
        let Some(open) = self.open.as_mut().filter(|open| open.number == number) else {
            return;
        };
        match says {
            PageSays::Session(session) => {
                let current = session.as_ref().map(|token| token.expose().to_owned());
                if let SignInPoll::SignedIn(token) = open.baseline.next(current) {
                    let token = AccountToken::new(token.expose());
                    if let Some(id) = self.close() {
                        (self.tell)(CoreMsg::SoundCloudSignInToken { id, token });
                    }
                }
            }
            PageSays::Strayed => {
                // At once: another site could keep SoundCloud's page from coming back, and the title would still name SoundCloud.
                log_both(&self.diag, "soundcloud sign-in left soundcloud");
                self.end(true);
            }
            PageSays::Lost => {
                log_both(&self.diag, "soundcloud sign-in page process ended");
                self.end(true);
            }
            PageSays::PopupOpened => {
                let soon_ms = now_ms.saturating_add(POPUP_BEAT_MS);
                self.next_ms = Some(open.look_ms.min(soon_ms));
            }
            PageSays::PopupClosed(popup) => {
                if open.view.popup() == Some(*popup) {
                    open.view.close_popup(target);
                }
            }
        }
    }

    /// Waits for no answer, so a page that gives none is asked again.
    fn beat(&mut self, now_ms: u64) {
        let Some(open) = &mut self.open else {
            self.next_ms = None;
            return;
        };
        if now_ms >= open.look_ms {
            open.view.ask_session();
            open.look_ms = now_ms.saturating_add(BEAT_MS);
        }
        self.next_ms = Some(open.look_ms);
        if open.view.popup().is_some() {
            open.view.ask_popup();
            self.next_ms = Some(open.look_ms.min(now_ms.saturating_add(POPUP_BEAT_MS)));
        }
    }

    /// Closes the window without a session: the listener closed it, or (`failed`) it does not work.
    fn end(&mut self, failed: bool) {
        if let Some(id) = self.close() {
            (self.tell)(CoreMsg::SoundCloudSignInClosed { id, failed });
        }
    }

    /// Closes the window, and with it its pages, their cookies and the popup. Gives the add-on that it was for.
    fn close(&mut self) -> Option<String> {
        self.next_ms = None;
        self.open.take().map(|open| open.id)
    }
}

/// Where the session is kept between runs: a file in Banana's data folder. `mac_secret.rs` says who can open it, and why it
/// is not in the Keychain.
#[derive(Debug)]
pub struct SessionFile {
    path: PathBuf,
    /// The user's folder for temporary files, as macOS names it, and what moves a file from there.
    temp: PathBuf,
    rename: fn(&Path, &Path) -> io::Result<()>,
}

impl SessionFile {
    /// For a Banana that starts. An empty file that one before it left in the folder for temporary files goes.
    pub fn new(data_dir: &Path) -> Self {
        Self::with_temp(data_dir, std::env::temp_dir())
    }

    fn with_temp(data_dir: &Path, temp: PathBuf) -> Self {
        let this = Self {
            path: data_dir.join(SESSION_TARGET),
            temp,
            rename: |from, to| fs::rename(from, to),
        };
        if let Ok(temp) = this.temp() {
            mac_secret::clear_moved(&temp);
        }
        this
    }

    fn temp(&self) -> io::Result<PathBuf> {
        mac_secret::temp_folder(&self.temp, mac_secret::user()?)
    }
}

impl SessionStore for SessionFile {
    fn save(&mut self, token: &AccountToken) -> io::Result<()> {
        // Banana's folder can have an access list, which a file that is made in there would take over.
        let (session, temp) = (token.expose().as_bytes(), self.temp().ok());
        mac_secret::write_moved(&self.path, session, temp.as_deref(), self.rename, || Ok(()))
    }

    fn read(&mut self) -> io::Result<Option<AccountToken>> {
        let Some(bytes) = mac_secret::read(&self.path)? else {
            return Ok(None);
        };
        let text = std::str::from_utf8(&bytes).map_err(|_| io::ErrorKind::InvalidData)?;
        let token = text.trim();
        // One that could not be deleted is empty.
        Ok((!token.is_empty()).then(|| AccountToken::new(token)))
    }

    /// The window's pages left nothing on the disk, so this is all there is.
    fn forget(&mut self) -> io::Result<()> {
        mac_secret::delete(&self.path)
    }
}

/// Whether a page of the sign-in, or a frame in one, may go to `url`. [`allowed_navigation`] then says whether the window
/// itself may stay there.
fn may_go(url: &str) -> bool {
    allowed_popup_navigation(url) || url == "about:srcdoc"
}

/// The popup's window, as far as [`Popup`] needs it.
trait PopupWindow {
    fn name(&self, title: &str);
    fn resize(&self, size: LogicalSize<f64>);
}

impl PopupWindow for Window {
    fn name(&self, title: &str) {
        self.set_title(title);
    }

    fn resize(&self, size: LogicalSize<f64>) {
        self.set_inner_size(size);
    }
}

/// The window for a sign-in at Google, Apple or Facebook, which is hidden until the page asks for one, and the page in it.
struct Popup<W = Window, P = WebView> {
    window: Option<W>,
    page: Option<P>,
    /// Of the page in it, or of the last one.
    number: u32,
}

impl<W: PopupWindow, P> Popup<W, P> {
    /// The window for one more page, in the size that was asked for, and that page's number. `None` while there is another.
    fn next(&mut self, asked: Option<LogicalSize<f64>>) -> Option<(u32, &W)> {
        if self.page.is_some() {
            return None;
        }
        self.number = self.number.wrapping_add(1);
        let window = self.window.as_ref()?;
        window.resize(popup_size(asked));
        Some((self.number, window))
    }

    /// Names the site in the window's title: it is how somebody sees whose page asks for the password.
    fn shows(&self, url: &str) {
        if let Some(window) = &self.window {
            window.name(&popup_title(url));
        }
    }
}

/// The window's page, which is also in [`PAGE`].
struct Page {
    view: WebView,
    /// Set while its cookies are read. See [`alone`].
    reading: Cell<bool>,
}

/// The page of the open window under that one's number.
struct Kept<T>(Option<(u64, Rc<T>)>);

impl<T> Kept<T> {
    /// A copy, because the window can close while somebody waits for the page's cookies.
    fn get(&self, number: u64) -> Option<Rc<T>> {
        let (_, page) = self.0.as_ref().filter(|(open, _)| *open == number)?;
        Some(Rc::clone(page))
    }

    /// Gives the page away when the window with this number closes. The next window's stays.
    fn let_go(&mut self, number: u64) -> Option<Rc<T>> {
        let (_, page) = self.0.take_if(|(open, _)| *open == number)?;
        Some(page)
    }
}

/// Does `read` unless one is going on, as a second could start in the middle of it.
fn alone<T>(reading: &Cell<bool>, read: impl FnOnce() -> T) -> Option<T> {
    if reading.replace(true) {
        return None;
    }
    let answer = read();
    reading.set(false);
    Some(answer)
}

thread_local! {
    /// An answer from WebKit can hold nothing but the window's number, since it has to be `Send`.
    static PAGE: RefCell<Kept<Page>> = const { RefCell::new(Kept(None)) };
}

/// Reads SoundCloud's session cookie from the window with this number. Not for an event of the loop, see the top of this
/// file. `None` when it cannot be read now, or the window is gone.
fn read_session(number: u64) -> Option<Option<SessionToken>> {
    let page = PAGE.with_borrow(|page| page.get(number))?;
    let cookies = alone(&page.reading, || page.view.cookies_for_url(COOKIE_URL))?;
    Some(session_cookie(&cookies.ok()?).map(SessionToken::new))
}

fn popup_window(target: &EventLoopWindowTarget<UserEvent>) -> Option<Window> {
    WindowBuilder::new()
        .with_title(POPUP_TITLE)
        .with_inner_size(LogicalSize::new(POPUP_SIZE.0, POPUP_SIZE.1))
        .with_visible(false)
        .build(target)
        .ok()
}

/// Opens what the sign-in page asked for in the popup's window. It gets the configuration that WebKit has for it, so it is in
/// the private session of the page and can hand the sign-in over to that. Refused while another popup is open.
fn open_popup(
    host: &Rc<RefCell<Popup>>,
    features: NewWindowFeatures,
    takes_focus: bool,
    send: &Tell,
) -> NewWindowResponse {
    let Ok(mut popup) = host.try_borrow_mut() else {
        return NewWindowResponse::Deny;
    };
    let Some((number, window)) = popup.next(features.size) else {
        return NewWindowResponse::Deny;
    };
    let lost = Arc::clone(send);
    // Weak, so the page does not keep itself alive.
    let titled = Rc::downgrade(host);
    let page = WebViewBuilder::new()
        .with_webview_configuration(features.opener.target_configuration)
        .with_devtools(false)
        .with_focused(takes_focus)
        .with_download_started_handler(|_, _| false)
        // Without an answer of its own wry says yes for Banana.
        .with_permission_handler(|_| PermissionResponse::Deny)
        .with_navigation_handler(|url| may_go(&url))
        // Sent once a page has replaced the one before it, so the title never names a site that is not showing yet.
        .with_on_page_load_handler(move |_, url| {
            if let Some(host) = titled.upgrade()
                && let Ok(popup) = host.try_borrow()
            {
                popup.shows(&url);
            }
        })
        .with_on_web_content_process_terminate_handler(move || lost(PageSays::PopupClosed(number)))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .build(window);
    let Ok(page) = page else {
        return NewWindowResponse::Deny;
    };
    window.set_visible(true);
    if takes_focus {
        window.set_focus();
    }
    let webview = page.webview().into_super();
    popup.page = Some(page);
    send(PageSays::PopupOpened);
    NewWindowResponse::Create { webview }
}

/// The real window.
pub struct SignInView {
    number: u64,
    popup: Rc<RefCell<Popup>>,
    page: Rc<Page>,
    window: Window,
    takes_focus: bool,
    send: Tell,
}

impl fmt::Debug for SignInView {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("SignInView").finish_non_exhaustive()
    }
}

impl SignInView {
    /// Opens the window with SoundCloud's sign-in page in a private session of its own, so every try starts signed out.
    /// `takes_focus` is false in a test run. What the pages say goes to `send` with `number`.
    pub fn open(
        target: &EventLoopWindowTarget<UserEvent>,
        takes_focus: bool,
        number: u64,
        send: impl Fn(SignInEvent) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let window = WindowBuilder::new()
            .with_title(WINDOW_TITLE)
            .with_inner_size(LogicalSize::new(WINDOW_SIZE.0, WINDOW_SIZE.1))
            .with_min_inner_size(LogicalSize::new(WINDOW_MIN.0, WINDOW_MIN.1))
            .with_focused(takes_focus)
            .build(target)
            .map_err(|error| format!("window: {error}"))?;
        let popup = Rc::new(RefCell::new(Popup {
            window: popup_window(target),
            page: None,
            number: 0,
        }));
        let send: Tell = Arc::new(move |says| send(SignInEvent::Page(number, says)));
        let (host, asked) = (Rc::clone(&popup), Arc::clone(&send));
        let (stray, lost) = (Arc::clone(&send), Arc::clone(&send));
        let view = WebViewBuilder::new()
            .with_incognito(true)
            .with_devtools(false)
            .with_focused(takes_focus)
            .with_download_started_handler(|_, _| false)
            // Without an answer of its own wry says yes for Banana.
            .with_permission_handler(|_| PermissionResponse::Deny)
            .with_navigation_handler(|url| may_go(&url))
            // At its start, so another site does not stay until it has loaded.
            .with_on_page_load_handler(move |event, url| {
                if matches!(event, PageLoadEvent::Started) && strayed(&url) {
                    stray(PageSays::Strayed);
                }
            })
            .with_on_web_content_process_terminate_handler(move || lost(PageSays::Lost))
            .with_new_window_req_handler(move |_, features| {
                open_popup(&host, features, takes_focus, &asked)
            })
            .with_url(SIGN_IN_URL)
            .build(&window)
            .map_err(|error| format!("page: {error}"))?;
        let reading = Cell::new(false);
        let page = Rc::new(Page { view, reading });
        PAGE.set(Kept(Some((number, Rc::clone(&page)))));
        Ok(Self {
            number,
            popup,
            page,
            window,
            takes_focus,
            send,
        })
    }
}

/// Whether the window itself shows an address where it may not be. There is none before its first page.
fn strayed(url: &str) -> bool {
    !url.is_empty() && !allowed_navigation(url)
}

impl View for SignInView {
    type Target = EventLoopWindowTarget<UserEvent>;

    fn which(&self, window: WindowId) -> Option<Which> {
        if window == self.window.id() {
            return Some(Which::Main);
        }
        let popup = self.popup.try_borrow().ok()?;
        (popup.window.as_ref()?.id() == window).then_some(Which::Popup)
    }

    fn focus(&self) {
        let popup = self.popup.try_borrow().ok();
        let popup = popup.as_ref().filter(|popup| popup.page.is_some());
        let popup = popup.and_then(|popup| popup.window.as_ref());
        for window in [Some(&self.window), popup].into_iter().flatten() {
            window.set_minimized(false);
            if self.takes_focus {
                window.set_focus();
            }
        }
    }

    fn ask_session(&self) {
        let (number, send) = (self.number, Arc::clone(&self.send));
        // Any question does: the answer comes from macOS, between two events of the loop.
        let _ = (self.page.view).evaluate_script_with_callback("0", move |answer| {
            if answer == "0"
                && let Some(session) = read_session(number)
            {
                send(PageSays::Session(session));
            }
        });
    }

    fn popup(&self) -> Option<u32> {
        let popup = self.popup.try_borrow().ok()?;
        popup.page.as_ref().map(|_| popup.number)
    }

    fn ask_popup(&self) {
        let Ok(popup) = self.popup.try_borrow() else {
            return;
        };
        if let Some(page) = &popup.page {
            let (number, send) = (popup.number, Arc::clone(&self.send));
            // Compared in the page, so whatever a site makes of the name, a yes or no comes back.
            let _ = page.evaluate_script_with_callback("window.closed === true", move |answer| {
                if answer == "true" {
                    send(PageSays::PopupClosed(number));
                }
            });
        }
    }

    fn close_popup(&self, target: &Self::Target) {
        if let Ok(mut popup) = self.popup.try_borrow_mut() {
            popup.page = None;
            // Not only hidden: a window that is hidden in full screen leaves its black space behind.
            popup.window = None;
            popup.window = popup_window(target);
        }
    }
}

impl Drop for SignInView {
    fn drop(&mut self) {
        let page = PAGE.with_borrow_mut(|page| page.let_go(self.number));
        drop(page);
        // The session is gone with its pages. This is for one that WebKit still holds for a moment.
        let _ = self.page.view.clear_all_browsing_data();
        // The page holds the popup, so it would outlive the page that opened it.
        if let Ok(mut popup) = self.popup.try_borrow_mut() {
            popup.page = None;
            popup.window = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::Cell,
        os::unix::fs::PermissionsExt,
        process::Command,
        sync::atomic::{AtomicUsize, Ordering},
    };
    use tao::event::StartCause;

    const ADDON: &str = "soundcloud-web";
    const SETTLE_MS: u64 = 3_000;

    /// SoundCloud, as far as the loop sees it: its cookie, and what was asked of the two windows.
    #[derive(Default)]
    struct Site {
        cookie: RefCell<Option<String>>,
        popup: Cell<Option<u32>>,
        /// The number of the open window, and whether it was asked for the cookie and owes the answer.
        number: Cell<u64>,
        owes: Cell<bool>,
        opened: Cell<usize>,
        closed: Cell<usize>,
        asked: RefCell<Vec<&'static str>>,
    }

    struct FakeView(Rc<Site>);

    impl FakeView {
        fn note(&self, what: &'static str) {
            self.0.asked.borrow_mut().push(what);
        }
    }

    impl View for FakeView {
        type Target = ();

        fn which(&self, _: WindowId) -> Option<Which> {
            unreachable!("only tao can make a number of a window")
        }

        fn focus(&self) {
            self.note("focus");
        }

        fn ask_session(&self) {
            self.note("session");
            self.0.owes.set(true);
        }

        fn popup(&self) -> Option<u32> {
            self.0.popup.get()
        }

        fn ask_popup(&self) {
            self.note("ask popup");
        }

        fn close_popup(&self, (): &()) {
            self.0.popup.set(None);
            self.note("close popup");
        }
    }

    impl Drop for FakeView {
        fn drop(&mut self) {
            self.0.closed.set(self.0.closed.get() + 1);
        }
    }

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let (process, next) = (std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
            let dir = std::env::temp_dir().join(format!("banana-sc-signin-{process}-{next}"));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// The loop as `mac.rs` runs it, with a clock that the test moves.
    struct Run {
        sign_in: SoundCloudSignIn<FakeView>,
        site: Rc<Site>,
        told: Rc<RefCell<Vec<CoreMsg>>>,
        now_ms: u64,
        works: bool,
        answers: bool,
        dir: Scratch,
    }

    impl Run {
        fn new() -> Self {
            let (dir, told) = (Scratch::new(), Rc::<RefCell<Vec<_>>>::default());
            let core = Rc::clone(&told);
            Self {
                sign_in: SoundCloudSignIn::new(
                    move |message| core.borrow_mut().push(message),
                    DiagLog::new(&dir.0),
                ),
                site: Rc::default(),
                told,
                now_ms: 700,
                works: true,
                answers: true,
                dir,
            }
        }

        /// The window is open, and what the cookie was before the sign-in is known.
        fn waiting() -> Self {
            let mut run = Self::new();
            run.command(SignInWindowCommand::Open(ADDON.into()));
            run.wait(SETTLE_MS);
            run.site.asked.take();
            run
        }

        fn turn(&mut self, event: &Event<'_, UserEvent>) {
            let site = &self.site;
            let works = self.works;
            self.sign_in.turn(event, &(), self.now_ms, |number| {
                if !works {
                    return Err("window: none".into());
                }
                site.opened.set(site.opened.get() + 1);
                site.number.set(number);
                Ok(FakeView(Rc::clone(site)))
            });
        }

        fn hear(&mut self, event: SignInEvent) {
            self.turn(&Event::UserEvent(UserEvent::SoundCloudSignIn(event)));
        }

        /// From the window that is open, or was the last.
        fn page(&mut self, says: PageSays) {
            self.hear(SignInEvent::Page(self.site.number.get(), says));
        }

        fn answer(&mut self) {
            let cookie = self.site.cookie.borrow().clone();
            self.page(PageSays::Session(cookie.map(SessionToken::new)));
        }

        fn command(&mut self, command: SignInWindowCommand) {
            self.hear(SignInEvent::Command(command));
        }

        fn window(&mut self, about: Option<Which>, event: WindowEvent<'static>) {
            self.sign_in.window_event(about, &event, &());
        }

        /// Lets time go by. Like tao it runs the loop only when it was asked to.
        fn wait(&mut self, ms: u64) {
            let end = self.now_ms + ms;
            while let Some(next_ms) = self.sign_in.next_ms().filter(|next_ms| *next_ms <= end) {
                self.now_ms = next_ms;
                self.turn(&Event::NewEvents(StartCause::Poll));
                assert_ne!(self.sign_in.next_ms(), Some(next_ms), "it never sleeps");
                if self.site.owes.take() && self.answers {
                    self.answer();
                }
            }
            self.now_ms = end;
        }

        fn cookie(&self, value: Option<&str>) {
            *self.site.cookie.borrow_mut() = value.map(str::to_owned);
        }

        fn asked(&self) -> Vec<&'static str> {
            self.site.asked.take()
        }

        /// What the core heard since the last time, in short.
        fn told(&self) -> Vec<String> {
            let told = self.told.take().into_iter();
            told.map(|message| match message {
                CoreMsg::SoundCloudSignInToken { id, token } => {
                    format!("{id} token {}", token.expose())
                }
                CoreMsg::SoundCloudSignInClosed { id, failed } => {
                    format!("{id} closed failed={failed}")
                }
                CoreMsg::SoundCloudSignInCleared => "cleared".to_owned(),
                other => panic!("{other:?}"),
            })
            .collect()
        }

        /// No window, no wake-up, and it closed `times` times.
        fn is_over(&self, times: usize) {
            assert!(!self.sign_in.is_open());
            assert_eq!(self.sign_in.next_ms(), None);
            assert_eq!(self.site.closed.get(), times);
        }
    }

    #[test]
    fn without_a_sign_in_nothing_opens_and_the_loop_sleeps() {
        let mut run = Run::new();
        run.turn(&Event::NewEvents(StartCause::Poll));
        run.command(SignInWindowCommand::Raise);
        run.page(PageSays::Strayed);
        run.page(PageSays::Lost);
        run.page(PageSays::PopupClosed(1));
        run.window(Some(Which::Main), WindowEvent::CloseRequested);
        run.turn(&Event::LoopDestroyed);
        assert_eq!(run.site.opened.get(), 0);
        assert!(run.told().is_empty());
        run.is_over(0);
    }

    #[test]
    fn a_new_session_goes_to_the_add_on_and_the_window_is_gone() {
        let mut run = Run::new();
        run.command(SignInWindowCommand::Open(ADDON.into()));
        run.wait(SETTLE_MS - 1);
        assert!(run.asked().is_empty(), "the page settles first");
        run.wait(1);
        run.wait(BEAT_MS);
        assert_eq!(run.asked(), ["session", "session"]);
        assert!(run.told().is_empty());
        run.cookie(Some("new-session"));
        run.wait(BEAT_MS);
        assert_eq!(run.told(), ["soundcloud-web token new-session"]);
        run.is_over(1);
        // The log is a file that people send around.
        let log = fs::read_to_string(DiagLog::new(&run.dir.0).path()).unwrap_or_default();
        assert!(!log.contains("new-session"));
    }

    #[test]
    fn a_session_that_was_there_before_is_no_sign_in() {
        let next = |baseline: &mut Baseline, now: Option<&str>| match baseline
            .next(now.map(str::to_owned))
        {
            SignInPoll::Waiting => None,
            SignInPoll::SignedIn(token) => Some(token.expose().to_owned()),
        };
        let mut signed_out = Baseline::default();
        for _ in 0..3 {
            assert_eq!(next(&mut signed_out, None), None);
        }
        assert_eq!(next(&mut signed_out, Some("new")).as_deref(), Some("new"));

        let mut left_over = Baseline::default();
        for now in [Some("old"), Some("old"), None, Some("old")] {
            assert_eq!(next(&mut left_over, now), None);
        }
        assert_eq!(next(&mut left_over, Some("new")).as_deref(), Some("new"));
    }

    /// The page can have a cookie of that name before anybody signs in.
    #[test]
    fn a_session_from_before_the_sign_in_is_not_handed_over() {
        let mut run = Run::new();
        run.cookie(Some("from-before"));
        run.command(SignInWindowCommand::Open(ADDON.into()));
        run.wait(SETTLE_MS + 3 * BEAT_MS);
        assert!(run.told().is_empty());
        run.cookie(Some("new-session"));
        run.wait(BEAT_MS);
        assert_eq!(run.told(), ["soundcloud-web token new-session"]);
    }

    #[test]
    fn a_closed_window_is_a_cancel_and_an_event_of_another_window_is_not() {
        for event in [WindowEvent::CloseRequested, WindowEvent::Destroyed] {
            let mut run = Run::waiting();
            run.window(None, event.clone());
            run.window(Some(Which::Main), WindowEvent::Focused(false));
            assert!(run.sign_in.is_open());
            run.window(Some(Which::Main), event);
            assert_eq!(run.told(), ["soundcloud-web closed failed=false"]);
            run.is_over(1);
        }
    }

    #[test]
    fn the_core_closes_the_window_and_hears_that_it_is_gone_also_when_it_was_before() {
        let mut run = Run::waiting();
        run.command(SignInWindowCommand::Close);
        assert_eq!(run.told(), ["cleared"]);
        run.is_over(1);
        run.command(SignInWindowCommand::Close);
        assert_eq!(run.told(), ["cleared"]);
        run.is_over(1);
        run.command(SignInWindowCommand::Open(ADDON.into()));
        assert_eq!(run.site.opened.get(), 2);
    }

    #[test]
    fn a_window_that_cannot_open_ends_the_sign_in_and_the_log_says_so() {
        let mut run = Run::new();
        run.works = false;
        run.command(SignInWindowCommand::Open(ADDON.into()));
        assert_eq!(run.told(), ["soundcloud-web closed failed=true"]);
        run.is_over(0);
        let log = fs::read_to_string(DiagLog::new(&run.dir.0).path()).unwrap();
        assert!(log.contains(" soundcloud sign-in window unavailable reason=window: none\n"));
    }

    #[test]
    fn the_window_comes_to_the_front_when_banana_asks_for_it() {
        let mut run = Run::waiting();
        run.command(SignInWindowCommand::Raise);
        assert_eq!(run.asked(), ["focus"]);
        assert!(run.told().is_empty());
    }

    #[test]
    fn another_site_in_the_window_ends_the_sign_in_the_first_time() {
        let mut run = Run::waiting();
        // With a popup open too, which goes with the window.
        run.site.popup.set(Some(1));
        run.page(PageSays::PopupOpened);
        run.page(PageSays::Strayed);
        assert!(run.asked().is_empty(), "nothing loads in its place");
        assert_eq!(run.told(), ["soundcloud-web closed failed=true"]);
        run.is_over(1);
        let log = fs::read_to_string(DiagLog::new(&run.dir.0).path()).unwrap();
        assert!(log.contains(" soundcloud sign-in left soundcloud\n"));
        // A session that the page got on its way out is nobody's.
        run.cookie(Some("new-session"));
        run.answer();
        assert!(run.told().is_empty());
    }

    /// Only the window's own page says that it strayed. A frame is not asked where it is, and the popup shows other sites.
    #[test]
    fn a_popup_or_a_frame_of_another_site_does_not_end_the_sign_in() {
        for url in [
            "https://accounts.google.com/o/oauth2/v2/auth?client_id=x",
            "https://appleid.apple.com/auth/authorize",
            "https://www.facebook.com/dialog/oauth",
            "https://example.com/captcha/",
        ] {
            assert!(may_go(url) && strayed(url), "{url}");
        }
        let code = include_str!("mac_soundcloud_signin.rs");
        let code = code.split("#[cfg(test)]").next().unwrap();
        let (before, main) = code.split_once("pub struct SignInView {").unwrap();
        assert!(!before.contains("stray(") && !before.contains("PageSays::Strayed)"));
        // WebKit tells of a load only for the page itself, and asks about an address for its frames too.
        let (_, load) = main.split_once(".with_on_page_load_handler(").unwrap();
        let (load, _) = load.split_once("})").unwrap();
        assert!(load.contains("if matches!(event, PageLoadEvent::Started) && strayed(&url) {"));
        assert!(load.contains("stray(PageSays::Strayed);"));
        assert_eq!(main.matches("stray(PageSays::Strayed)").count(), 1);
    }

    /// Google, Apple and Facebook close their window by themselves at the end.
    #[test]
    fn a_popup_that_closed_itself_goes_soon_and_the_sign_in_goes_on() {
        let mut run = Run::waiting();
        run.site.popup.set(Some(1));
        run.page(PageSays::PopupOpened);
        run.wait(POPUP_BEAT_MS);
        assert_eq!(run.asked(), ["ask popup"]);
        // It is asked often, and the cookie is read no more often for that.
        run.wait(BEAT_MS);
        let asked = run.asked();
        assert_eq!(asked.iter().filter(|what| **what == "session").count(), 1);
        assert!(asked.len() > 10, "{asked:?}");
        run.page(PageSays::PopupClosed(1));
        assert_eq!(run.asked(), ["close popup"]);
        assert!(run.told().is_empty() && run.sign_in.is_open());
        run.wait(BEAT_MS);
        assert_eq!(run.asked(), ["session"]);

        // A late answer of that one says nothing about the next, which the listener closes. That cancels nothing.
        run.site.popup.set(Some(2));
        run.page(PageSays::PopupClosed(1));
        assert!(run.asked().is_empty());
        run.window(Some(Which::Popup), WindowEvent::CloseRequested);
        assert_eq!(run.asked(), ["close popup"]);
        assert!(run.told().is_empty() && run.sign_in.is_open());
        assert_eq!(run.site.closed.get(), 0);
    }

    #[test]
    fn a_popup_in_the_first_seconds_does_not_hurry_the_first_look_at_the_cookie() {
        let mut run = Run::new();
        run.command(SignInWindowCommand::Open(ADDON.into()));
        run.site.popup.set(Some(1));
        run.page(PageSays::PopupOpened);
        run.wait(SETTLE_MS - 1);
        assert!(run.asked().iter().all(|what| *what == "ask popup"));
        run.wait(1);
        assert!(run.asked().contains(&"session"));
    }

    #[test]
    fn a_page_that_does_not_answer_is_asked_again() {
        let mut run = Run::new();
        run.answers = false;
        run.command(SignInWindowCommand::Open(ADDON.into()));
        run.wait(SETTLE_MS + 2 * BEAT_MS);
        assert_eq!(run.asked(), ["session"; 3]);
        // The first answer is still the one from before the sign-in.
        run.cookie(Some("from-before"));
        run.answer();
        assert!(run.told().is_empty());
        run.cookie(Some("new-session"));
        run.answer();
        assert_eq!(run.told(), ["soundcloud-web token new-session"]);
    }

    #[test]
    fn a_page_whose_process_ended_ends_the_sign_in() {
        let mut run = Run::waiting();
        run.page(PageSays::Lost);
        assert_eq!(run.told(), ["soundcloud-web closed failed=true"]);
        run.is_over(1);
    }

    #[test]
    fn what_a_closed_window_still_says_does_nothing_to_the_next() {
        let mut run = Run::waiting();
        let old = run.site.number.get();
        run.command(SignInWindowCommand::Close);
        run.command(SignInWindowCommand::Open(ADDON.into()));
        run.wait(SETTLE_MS);
        run.site.popup.set(Some(1));
        run.told();
        run.asked();
        for says in [
            PageSays::Session(Some(SessionToken::new("old-session"))),
            PageSays::Strayed,
            PageSays::Lost,
            PageSays::PopupClosed(1),
        ] {
            run.hear(SignInEvent::Page(old, says));
        }
        assert!(run.told().is_empty() && run.asked().is_empty());
        assert!(run.sign_in.is_open());
    }

    #[test]
    fn an_event_with_a_session_does_not_show_it() {
        let says = PageSays::Session(Some(SessionToken::new("new-session")));
        let event = UserEvent::SoundCloudSignIn(SignInEvent::Page(1, says));
        assert!(!format!("{event:?}").contains("new-session"));
    }

    #[test]
    fn the_window_is_gone_when_banana_ends() {
        let mut run = Run::waiting();
        run.turn(&Event::LoopDestroyed);
        assert!(run.told().is_empty(), "the core ends by itself");
        run.is_over(1);
    }

    #[test]
    fn a_frame_may_show_a_check_of_another_site_and_the_window_itself_only_soundcloud() {
        for url in [
            SIGN_IN_URL,
            "about:blank",
            "https://secure.soundcloud.com/web-auth?client_id=x",
        ] {
            assert!(may_go(url) && !strayed(url), "{url}");
        }
        for url in ["https://example.com/captcha/", "about:srcdoc"] {
            assert!(may_go(url) && strayed(url), "{url}");
        }
        for url in [
            "http://soundcloud.com/signin",
            "https://user@soundcloud.com/",
            "https://soundcloud.com:8443/",
            "file:///System/Applications/Calculator.app",
            "javascript:void(0)",
            "banana://localhost/",
        ] {
            assert!(!may_go(url) && strayed(url), "{url}");
        }
        assert!(!strayed(""), "before the first page");
    }

    #[test]
    fn the_session_is_in_a_file_that_only_its_owner_opens_until_it_is_forgotten() {
        let dir = Scratch::new();
        let path = dir.0.join("Banana.Addon.soundcloud-web.Session");
        let mut sessions = SessionFile::new(&dir.0);
        assert!(sessions.read().unwrap().is_none());
        sessions.forget().unwrap();

        // The longest one that an add-on takes.
        for token in [
            "first".to_owned(),
            "x".repeat(banana_addon::MAX_ACCOUNT_TOKEN_BYTES),
        ] {
            sessions.save(&AccountToken::new(token.as_str())).unwrap();
            let mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
            // As after Banana was opened again.
            let read = SessionFile::new(&dir.0).read().unwrap().unwrap();
            assert_eq!(read.expose(), token);
        }
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);

        // Somebody else could have read it or put it there.
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(sessions.read().is_err());
        sessions.forget().unwrap();
        assert!(!path.exists());
        assert!(sessions.read().unwrap().is_none());

        // What is left of one that could only be emptied.
        sessions.save(&AccountToken::new("")).unwrap();
        assert!(sessions.read().unwrap().is_none());
    }

    /// Disconnect and Uninstall go on only when `forget` says that nothing is left to sign in with.
    #[test]
    fn a_session_that_cannot_be_deleted_is_emptied_and_one_that_stays_is_an_error() {
        let dir = Scratch::new();
        let path = dir.0.join("Banana.Addon.soundcloud-web.Session");
        let mut sessions = SessionFile::new(&dir.0);
        let allow = |path: &Path, mode| {
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        };
        sessions.save(&AccountToken::new("kept")).unwrap();
        // Nothing in the folder can be deleted, and the file cannot be changed either.
        allow(&dir.0, 0o500);
        allow(&path, 0o400);
        assert!(sessions.forget().is_err());
        assert_eq!(sessions.read().unwrap().unwrap().expose(), "kept");

        allow(&path, 0o600);
        sessions.forget().unwrap();
        assert_eq!(fs::metadata(&path).unwrap().len(), 0);
        assert!(sessions.read().unwrap().is_none());

        allow(&dir.0, 0o700);
        sessions.forget().unwrap();
        assert!(!path.exists());
    }

    /// Saves a session in a folder whose access list every file that is made in there takes over, and reads it again. Gives
    /// whether the session's file has the list too.
    fn saves_with_list(temp: &Path, rename: fn(&Path, &Path) -> io::Result<()>) -> bool {
        let dir = Scratch::new();
        let has_list = |path: &Path| {
            let _guard = banana_win32::spawn_guard();
            let shown = Command::new("/bin/ls").arg("-lde").arg(path).output();
            let shown = String::from_utf8(shown.unwrap().stdout).unwrap();
            assert!(!shown.is_empty(), "nothing at {path:?}");
            shown.lines().count() > 1
        };
        let listed = {
            let _guard = banana_win32::spawn_guard();
            let rule = "everyone allow list,search,read,file_inherit";
            let chmod = Command::new("/bin/chmod")
                .args(["+a", rule])
                .arg(&dir.0)
                .status();
            chmod.unwrap().success()
        };
        assert!(listed && has_list(&dir.0));
        let mut sessions = SessionFile::with_temp(&dir.0, temp.to_owned());
        sessions.rename = rename;
        let path = dir.0.join(SESSION_TARGET);
        // The second one takes the place of the first.
        let lists = ["first", "second"].map(|token| {
            sessions.save(&AccountToken::new(token)).unwrap();
            assert_eq!(sessions.read().unwrap().unwrap().expose(), token);
            let mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
            has_list(&path)
        });
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
        assert_eq!(lists[0], lists[1]);
        lists[0]
    }

    /// A folder for temporary files as macOS makes it.
    fn temp_folder() -> Scratch {
        let temp = Scratch::new();
        fs::set_permissions(&temp.0, fs::Permissions::from_mode(0o700)).unwrap();
        temp
    }

    fn is_empty(temp: &Scratch) -> bool {
        fs::read_dir(&temp.0).unwrap().next().is_none()
    }

    #[test]
    fn a_session_does_not_take_over_the_access_list_of_bananas_folder() {
        let temp = temp_folder();
        let list = saves_with_list(&temp.0, |made, part| {
            assert_eq!(fs::metadata(made).unwrap().len(), 0, "it is moved empty");
            fs::rename(made, part)
        });
        assert!(!list, "others can read the session");
        assert!(is_empty(&temp));
    }

    /// As with a home folder on another disk. The sign-in counts all the same.
    #[test]
    fn a_session_whose_file_cannot_be_moved_is_kept_in_one_that_was_made_in_the_folder() {
        let temp = temp_folder();
        let list = saves_with_list(&temp.0, |made, _| {
            assert_eq!(fs::metadata(made).unwrap().len(), 0);
            Err(io::ErrorKind::CrossesDevices.into())
        });
        assert!(list, "made in the folder itself");
        assert!(is_empty(&temp));

        // Others can put something in this one, so nothing is made in there.
        fs::set_permissions(&temp.0, fs::Permissions::from_mode(0o777)).unwrap();
        assert!(saves_with_list(&temp.0, |made, _| panic!(
            "{made:?} was made"
        )));
        assert!(is_empty(&temp));
    }

    #[test]
    fn an_empty_file_that_a_banana_left_before_it_moved_it_goes_at_the_next_start() {
        let (dir, temp) = (Scratch::new(), temp_folder());
        let mut ends = SessionFile::with_temp(&dir.0, temp.0.clone());
        ends.rename = |_, _| panic!("Banana ends here");
        let ended = std::panic::catch_unwind(move || ends.save(&AccountToken::new("session")));
        assert!(ended.is_err());
        let left: Vec<_> = fs::read_dir(&temp.0).unwrap().collect();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].as_ref().unwrap().metadata().unwrap().len(), 0);

        fs::write(temp.0.join("another"), "").unwrap();
        SessionFile::with_temp(&dir.0, temp.0.clone());
        let left = fs::read_dir(&temp.0).unwrap();
        let left: Vec<_> = left.map(|file| file.unwrap().file_name()).collect();
        assert_eq!(left, ["another"]);
    }

    /// What the popup's window was told, in order.
    #[derive(Default)]
    struct FakeWindow(RefCell<Vec<String>>);

    impl PopupWindow for FakeWindow {
        fn name(&self, title: &str) {
            self.0.borrow_mut().push(title.to_owned());
        }

        fn resize(&self, size: LogicalSize<f64>) {
            let size = format!("{} x {}", size.width, size.height);
            self.0.borrow_mut().push(size);
        }
    }

    fn popup() -> Popup<FakeWindow, ()> {
        Popup {
            window: Some(FakeWindow::default()),
            page: None,
            number: 0,
        }
    }

    #[test]
    fn the_popups_title_follows_the_site_that_it_shows() {
        let popup = popup();
        for url in [
            "https://accounts.google.com/o/oauth2/v2/auth?client_id=x",
            "https://example.test/?https://accounts.google.com/",
            "about:blank",
        ] {
            popup.shows(url);
        }
        assert_eq!(
            popup.window.unwrap().0.take(),
            [
                "accounts.google.com - Sign in - Banana",
                "example.test - Sign in - Banana",
                "Sign in - Banana"
            ]
        );
    }

    #[test]
    fn a_second_popup_is_refused_until_the_first_is_gone() {
        let mut popup = popup();
        let asked = |width, height| Some(LogicalSize::new(width, height));
        assert_eq!(
            popup.next(asked(600.0, 700.0)).map(|(number, _)| number),
            Some(1)
        );
        popup.page = Some(());
        assert!(popup.next(asked(400.0, 400.0)).is_none());
        assert_eq!(popup.number, 1, "it is still the first one's");
        popup.page = None;
        assert_eq!(popup.next(None).map(|(number, _)| number), Some(2));
        // The size that was asked for or the usual one, and nothing of the one that was refused.
        assert_eq!(
            popup.window.take().unwrap().0.take(),
            ["600 x 700", "500 x 680"]
        );
        assert!(popup.next(None).is_none(), "there is no window for it");
    }

    #[test]
    fn a_closed_windows_page_is_let_go_and_the_next_ones_is_not() {
        let page = Rc::new(());
        let mut kept = Kept(Some((2, Rc::clone(&page))));
        assert!(kept.get(1).is_none() && kept.let_go(1).is_none());
        assert!(kept.get(2).is_some());
        assert_eq!(Rc::strong_count(&page), 2);
        drop(kept.let_go(2));
        assert_eq!(Rc::strong_count(&page), 1, "nobody holds it any more");
        assert!(kept.get(2).is_none());
    }

    #[test]
    fn the_cookies_are_not_read_in_the_middle_of_a_read() {
        let reading = Cell::new(false);
        let inner = alone(&reading, || alone(&reading, || "second"));
        assert_eq!(inner, Some(None));
        assert_eq!(alone(&reading, || "next"), Some("next"));
    }

    /// No window can open in a unit test, so this reads the code for what nobody would miss at once.
    #[test]
    fn both_pages_are_private_and_ask_before_they_go_anywhere() {
        let code = include_str!("mac_soundcloud_signin.rs");
        let code = code.split("#[cfg(test)]").next().unwrap();
        let (popup, main) = code
            .split_once("fn open_popup(")
            .and_then(|(_, code)| code.split_once("pub struct SignInView {"))
            .unwrap();
        for page in [popup, main] {
            for words in [
                "WebViewBuilder::new()",
                ".with_devtools(false)",
                ".with_focused(takes_focus)\n",
                ".with_download_started_handler(|_, _| false)",
                ".with_permission_handler(|_| PermissionResponse::Deny)",
                ".with_navigation_handler(|url| may_go(&url))",
                ".with_on_web_content_process_terminate_handler(move || lost(",
            ] {
                assert!(page.contains(words), "{words}");
            }
        }
        assert!(
            popup.contains(".with_webview_configuration(features.opener.target_configuration)")
        );
        assert!(popup.contains(".with_new_window_req_handler(|_, _| NewWindowResponse::Deny)"));
        // The window goes by what the tests above look at.
        assert!(popup.contains("= popup.next(features.size) else {"));
        assert!(popup.contains("popup.shows(&url);"));
        assert!(code.contains("alone(&page.reading, || page.view.cookies_for_url(COOKIE_URL))?"));
        assert!(main.contains("PAGE.with_borrow_mut(|page| page.let_go(self.number));"));
        assert!(main.contains(".with_incognito(true)"));
        assert!(main.contains("matches!(event, PageLoadEvent::Started) && strayed(&url)"));
        assert!(main.contains("self.page.view.clear_all_browsing_data()"));
        // Only there, outside the events of the loop: see the top of the file.
        assert_eq!(code.matches(".cookies_for_url(").count(), 1);
        assert_eq!(code.matches("read_session(").count(), 2);
        let (_, ask) = main.split_once("fn ask_session(&self) {").unwrap();
        let ask = ask.split("\n    }\n").next().unwrap();
        let answer = ask.split_once(".evaluate_script_with_callback(");
        assert!(answer.is_some_and(|(_, answer)| answer.contains("read_session(number)")));
    }
}
