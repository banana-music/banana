//! Spotify sign-in window for the official `spotify-librespot` add-on.
//!
//! The add-on starts Spotify's device authorization flow and keeps polling Spotify itself. This module opens
//! Spotify's own verification page in a dedicated WebView2 window with its own profile folder
//! (`<app_data>/WebView2/spotify-signin`), so the user approves the sign-in in a window that feels part of Banana.
//! The window has no Banana bridge or IPC and never reads or stores page content, passwords or cookies.
//!
//! Top-level navigation is limited to HTTPS Spotify hosts, downloads are refused, and devtools and the native
//! context menu stay off. Google, Facebook or Apple sign-in opens in a popup hosted as in the SoundCloud window
//! ([`crate::soundcloud_signin`]): one at a time, on the same profile, HTTPS only, with no downloads or further popups.
//! Email and password on Spotify's own page is the supported path when a provider popup stays blank. The add-on's device-code poll decides when the sign-in succeeded: Banana then closes the window
//! and deletes its profile folder. Closing the window by hand cancels the waiting sign-in.

use crate::soundcloud_signin::{Popup, browser_arguments, open_popup};
use crate::{app_icon, signin_window};
use std::cell::RefCell;
use std::fmt;
use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;
use tao::dpi::LogicalSize;
use tao::event::WindowEvent;
use tao::event_loop::EventLoopWindowTarget;
use tao::window::{Window, WindowBuilder, WindowId};
use wry::{WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows};

/// Folder name under `<app_data>/WebView2/` for the sign-in window's own WebView2 profile.
pub const PROFILE_DIR: &str = "spotify-signin";
const WINDOW_TITLE: &str = "Sign in to Spotify - Banana";
/// Logical inner size. The height fits Spotify's login page at 100% scale on a 1080p screen without a scrollbar; when
/// the monitor's work area is shorter, the window shrinks to stay inside it.
const LOGICAL_WIDTH: f64 = 560.0;
const LOGICAL_HEIGHT: f64 = 900.0;

/// Whether `url` may be loaded as the top-level page of the Spotify sign-in window: `about:blank`, or HTTPS with a
/// Spotify host, no user name and no port. Other providers (Google, Facebook, Apple) open only in the hosted popup,
/// never in this window.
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
    host == "spotify.com" || host.ends_with(".spotify.com")
}

/// The window title. Spotify's verification URL usually already carries the code; when it does not, the code is
/// shown in the native title bar so the user can read it without switching back to Settings.
pub fn window_title(url: &str, user_code: Option<&str>) -> String {
    match user_code.filter(|code| !code.is_empty() && !url.contains(code)) {
        Some(code) => format!("Sign in to Spotify - code {code} - Banana"),
        None => WINDOW_TITLE.to_owned(),
    }
}

/// The profile folder for the sign-in window.
pub fn profile_dir(app_data: &Path) -> PathBuf {
    app_data.join("WebView2").join(PROFILE_DIR)
}

/// True when `path` is inside `app_data` and names the sign-in profile folder, so cleanup cannot wander.
pub fn is_profile_path(app_data: &Path, path: &Path) -> bool {
    path.strip_prefix(app_data).is_ok_and(|inside| {
        let parts: Vec<std::path::Component<'_>> = inside.components().collect();
        parts.len() == 2
            && parts[0] == std::path::Component::Normal(std::ffi::OsStr::new("WebView2"))
            && parts[1] == std::path::Component::Normal(std::ffi::OsStr::new(PROFILE_DIR))
    })
}

/// Whether a failed window open hands the waiting address to the system browser. A refused address
/// ([`SignInError::Url`]) is never sent anywhere; profile, window and web view failures fall back to the browser.
pub fn opens_in_browser_on_failure(error: SignInError) -> bool {
    !matches!(error, SignInError::Url)
}

/// Deletes the sign-in profile folder, retrying briefly because WebView2 child processes can hold files for a
/// moment. A missing folder is already clean.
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

/// Deletes the sign-in profile folder under `app_data`. Best effort at startup or after a failed open.
pub fn clear_profile_dir(app_data: &Path) -> io::Result<()> {
    remove_profile_dir(&profile_dir(app_data))
}

/// Deletes at start-up a profile that a crash or a failed cleanup left, unless a web view is using it
/// ([`signin_window::remove_leftover_profile`]).
pub fn clear_leftover_at_start(app_data: &Path) -> io::Result<()> {
    signin_window::remove_leftover_profile(&profile_dir(app_data))
}

/// Makes room for a fresh sign-in profile. A missing folder needs nothing. A leftover folder must be removed, and a
/// failed removal returns [`SignInError::Profile`] so the open stops instead of reusing a possibly authenticated
/// profile.
fn clear_leftover_profile(
    profile: &Path,
    remove: impl FnOnce(&Path) -> io::Result<()>,
) -> Result<(), SignInError> {
    if profile.exists() {
        remove(profile).map_err(|_| SignInError::Profile)?;
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignInError {
    Url,
    Profile,
    Window,
    WebView,
}

impl fmt::Display for SignInError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Url => "the sign-in address is not a Spotify HTTPS page",
            Self::Profile => "could not create the Spotify sign-in profile folder",
            Self::Window => "could not open the Spotify sign-in window",
            Self::WebView => "could not create the Spotify sign-in web view",
        })
    }
}

impl std::error::Error for SignInError {}

/// The open sign-in window. Keep it on the event loop thread and close it with [`Self::close_and_clear_profile`]
/// when the add-on reports the sign-in finished, when the polling times out, or when the user closes it.
pub struct SignInWindow {
    webview: WebView,
    _context: WebContext,
    popup: Rc<RefCell<Popup>>,
    window: Window,
    profile: PathBuf,
}

impl fmt::Debug for SignInWindow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SignInWindow").finish_non_exhaustive()
    }
}

impl SignInWindow {
    /// Opens `url` in a window with its own profile folder under `app_data`. `user_code` is shown in the title when
    /// `url` does not already carry it. On failure the profile folder is removed before returning.
    pub fn open<T>(
        target: &EventLoopWindowTarget<T>,
        app_data: &Path,
        url: &str,
        user_code: Option<&str>,
    ) -> Result<Self, SignInError> {
        if !allowed_navigation(url) || url == "about:blank" {
            return Err(SignInError::Url);
        }
        let profile = profile_dir(app_data);
        // A folder left by a crash is never reused. If it cannot be removed, opening stops rather than reusing a
        // profile that may still hold a previous Spotify or social-provider session; Settings' browser fallback
        // still runs from the failed open.
        clear_leftover_profile(&profile, remove_profile_dir)?;
        std::fs::create_dir_all(&profile).map_err(|_| SignInError::Profile)?;
        let window = match WindowBuilder::new()
            .with_title(window_title(url, user_code))
            .with_inner_size(LogicalSize::new(LOGICAL_WIDTH, LOGICAL_HEIGHT))
            .build(target)
        {
            Ok(window) => window,
            Err(_) => {
                let _ = remove_profile_dir(&profile);
                return Err(SignInError::Window);
            }
        };
        app_icon::apply(
            &window,
            window.scale_factor(),
            banana_win32::window_chrome::Frame::Dark,
        );
        // Shrink to the monitor work area when the default size would not fit, so the window never opens under a
        // taskbar. On a 1080p screen at 100% scale the default height fits and no scrollbar shows.
        signin_window::fit_to_work_area(&window, (LOGICAL_WIDTH, LOGICAL_HEIGHT));
        let mut context = WebContext::new(Some(profile.clone()));
        // A social sign-in popup is a web view of this one's environment, so it shares the profile. One is open at a
        // time. Email sign-in needs no popup.
        let popup = Popup::host(target, &window);
        let host = Rc::clone(&popup);
        let webview = WebViewBuilder::new_with_web_context(&mut context)
            // SmartScreen stays on, as in the SoundCloud window: the popup may visit any HTTPS site.
            .with_additional_browser_args(browser_arguments())
            .with_incognito(false)
            .with_devtools(false)
            .with_default_context_menus(false)
            .with_download_started_handler(|_, _| false)
            .with_navigation_handler(|url| allowed_navigation(&url))
            .with_new_window_req_handler(move |_url, features| open_popup(&host, features))
            .with_url(url)
            .build(&window);
        match webview {
            Ok(webview) => Ok(Self {
                webview,
                _context: context,
                popup,
                window,
                profile,
            }),
            Err(_) => {
                drop(popup);
                drop(context);
                drop(window);
                let _ = remove_profile_dir(&profile);
                Err(SignInError::WebView)
            }
        }
    }

    /// The window's id, so the event loop can match `CloseRequested` to this window.
    pub fn window_id(&self) -> WindowId {
        self.window.id()
    }

    /// Whether `id` is the popup's window. The sign-in window's own events are told apart by [`Self::window_id`].
    pub fn owns_popup(&self, id: WindowId) -> bool {
        self.popup.try_borrow().is_ok_and(|popup| popup.owns(id))
    }

    /// An event of the popup's window. Closing the popup leaves the sign-in waiting.
    pub fn popup_event<T>(&mut self, target: &EventLoopWindowTarget<T>, event: &WindowEvent<'_>) {
        if let Ok(mut popup) = self.popup.try_borrow_mut() {
            popup.window_event(target, &self.window, event);
        }
    }

    /// Puts away a popup whose page closed it. Call it on the event loop's beat.
    pub fn tidy_popup(&self) {
        if let Ok(mut popup) = self.popup.try_borrow_mut() {
            popup.tidy();
        }
    }

    /// The profile folder this window uses.
    pub fn profile(&self) -> &Path {
        &self.profile
    }

    /// Clears the web view's browsing data, closes the window and deletes its profile folder.
    pub fn close_and_clear_profile(self) -> io::Result<()> {
        let Self {
            webview,
            _context: context,
            popup,
            window,
            profile,
        } = self;
        let cleared = webview.clear_all_browsing_data();
        // The popup's web view shares the profile, so it goes first.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigation_is_limited_to_https_spotify_hosts() {
        for allowed in [
            "about:blank",
            "https://accounts.spotify.com/login",
            "https://accounts.spotify.com/oauth2/device/authorize?client_id=a",
            "https://www.spotify.com/pair",
            "https://www.spotify.com/pair?code=ABCD-1234",
            "https://open.spotify.com/",
            "https://SPOTIFY.COM/pair",
        ] {
            assert!(allowed_navigation(allowed), "{allowed}");
        }
        for refused in [
            "http://accounts.spotify.com/login",
            "https://accounts.spotify.com.evil.test/login",
            "https://evil.test/accounts.spotify.com/login",
            "https://accounts.spotify.com@evil.test/",
            "https://user@accounts.spotify.com/login",
            "https://accounts.spotify.com:8443/login",
            "javascript:alert(1)",
            "https://accounts.google.com/",
            "https://appleid.apple.com/auth/authorize",
            "https://www.facebook.com/",
            "file:///C:/Windows/win.ini",
            "banana-soundcloud://localhost/",
            "about:srcdoc",
            "",
        ] {
            assert!(!allowed_navigation(refused), "{refused}");
        }
    }

    #[test]
    fn the_code_appears_in_the_title_only_when_the_url_does_not_carry_it() {
        assert_eq!(
            window_title("https://www.spotify.com/pair", Some("ABCD-1234")),
            "Sign in to Spotify - code ABCD-1234 - Banana"
        );
        assert_eq!(
            window_title("https://www.spotify.com/pair", None),
            "Sign in to Spotify - Banana"
        );
        assert_eq!(
            window_title("https://www.spotify.com/pair", Some("")),
            "Sign in to Spotify - Banana"
        );
        assert_eq!(
            window_title(
                "https://accounts.spotify.com/oauth2/device/verify?code=ABCD-1234",
                Some("ABCD-1234")
            ),
            "Sign in to Spotify - Banana",
            "a verification URL that already carries the code needs no code in the title"
        );
    }

    #[test]
    fn the_window_fits_the_work_area_and_keeps_its_default_height_when_it_fits() {
        use crate::signin_window::fitted_inner_size;
        use tao::dpi::PhysicalSize;
        let size = (LOGICAL_WIDTH, LOGICAL_HEIGHT);
        // 1080p at 100% scale: a 1040 px work area under the taskbar leaves room for the 900 px page plus the title.
        assert_eq!(
            fitted_inner_size(size, 1.0, Some((1920, 1040)), (16, 39)),
            PhysicalSize::new(560, 900)
        );
        // 1440p at 125% scale.
        assert_eq!(
            fitted_inner_size(size, 1.25, Some((2560, 1380)), (20, 48)),
            PhysicalSize::new(700, 1125)
        );
        // A shorter screen shrinks the window to the work area instead of putting it under the taskbar.
        assert_eq!(
            fitted_inner_size(size, 1.0, Some((1366, 728)), (16, 39)),
            PhysicalSize::new(560, 689)
        );
        // No work area answer keeps the default size.
        assert_eq!(
            fitted_inner_size(size, 1.0, None, (16, 39)),
            PhysicalSize::new(560, 900)
        );
    }

    #[test]
    fn only_window_failures_auto_open_the_browser() {
        assert!(
            !opens_in_browser_on_failure(SignInError::Url),
            "a refused address never opens in the browser"
        );
        for error in [
            SignInError::Profile,
            SignInError::Window,
            SignInError::WebView,
        ] {
            assert!(opens_in_browser_on_failure(error), "{error:?}");
        }
    }

    #[test]
    fn a_leftover_profile_that_cannot_be_removed_stops_the_window_from_opening() {
        let missing = std::env::temp_dir().join("banana-spotify-signin-absent-profile-dir");
        let _ = std::fs::remove_dir_all(&missing);
        assert_eq!(
            clear_leftover_profile(&missing, |_| panic!("a missing profile needs no removal")),
            Ok(())
        );

        let leftover = std::env::temp_dir().join("banana-spotify-signin-leftover-profile-dir");
        let _ = std::fs::remove_dir_all(&leftover);
        std::fs::create_dir_all(&leftover).unwrap();
        std::fs::write(leftover.join("Cookies"), b"session").unwrap();
        assert_eq!(
            clear_leftover_profile(&leftover, |_| Err(io::Error::other("locked"))),
            Err(SignInError::Profile),
            "cleanup failure refuses to open the window"
        );
        assert!(leftover.exists(), "the leftover profile stays untouched");

        let mut removed = false;
        assert_eq!(
            clear_leftover_profile(&leftover, |path| {
                removed = true;
                std::fs::remove_dir_all(path)
            }),
            Ok(())
        );
        assert!(removed && !leftover.exists());
    }

    #[cfg(windows)]
    #[test]
    fn the_start_up_cleanup_leaves_a_profile_in_use_alone() {
        use std::os::windows::fs::OpenOptionsExt;

        let app_data =
            std::env::temp_dir().join(format!("banana-spotify-leftover-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&app_data);
        assert!(clear_leftover_at_start(&app_data).is_ok(), "no profile");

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
    fn profile_folder_and_cleanup_path_are_scoped() {
        let app_data = Path::new("C:/Users/example/AppData/Local/Banana");
        let profile = profile_dir(app_data);
        assert_eq!(profile, app_data.join("WebView2").join("spotify-signin"));
        assert!(is_profile_path(app_data, &profile));
        assert!(!is_profile_path(app_data, app_data));
        assert!(!is_profile_path(
            app_data,
            &app_data.join("WebView2").join("soundcloud-signin")
        ));
        assert!(!is_profile_path(app_data, Path::new("C:/Windows")));
        let elsewhere = std::env::temp_dir().join("banana-spotify-signin-missing-profile-dir");
        let _ = std::fs::remove_dir_all(&elsewhere);
        assert!(
            remove_profile_dir(&elsewhere).is_ok(),
            "a missing profile is already clean"
        );
        // A real folder inside the system temp dir is removed, as a finished sign-in removes its profile.
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("marker"), b"x").unwrap();
        assert!(remove_profile_dir(&elsewhere).is_ok());
        assert!(!elsewhere.exists());
    }
}
