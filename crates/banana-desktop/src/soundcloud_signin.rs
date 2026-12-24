//! SoundCloud sign-in window for the official `soundcloud-web` add-on.
//!
//! A dedicated WebView2 window, separate from Banana's page and the SoundCloud widget, with its own profile folder
//! (`<app_data>/WebView2/soundcloud-signin`). It loads SoundCloud's own sign-in page so the user types their password
//! only into SoundCloud. This window has no Banana bridge or IPC. Top-level navigation is limited to HTTPS
//! `soundcloud.com` hosts, downloads are refused, and the native context menu and devtools stay off.
//!
//! After the user signs in, SoundCloud sets an `oauth_token` cookie on `soundcloud.com`. The window reads cookies from
//! its own profile with WebView2's cookie API (never from a browser the user uses), waits for `oauth_token` to change
//! from the signed-out value, and hands the token to the caller as a [`SessionToken`] whose `Debug` never shows it.
//! The caller saves it in Windows Credential Manager ([`save_session`], [`read_session`], [`delete_session`]) and then
//! closes the window with [`SignInWindow::close_and_clear_profile`], which clears the browsing data and deletes the
//! profile folder. Closing the window by hand is a cancel: drop it with [`SignInWindow::close_and_clear_profile`].
//!
//! Social sign-in buttons open popups. WebView2's own popup window (`NewWindowResponse::Allow`) stayed blank for Google
//! and Apple in the Part 1 probe, and it is outside this module's navigation, download and cleanup rules. So a popup
//! is hosted here instead: a second web view in the sign-in window's own WebView2 environment (same profile), built
//! in a small window this module owns and handed to WebView2 as the new window, so the page keeps its `opener` link.
//! One popup is open at a time; when it calls `window.close()`, or the user closes it, its window is put away and a
//! new one is ready for the next popup. Its top-level navigation is limited to HTTPS, its title shows the host of the
//! page in it, it cannot download or open further popups, and it goes with the sign-in window. Email sign-in needs no
//! popup and stays the supported path.
//! This module never touches, fills or bypasses captchas or bot checks; the person using the window solves those.

use crate::addons::SessionStore;
use crate::{app_icon, signin_window};
use banana_addon::AccountToken;
use std::cell::{Cell, RefCell};
use std::fmt;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};
use tao::dpi::LogicalSize;
use tao::event::WindowEvent;
use tao::event_loop::EventLoopWindowTarget;
use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{Window, WindowBuilder, WindowId};
use wry::cookie::Cookie;
use wry::{
    NewWindowFeatures, NewWindowResponse, WebContext, WebView, WebViewBuilder,
    WebViewBuilderExtWindows, WebViewExtWindows,
};
use zeroize::Zeroizing;

/// Folder name under `<app_data>/WebView2/` for the sign-in window's profile.
pub const PROFILE_DIR: &str = "soundcloud-signin";
/// SoundCloud's own sign-in page.
pub const SIGN_IN_URL: &str = "https://soundcloud.com/signin";
/// The cookie SoundCloud's web session uses for a signed-in account.
pub const SESSION_COOKIE: &str = "oauth_token";
/// Windows Credential Manager target. Scoped to the official SoundCloud add-on id, so no other add-on gets this secret.
pub const SESSION_TARGET: &str = "Banana.Addon.soundcloud-web.Session";
const SESSION_COMMENT: &str = "Banana SoundCloud add-on web session";
const COOKIE_URL: &str = "https://soundcloud.com/";
const WINDOW_TITLE: &str = "Sign in to SoundCloud - Banana";
/// Logical inner size. Wide enough for SoundCloud's header and sign-in card side by side, and tall enough for the
/// whole sign-in frame (it ends 836 px down) at 100% on a 1080p screen. A shorter work area shrinks it.
const WINDOW_SIZE: (f64, f64) = (1000.0, 860.0);
const WINDOW_MIN: (f64, f64) = (760.0, 600.0);
const POPUP_TITLE: &str = "Sign in - Banana";
/// The most characters of a host the popup's title shows. A longer one keeps its end, which says whose site it is.
const POPUP_HOST_CHARS: usize = 32;
/// The popup's size when the page asks for none, and the bounds of one it asks for.
const POPUP_SIZE: (f64, f64) = (500.0, 680.0);
const POPUP_MIN: f64 = 320.0;
const POPUP_MAX: f64 = 1000.0;
/// The page needs a moment to settle its anonymous cookies. The baseline is taken after this, and a sign-in is an
/// `oauth_token` cookie that appears or changes after the baseline.
const SETTLE: Duration = Duration::from_secs(3);

/// Browser arguments of the sign-in window's own WebView2 environment, shared by its popups: Banana's usual ones, but
/// with SmartScreen left on, because a popup can reach sites other than SoundCloud, plus no scrollbars.
/// SoundCloud's page sets `overflow-y: scroll` on its body, so a sized window still showed a grey bar; mouse wheel and
/// keyboard scrolling still work.
pub(crate) fn browser_arguments() -> String {
    format!(
        "--disable-features=msWebOOUI,msPdfOOUI,{} --hide-scrollbars",
        banana_os::CHROMIUM_DISABLE_MEDIA_FEATURES
    )
}

/// What a [`SignInWindow::poll`] found.
pub enum SignInPoll {
    /// Still waiting for the user to finish signing in.
    Waiting,
    /// SoundCloud set a new `oauth_token` cookie. The window is still open; save the token, then close the window.
    SignedIn(SessionToken),
}

impl fmt::Debug for SignInPoll {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Waiting => f.write_str("Waiting"),
            Self::SignedIn(token) => write!(f, "SignedIn({token:?})"),
        }
    }
}

/// A SoundCloud web session token. The value is zeroized when dropped and never shown by `Debug`.
pub struct SessionToken(Zeroizing<String>);

impl SessionToken {
    pub fn new(value: impl Into<String>) -> Self {
        Self(Zeroizing::new(value.into()))
    }

    /// The raw token for a caller that is about to write it to Credential Manager or a protocol frame.
    pub fn expose(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Debug for SessionToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SessionToken(<redacted>)")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignInError {
    Profile,
    Window,
    WebView,
}

impl fmt::Display for SignInError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Profile => "could not create the SoundCloud sign-in profile folder",
            Self::Window => "could not open the SoundCloud sign-in window",
            Self::WebView => "could not create the SoundCloud sign-in web view",
        })
    }
}

impl std::error::Error for SignInError {}

/// Top-level navigation policy: only `about:blank` and HTTPS hosts under `soundcloud.com` (including `secure.` for the
/// embedded sign-in form). No other scheme, host, port or user name.
pub fn allowed_navigation(url: &str) -> bool {
    if url == "about:blank" {
        return true;
    }
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') || authority.contains(':') {
        return false;
    }
    let host = authority.to_ascii_lowercase();
    host == "soundcloud.com" || host.ends_with(".soundcloud.com")
}

/// Top-level navigation policy of a social sign-in popup: `about:blank` or any HTTPS page with a host and no user name
/// or port, because Google, Apple and Facebook each send it through their own hosts before it returns to SoundCloud.
pub fn allowed_popup_navigation(url: &str) -> bool {
    if url == "about:blank" {
        return true;
    }
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    !authority.is_empty()
        && !authority.contains('@')
        && !authority.contains(':')
        && authority
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
}

/// The popup window's title while it shows `url`: the host first, so the user can check whose page asks for a password.
/// Only the plain title for `about:blank` and anything [`allowed_popup_navigation`] refuses.
fn popup_title(url: &str) -> String {
    let host = url
        .strip_prefix("https://")
        .filter(|_| allowed_popup_navigation(url))
        .and_then(|rest| rest.split(['/', '?', '#']).next());
    let Some(host) = host else {
        return POPUP_TITLE.to_owned();
    };
    let host = host.to_ascii_lowercase();
    // The check above leaves only ASCII in the host, so any byte is a character boundary.
    match host.len().checked_sub(POPUP_HOST_CHARS) {
        Some(cut) if cut > 0 => format!("\u{2026}{} - {POPUP_TITLE}", &host[cut..]),
        _ => format!("{host} - {POPUP_TITLE}"),
    }
}

/// The popup's size: the page's own request kept within bounds, or the default.
fn popup_size(requested: Option<LogicalSize<f64>>) -> LogicalSize<f64> {
    let (width, height) = requested
        .map(|size| (size.width, size.height))
        .filter(|(w, h)| w.is_finite() && h.is_finite())
        .unwrap_or(POPUP_SIZE);
    LogicalSize::new(
        width.clamp(POPUP_MIN, POPUP_MAX),
        height.clamp(POPUP_MIN, POPUP_MAX),
    )
}

/// The profile folder for the sign-in window.
pub fn profile_dir(app_data: &Path) -> PathBuf {
    app_data.join("WebView2").join(PROFILE_DIR)
}

/// The `oauth_token` cookie for SoundCloud, if one is set.
pub fn session_cookie(cookies: &[Cookie<'static>]) -> Option<String> {
    cookies
        .iter()
        .find(|cookie| {
            cookie.name() == SESSION_COOKIE
                && !cookie.value().is_empty()
                && cookie.domain().is_none_or(|domain| {
                    domain
                        .trim_start_matches('.')
                        .eq_ignore_ascii_case("soundcloud.com")
                })
        })
        .map(|cookie| cookie.value().to_owned())
}

/// What a window event meant for the sign-in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowOutcome {
    /// Not one of this sign-in's windows.
    NotOurs,
    /// Handled here (a popup closed or was resized); the sign-in goes on.
    Handled,
    /// The user closed the sign-in window: a cancel. Close it with [`SignInWindow::close_and_clear_profile`].
    Cancelled,
}

/// The window a social sign-in popup is shown in, and the web view in it while a popup is open.
/// The Spotify sign-in window hosts its provider popups with this too.
#[derive(Default)]
pub(crate) struct Popup {
    window: Option<Window>,
    webview: Option<WebView>,
    /// Set by the popup page's `window.close()`; the web view is dropped on the next poll, outside its own handler.
    closed: bool,
}

impl Popup {
    /// Puts the open popup away: its web view goes, which tells the page the popup closed, and its window hides.
    fn put_away(&mut self) {
        self.closed = false;
        self.webview = None;
        if let Some(window) = &self.window {
            window.set_visible(false);
            window.set_title(POPUP_TITLE);
        }
    }
}

impl Popup {
    /// A popup host with its hidden window ready, owned by `owner`.
    pub(crate) fn host<T>(target: &EventLoopWindowTarget<T>, owner: &Window) -> Rc<RefCell<Self>> {
        Rc::new(RefCell::new(Self {
            window: popup_window(target, owner),
            ..Self::default()
        }))
    }

    /// Whether `id` is the popup's window.
    pub(crate) fn owns(&self, id: WindowId) -> bool {
        self.window.as_ref().is_some_and(|window| window.id() == id)
    }

    /// An event of the popup's window. Closing it puts the popup away; a destroyed window is replaced by a new hidden
    /// one, so the next social button still works.
    pub(crate) fn window_event<T>(
        &mut self,
        target: &EventLoopWindowTarget<T>,
        owner: &Window,
        event: &WindowEvent<'_>,
    ) {
        match event {
            WindowEvent::CloseRequested => self.put_away(),
            WindowEvent::Destroyed => {
                self.webview = None;
                self.closed = false;
                self.window = popup_window(target, owner);
            }
            _ => {}
        }
    }

    /// Puts away a popup that closed itself. Called on the event loop's beat, outside the popup's own handler.
    pub(crate) fn tidy(&mut self) {
        if self.closed {
            self.put_away();
        }
    }

    /// Drops the popup's web view and window, before the web view that shares its profile.
    pub(crate) fn discard(&mut self) {
        self.webview = None;
        self.window = None;
    }
}

/// The open sign-in window. Keep it on the event loop thread, pass it the window events of [`Self::owns`], poll it
/// while it is open, and close it with [`SignInWindow::close_and_clear_profile`] when the user closes it or the poll
/// reports a sign-in.
pub struct SignInWindow {
    webview: WebView,
    _context: WebContext,
    popup: Rc<RefCell<Popup>>,
    window: Window,
    profile: PathBuf,
    opened_at: Instant,
    recorded: Cell<bool>,
    baseline: RefCell<Option<String>>,
}

impl fmt::Debug for SignInWindow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SignInWindow").finish_non_exhaustive()
    }
}

/// The hidden window a popup will be shown in, owned by the sign-in window so it stays above it and off the taskbar.
fn popup_window<T>(target: &EventLoopWindowTarget<T>, owner: &Window) -> Option<Window> {
    let window = WindowBuilder::new()
        .with_title(POPUP_TITLE)
        .with_inner_size(LogicalSize::new(POPUP_SIZE.0, POPUP_SIZE.1))
        .with_visible(false)
        .with_owner_window(owner.hwnd())
        .build(target)
        .ok()?;
    app_icon::apply(
        &window,
        window.scale_factor(),
        banana_win32::window_chrome::Frame::Dark,
    );
    Some(window)
}

/// Hosts a popup the sign-in page asked for in the popup window, as a web view of the opener's own environment.
/// Refused while another popup is open, or when its web view cannot be made.
pub(crate) fn open_popup(
    host: &Rc<RefCell<Popup>>,
    features: NewWindowFeatures,
) -> NewWindowResponse {
    let Ok(mut popup) = host.try_borrow_mut() else {
        return NewWindowResponse::Deny;
    };
    // One that closed itself and waits for the next beat is no longer in the way: the new web view replaces it.
    if popup.webview.is_some() && !popup.closed {
        return NewWindowResponse::Deny;
    }
    let Some(window) = popup.window.as_ref() else {
        return NewWindowResponse::Deny;
    };
    let size = popup_size(features.size);
    signin_window::fit_to_work_area(window, (size.width, size.height));
    window.set_title(POPUP_TITLE);
    // Weak links, so the handlers inside the web view do not keep the popup alive.
    let titled: Weak<RefCell<Popup>> = Rc::downgrade(host);
    let built = WebViewBuilder::new()
        .with_environment(features.opener.environment)
        .with_incognito(false)
        .with_devtools(false)
        .with_default_context_menus(false)
        .with_download_started_handler(|_, _| false)
        .with_navigation_handler(|url| allowed_popup_navigation(&url))
        // Sent once a page has replaced the one before it, so the title never names a site that is not showing yet.
        .with_on_page_load_handler(move |_, url| {
            if let Some(host) = titled.upgrade()
                && let Ok(popup) = host.try_borrow()
                && let Some(window) = &popup.window
            {
                window.set_title(&popup_title(&url));
            }
        })
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .build(window);
    let Ok(webview) = built else {
        return NewWindowResponse::Deny;
    };
    let core = webview.webview();
    // `window.close()` in the popup: wry removes the web view's own container, and this marks the popup for the next
    // poll to put away.
    let weak: Weak<RefCell<Popup>> = Rc::downgrade(host);
    let _ = banana_win32::webview_failure::on_window_close_requested(&core, move || {
        if let Some(host) = weak.upgrade()
            && let Ok(mut popup) = host.try_borrow_mut()
        {
            popup.closed = true;
            if let Some(window) = &popup.window {
                window.set_visible(false);
            }
        }
    });
    window.set_visible(true);
    window.set_focus();
    popup.closed = false;
    popup.webview = Some(webview);
    NewWindowResponse::Create { webview: core }
}

impl SignInWindow {
    /// Opens the window with its own profile folder under `app_data` and loads [`SIGN_IN_URL`]. A profile left by a
    /// crash is deleted first, so every attempt starts signed out. When it cannot be deleted the window does not open:
    /// a profile that is still signed in would make the old session the baseline, and could hand over a session the
    /// user never signed in with in this attempt.
    pub fn open<T>(
        target: &EventLoopWindowTarget<T>,
        app_data: &Path,
    ) -> Result<Self, SignInError> {
        let profile = profile_dir(app_data);
        remove_profile_dir(&profile).map_err(|_| SignInError::Profile)?;
        std::fs::create_dir_all(&profile).map_err(|_| SignInError::Profile)?;
        let window = WindowBuilder::new()
            .with_title(WINDOW_TITLE)
            .with_inner_size(LogicalSize::new(WINDOW_SIZE.0, WINDOW_SIZE.1))
            .with_min_inner_size(LogicalSize::new(WINDOW_MIN.0, WINDOW_MIN.1))
            .build(target)
            .map_err(|_| SignInError::Window)?;
        app_icon::apply(
            &window,
            window.scale_factor(),
            banana_win32::window_chrome::Frame::Dark,
        );
        signin_window::fit_to_work_area(&window, WINDOW_SIZE);
        let popup = Popup::host(target, &window);
        let mut context = WebContext::new(Some(profile.clone()));
        let opened_at = Instant::now();
        let host = Rc::clone(&popup);
        let webview = WebViewBuilder::new_with_web_context(&mut context)
            .with_additional_browser_args(browser_arguments())
            .with_incognito(false)
            .with_devtools(false)
            .with_default_context_menus(false)
            .with_download_started_handler(|_, _| false)
            .with_navigation_handler(|url| allowed_navigation(&url))
            .with_new_window_req_handler(move |_url, features| open_popup(&host, features))
            .with_url(SIGN_IN_URL)
            .build(&window)
            .map_err(|_| SignInError::WebView)?;
        Ok(Self {
            webview,
            _context: context,
            popup,
            window,
            profile,
            opened_at,
            recorded: Cell::new(false),
            baseline: RefCell::new(None),
        })
    }

    /// The sign-in window's id.
    pub fn window_id(&self) -> WindowId {
        self.window.id()
    }

    /// Whether `id` is the sign-in window or its popup window.
    pub fn owns(&self, id: WindowId) -> bool {
        id == self.window.id()
            || self
                .popup
                .try_borrow()
                .is_ok_and(|popup| popup.window.as_ref().is_some_and(|w| w.id() == id))
    }

    /// Brings the sign-in window to the front, for Settings' request to see it again.
    pub fn focus(&self) {
        self.window.set_minimized(false);
        self.window.set_focus();
    }

    /// A window event for one of [`Self::owns`]'s windows. Closing the popup puts it away; a popup window that was
    /// destroyed is replaced by a new hidden one, so the next social button still works.
    pub fn window_event<T>(
        &mut self,
        target: &EventLoopWindowTarget<T>,
        id: WindowId,
        event: &WindowEvent<'_>,
    ) -> WindowOutcome {
        if id == self.window.id() {
            return match event {
                WindowEvent::CloseRequested | WindowEvent::Destroyed => WindowOutcome::Cancelled,
                _ => WindowOutcome::Handled,
            };
        }
        if !self.owns(id) {
            return WindowOutcome::NotOurs;
        }
        let Ok(mut popup) = self.popup.try_borrow_mut() else {
            return WindowOutcome::Handled;
        };
        popup.window_event(target, &self.window, event);
        WindowOutcome::Handled
    }

    fn current_token(&self) -> Option<String> {
        self.webview
            .cookies_for_url(COOKIE_URL)
            .ok()
            .and_then(|cookies| session_cookie(&cookies))
    }

    /// Reads the session cookie from this window's profile. The first call after [`SETTLE`] records the signed-out
    /// value; a later `oauth_token` that appears or differs from it is a sign-in.
    pub fn poll(&self) -> SignInPoll {
        // A popup that closed itself since the last poll is put away here, outside its own event handler.
        if let Ok(mut popup) = self.popup.try_borrow_mut() {
            popup.tidy();
        }
        if self.opened_at.elapsed() < SETTLE {
            return SignInPoll::Waiting;
        }
        let current = self.current_token();
        if !self.recorded.replace(true) {
            *self.baseline.borrow_mut() = current;
            return SignInPoll::Waiting;
        }
        match current {
            Some(token) if self.baseline.borrow().as_deref() != Some(token.as_str()) => {
                SignInPoll::SignedIn(SessionToken::new(token))
            }
            _ => SignInPoll::Waiting,
        }
    }

    /// Clears the web view's browsing data, closes the window and deletes its profile folder.
    pub fn close_and_clear_profile(self) -> io::Result<()> {
        let Self {
            webview,
            _context: context,
            popup,
            window,
            profile,
            ..
        } = self;
        let cleared = webview.clear_all_browsing_data();
        // The popup's web view shares the profile, so it goes first; then the page, its handlers, and the windows.
        if let Ok(mut popup) = popup.try_borrow_mut() {
            popup.discard();
        }
        drop(webview);
        drop(popup);
        drop(context);
        drop(window);
        remove_profile_dir(&profile)?;
        cleared.map_err(io::Error::other)
    }
}

/// Deletes the sign-in profile folder, retrying briefly because WebView2 child processes can hold files for a moment.
/// Used after [`SignInWindow::close_and_clear_profile`] and by sign-out and uninstall.
pub fn remove_profile_dir(profile: &Path) -> io::Result<()> {
    if !profile.exists() {
        return Ok(());
    }
    let mut last = Ok(());
    for _ in 0..20 {
        match std::fs::remove_dir_all(profile) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => last = Err(error),
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    last
}

/// Deletes the sign-in profile folder under `app_data`.
pub fn clear_profile_dir(app_data: &Path) -> io::Result<()> {
    remove_profile_dir(&profile_dir(app_data))
}

/// Deletes at start-up a profile that a crash or a failed cleanup left, unless a web view is using it
/// ([`signin_window::remove_leftover_profile`]).
pub fn clear_leftover_at_start(app_data: &Path) -> io::Result<()> {
    signin_window::remove_leftover_profile(&profile_dir(app_data))
}

/// Saves the SoundCloud session in Windows Credential Manager under `target`, which is [`SESSION_TARGET`] outside test
/// runs.
pub fn save_session(target: &str, token: &SessionToken) -> io::Result<()> {
    banana_win32::write_generic_credential(target, SESSION_COMMENT, token.expose().as_bytes())
}

/// Reads the saved SoundCloud session, if one is stored.
pub fn read_session(target: &str) -> io::Result<Option<SessionToken>> {
    let Some(bytes) = banana_win32::read_generic_credential(target)? else {
        return Ok(None);
    };
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "saved session is not UTF-8"))?;
    let token = text.trim();
    if token.is_empty() {
        return Ok(None);
    }
    Ok(Some(SessionToken::new(token.to_owned())))
}

/// Deletes the saved SoundCloud session. Returns whether one was stored.
pub fn delete_session(target: &str) -> io::Result<bool> {
    banana_win32::delete_generic_credential(target)
}

/// Disconnect and Uninstall cleanup: deletes the saved session and removes the sign-in profile folder under
/// `app_data`. Returns whether a saved session was removed. The credential is deleted first, so a profile folder that
/// stays behind for a moment cannot leave a usable token in Credential Manager.
pub fn forget_session(target: &str, app_data: &Path) -> io::Result<bool> {
    let removed = delete_session(target)?;
    clear_profile_dir(app_data)?;
    Ok(removed)
}

/// The add-on supervisor's [`SessionStore`] on Windows: Credential Manager under [`SESSION_TARGET`] (plus a test run's
/// suffix), and the sign-in profile under `app_data`.
#[derive(Debug)]
pub struct CredentialSessions {
    app_data: PathBuf,
    target: String,
}

impl CredentialSessions {
    /// `name_suffix` is [`crate::config::test_suffix`].
    pub fn new(app_data: &Path, name_suffix: &str) -> Self {
        Self {
            app_data: app_data.to_owned(),
            target: format!("{SESSION_TARGET}{name_suffix}"),
        }
    }
}

impl SessionStore for CredentialSessions {
    fn save(&mut self, token: &AccountToken) -> io::Result<()> {
        save_session(&self.target, &SessionToken::new(token.expose()))
    }

    fn read(&mut self) -> io::Result<Option<AccountToken>> {
        Ok(read_session(&self.target)?.map(|token| AccountToken::new(token.expose())))
    }

    fn forget(&mut self) -> io::Result<()> {
        forget_session(&self.target, &self.app_data).map(|_| ())
    }
}

/// True when `path` is inside `app_data` and names the sign-in profile folder, so cleanup cannot wander.
pub fn is_profile_path(app_data: &Path, path: &Path) -> bool {
    path.strip_prefix(app_data).is_ok_and(|inside| {
        let parts: Vec<Component<'_>> = inside.components().collect();
        parts.len() == 2
            && parts[0] == Component::Normal(std::ffi::OsStr::new("WebView2"))
            && parts[1] == Component::Normal(std::ffi::OsStr::new(PROFILE_DIR))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cookie(name: &str, value: &str, domain: Option<&str>) -> Cookie<'static> {
        let mut cookie = Cookie::new(name.to_owned(), value.to_owned());
        if let Some(domain) = domain {
            cookie.set_domain(domain.to_owned());
        }
        cookie
    }

    #[test]
    fn navigation_is_limited_to_https_soundcloud_hosts() {
        for allowed in [
            "about:blank",
            "https://soundcloud.com/signin",
            "https://soundcloud.com/signin/callback?code=abc",
            "https://www.soundcloud.com/signin",
            "https://secure.soundcloud.com/web-auth?client_id=x",
            "https://m.soundcloud.com/discover",
            "https://SOUNDCLOUD.com/",
        ] {
            assert!(allowed_navigation(allowed), "{allowed}");
        }
        for refused in [
            "http://soundcloud.com/signin",
            "https://soundcloud.com.evil.test/signin",
            "https://evil.test/soundcloud.com/signin",
            "https://soundcloud.com@evil.test/",
            "https://user@soundcloud.com/signin",
            "https://soundcloud.com:8443/signin",
            "javascript:alert(1)",
            "https://accounts.google.com/",
            "https://appleid.apple.com/auth/authorize",
            "file:///C:/Windows/win.ini",
            "banana-soundcloud://localhost/",
            "about:srcdoc",
            "",
        ] {
            assert!(!allowed_navigation(refused), "{refused}");
        }
    }

    #[test]
    fn a_popup_may_visit_https_sign_in_hosts_only() {
        for allowed in [
            "about:blank",
            "https://accounts.google.com/o/oauth2/v2/auth?client_id=x",
            "https://appleid.apple.com/auth/authorize",
            "https://www.facebook.com/dialog/oauth",
            "https://secure.soundcloud.com/connect/callback?code=x",
        ] {
            assert!(allowed_popup_navigation(allowed), "{allowed}");
        }
        for refused in [
            "http://accounts.google.com/",
            "https://user@accounts.google.com/",
            "https://accounts.google.com:8443/",
            "https:///nohost",
            "https://bad_host.example/",
            "javascript:alert(1)",
            "file:///C:/Windows/win.ini",
            "data:text/html,x",
            "about:srcdoc",
            "",
        ] {
            assert!(!allowed_popup_navigation(refused), "{refused}");
        }
    }

    #[test]
    fn the_popup_title_names_the_host_of_the_page_in_it() {
        assert_eq!(
            popup_title("https://Accounts.Google.com/o/oauth2/v2/auth?client_id=x"),
            "accounts.google.com - Sign in - Banana"
        );
        // Text in the path or query is never taken for the host.
        assert_eq!(
            popup_title("https://example.test?https://accounts.google.com/"),
            "example.test - Sign in - Banana"
        );
        // A long host keeps its end.
        assert_eq!(
            popup_title("https://accounts.google.com.some-long-name.example.test/"),
            "\u{2026}.com.some-long-name.example.test - Sign in - Banana"
        );
        for plain in [
            "about:blank",
            "",
            "http://example.test/",
            "data:text/html,x",
        ] {
            assert_eq!(popup_title(plain), POPUP_TITLE, "{plain}");
        }
    }

    #[test]
    fn the_sign_in_window_keeps_smartscreen_on() {
        let arguments = browser_arguments();
        assert!(!arguments.contains("SmartScreen"), "{arguments}");
        assert!(arguments.contains(banana_os::CHROMIUM_DISABLE_MEDIA_FEATURES));
        assert!(arguments.ends_with(" --hide-scrollbars"));
    }

    #[test]
    fn a_leftover_profile_is_deleted_and_other_web_view_folders_stay() {
        let app_data =
            std::env::temp_dir().join(format!("banana-sc-signin-leftover-{}", std::process::id()));
        let cookies = profile_dir(&app_data).join("EBWebView").join("Default");
        let widget = app_data.join("WebView2").join("soundcloud");
        std::fs::create_dir_all(&cookies).unwrap();
        std::fs::create_dir_all(&widget).unwrap();
        std::fs::write(cookies.join("Cookies"), b"left").unwrap();
        clear_profile_dir(&app_data).unwrap();
        assert!(!profile_dir(&app_data).exists());
        assert!(widget.exists());
        std::fs::remove_dir_all(&app_data).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn the_start_up_cleanup_leaves_a_profile_in_use_alone() {
        use std::os::windows::fs::OpenOptionsExt;

        let app_data =
            std::env::temp_dir().join(format!("banana-sc-signin-in-use-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&app_data);
        let web_view = profile_dir(&app_data).join("EBWebView");
        let cookies = web_view.join("Default").join("Cookies");
        std::fs::create_dir_all(web_view.join("Default")).unwrap();
        std::fs::write(&cookies, b"session").unwrap();
        // As the browser process holds it: open, and shared with nobody.
        let lock = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(web_view.join("lockfile"))
            .unwrap();
        assert!(clear_leftover_at_start(&app_data).is_err());
        assert!(cookies.exists(), "nothing of a profile in use is removed");

        // The same folder once its process is gone, as after a crash.
        drop(lock);
        clear_leftover_at_start(&app_data).unwrap();
        assert!(!profile_dir(&app_data).exists());
        std::fs::remove_dir_all(&app_data).unwrap();
    }

    #[test]
    fn a_popup_size_stays_within_bounds() {
        assert_eq!(popup_size(None), LogicalSize::new(500.0, 680.0));
        assert_eq!(
            popup_size(Some(LogicalSize::new(10.0, 5000.0))),
            LogicalSize::new(POPUP_MIN, POPUP_MAX)
        );
        assert_eq!(
            popup_size(Some(LogicalSize::new(f64::NAN, 600.0))),
            LogicalSize::new(500.0, 680.0)
        );
        assert_eq!(
            popup_size(Some(LogicalSize::new(600.0, 700.0))),
            LogicalSize::new(600.0, 700.0)
        );
    }

    #[test]
    fn session_cookie_is_the_soundcloud_oauth_token_only() {
        let cookies = vec![
            cookie("sc_session", "anonymous", Some("soundcloud.com")),
            cookie("oauth_token", "token-value", Some(".soundcloud.com")),
            cookie("oauth_token", "duplicate", Some("soundcloud.com")),
        ];
        assert_eq!(session_cookie(&cookies).as_deref(), Some("token-value"));
        assert_eq!(
            session_cookie(&[cookie("sc_session", "x", Some("soundcloud.com"))]),
            None
        );
        assert_eq!(
            session_cookie(&[cookie("oauth_token", "", Some("soundcloud.com"))]),
            None
        );
        assert_eq!(
            session_cookie(&[cookie("oauth_token", "x", Some("evil.test"))]),
            None
        );
        assert_eq!(
            session_cookie(&[cookie("oauth_token", "x", None)]).as_deref(),
            Some("x")
        );
        assert_eq!(session_cookie(&[]), None);
    }

    #[test]
    fn token_debug_is_redacted_and_value_survives_until_drop() {
        let token = SessionToken::new("secret-token-value");
        let shown = format!("{token:?}");
        assert_eq!(shown, "SessionToken(<redacted>)");
        assert!(!shown.contains("secret"));
        assert_eq!(token.expose(), "secret-token-value");
    }

    #[test]
    fn profile_folder_and_cleanup_path_are_scoped() {
        let app_data = Path::new("C:/Users/example/AppData/Local/Banana");
        let profile = profile_dir(app_data);
        assert_eq!(profile, app_data.join("WebView2").join("soundcloud-signin"));
        assert!(is_profile_path(app_data, &profile));
        assert!(!is_profile_path(app_data, app_data));
        assert!(!is_profile_path(
            app_data,
            &app_data.join("WebView2").join("soundcloud")
        ));
        assert!(!is_profile_path(app_data, Path::new("C:/Windows")));
        let elsewhere = std::env::temp_dir().join("banana-signin-missing-profile-dir");
        let _ = std::fs::remove_dir_all(&elsewhere);
        assert!(
            remove_profile_dir(&elsewhere).is_ok(),
            "a missing profile is already clean"
        );
        assert!(
            clear_profile_dir(&elsewhere).is_ok(),
            "cleanup is a no-op when no profile exists"
        );
    }

    #[test]
    fn credential_target_is_scoped_to_the_official_addon_id() {
        assert_eq!(SESSION_TARGET, "Banana.Addon.soundcloud-web.Session");
        assert!(SESSION_TARGET.contains("soundcloud-web"));
    }
}
