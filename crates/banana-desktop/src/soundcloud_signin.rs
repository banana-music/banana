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
//! Social sign-in buttons open popups. The window lets WebView2 open one popup per attempt in the same environment
//! (the default handler), because SoundCloud asks for popup windows and a blocked popup only shows that error. In the
//! Part 1 probe Google and Apple popups stayed blank; email sign-in is the supported path. This module never touches,
//! fills or bypasses captchas or bot checks; the person using the window solves those.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};
use tao::dpi::LogicalSize;
use tao::event_loop::EventLoopWindowTarget;
use tao::window::{Window, WindowBuilder, WindowId};
use wry::cookie::Cookie;
use wry::{NewWindowResponse, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows};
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
/// The page needs a moment to settle its anonymous cookies. The baseline is taken after this, and a sign-in is an
/// `oauth_token` cookie that appears or changes after the baseline.
const SETTLE: Duration = Duration::from_secs(3);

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

/// The open sign-in window. Keep it on the event loop thread, poll it while it is open, and close it with
/// [`SignInWindow::close_and_clear_profile`] when the user closes it or the poll reports a sign-in.
pub struct SignInWindow {
    webview: WebView,
    _context: WebContext,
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

impl SignInWindow {
    /// Opens the window with its own profile folder under `app_data` and loads [`SIGN_IN_URL`].
    pub fn open<T>(
        target: &EventLoopWindowTarget<T>,
        app_data: &Path,
    ) -> Result<Self, SignInError> {
        let profile = profile_dir(app_data);
        std::fs::create_dir_all(&profile).map_err(|_| SignInError::Profile)?;
        let window = WindowBuilder::new()
            .with_title(WINDOW_TITLE)
            .with_inner_size(LogicalSize::new(540.0, 780.0))
            .build(target)
            .map_err(|_| SignInError::Window)?;
        let mut context = WebContext::new(Some(profile.clone()));
        let opened_at = Instant::now();
        // One social sign-in popup per attempt is allowed through WebView2's own popup handling (same environment and
        // profile). A second popup request in the same attempt is refused. Email sign-in needs no popup.
        let popup_used = Cell::new(false);
        let webview = WebViewBuilder::new_with_web_context(&mut context)
            .with_incognito(false)
            .with_devtools(false)
            .with_default_context_menus(false)
            .with_download_started_handler(|_, _| false)
            .with_navigation_handler(|url| allowed_navigation(&url))
            .with_new_window_req_handler(move |_url, _features| {
                if popup_used.replace(true) {
                    NewWindowResponse::Deny
                } else {
                    NewWindowResponse::Allow
                }
            })
            .with_url(SIGN_IN_URL)
            .build(&window)
            .map_err(|_| SignInError::WebView)?;
        Ok(Self {
            webview,
            _context: context,
            window,
            profile,
            opened_at,
            recorded: Cell::new(false),
            baseline: RefCell::new(None),
        })
    }

    /// The window's id, so the event loop can match `CloseRequested` to this window.
    pub fn window_id(&self) -> WindowId {
        self.window.id()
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
            window,
            profile,
            ..
        } = self;
        let cleared = webview.clear_all_browsing_data();
        drop(webview);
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

/// Saves the SoundCloud session in Windows Credential Manager under [`SESSION_TARGET`].
pub fn save_session(token: &SessionToken) -> io::Result<()> {
    banana_win32::write_generic_credential(
        SESSION_TARGET,
        SESSION_COMMENT,
        token.expose().as_bytes(),
    )
}

/// Reads the saved SoundCloud session, if one is stored.
pub fn read_session() -> io::Result<Option<SessionToken>> {
    let Some(bytes) = banana_win32::read_generic_credential(SESSION_TARGET)? else {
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
pub fn delete_session() -> io::Result<bool> {
    banana_win32::delete_generic_credential(SESSION_TARGET)
}

/// Disconnect and Uninstall cleanup: deletes the saved session and removes the sign-in profile folder under
/// `app_data`. Returns whether a saved session was removed. The credential is deleted first, so a profile folder that
/// stays behind for a moment cannot leave a usable token in Credential Manager.
pub fn forget_session(app_data: &Path) -> io::Result<bool> {
    let removed = delete_session()?;
    clear_profile_dir(app_data)?;
    Ok(removed)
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
