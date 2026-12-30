//! What the sign-in window for SoundCloud goes by, the same on Windows (soundcloud_signin.rs) and on a Mac
//! (mac_soundcloud_signin.rs): its page, the addresses it and its popup may show, and the session cookie it waits for.

use std::fmt;
use std::time::Duration;
use tao::dpi::LogicalSize;
use wry::cookie::Cookie;
use zeroize::Zeroizing;

/// SoundCloud's own sign-in page.
pub const SIGN_IN_URL: &str = "https://soundcloud.com/signin";
/// The cookie SoundCloud's web session uses for a signed-in account.
pub const SESSION_COOKIE: &str = "oauth_token";
/// The name the session is kept under: the Windows Credential Manager target, or the file on a Mac. Scoped to the official
/// SoundCloud add-on id, so no other add-on gets this secret.
pub const SESSION_TARGET: &str = "Banana.Addon.soundcloud-web.Session";
pub(crate) const COOKIE_URL: &str = "https://soundcloud.com/";
pub(crate) const WINDOW_TITLE: &str = "Sign in to SoundCloud - Banana";
/// Logical inner size. Wide enough for SoundCloud's header and sign-in card side by side, and tall enough for the
/// whole sign-in frame (it ends 836 px down) at 100% on a 1080p screen. A shorter work area shrinks it.
pub(crate) const WINDOW_SIZE: (f64, f64) = (1000.0, 860.0);
pub(crate) const WINDOW_MIN: (f64, f64) = (760.0, 600.0);
pub(crate) const POPUP_TITLE: &str = "Sign in - Banana";
/// The most characters of a host the popup's title shows. A longer one keeps its end, which says whose site it is.
const POPUP_HOST_CHARS: usize = 32;
/// The popup's size when the page asks for none, and the bounds of one it asks for.
pub(crate) const POPUP_SIZE: (f64, f64) = (500.0, 680.0);
const POPUP_MIN: f64 = 320.0;
const POPUP_MAX: f64 = 1000.0;
/// The page needs a moment to settle its anonymous cookies. The baseline is taken after this, and a sign-in is an
/// `oauth_token` cookie that appears or changes after the baseline.
pub(crate) const SETTLE: Duration = Duration::from_secs(3);

/// What a look at the session cookie found.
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

    /// The raw token for a caller that is about to keep it or write it to a protocol frame.
    pub fn expose(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Debug for SessionToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SessionToken(<redacted>)")
    }
}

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
pub(crate) fn popup_title(url: &str) -> String {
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
pub(crate) fn popup_size(requested: Option<LogicalSize<f64>>) -> LogicalSize<f64> {
    let (width, height) = requested
        .map(|size| (size.width, size.height))
        .filter(|(w, h)| w.is_finite() && h.is_finite())
        .unwrap_or(POPUP_SIZE);
    LogicalSize::new(
        width.clamp(POPUP_MIN, POPUP_MAX),
        height.clamp(POPUP_MIN, POPUP_MAX),
    )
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
}
