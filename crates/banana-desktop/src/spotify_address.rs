//! The check of an address before Banana opens it by itself for the sign-in to Spotify, the same on Windows and on a Mac.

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
}
