use std::path::{Path, PathBuf};

pub const CUSTOM_SCHEME: &str = "banana";
pub const INITIAL_URL: &str = "banana://localhost/";
pub const UI_ORIGIN: &str = "https://banana.localhost";
pub const ORIGIN_ALLOWLIST: &[&str] = &[UI_ORIGIN];
pub const WINDOW_CLASS: &str = "Banana.Main";
pub const WINDOW_TITLE: &str = "Banana";
pub const EMBEDDED_UI_HTML: &str = include_str!("../../../ui/Banana-07.html");

pub const CSP_HEADER: &str = concat!(
    "default-src 'none'; script-src 'sha256-lLFP5UdVlVNndSYAOmKCXMD+YPT1zwFUSLF5TXwRX4w='; ",
    "style-src 'unsafe-inline'; img-src 'none'; connect-src 'none'; media-src 'none'; ",
    "font-src 'none'; object-src 'none'; frame-src 'none'; base-uri 'none'; ",
    "form-action 'none'; frame-ancestors 'none'"
);

pub type UiHeaders = &'static [(&'static str, &'static str)];

pub fn serve_ui_asset(method: &str, uri: &str) -> (u16, UiHeaders, &'static [u8]) {
    if method == "GET" && uri == INITIAL_URL {
        (
            200,
            &[
                ("Content-Type", "text/html; charset=utf-8"),
                ("Content-Security-Policy", CSP_HEADER),
                ("X-Content-Type-Options", "nosniff"),
                ("Cache-Control", "no-store"),
                ("Referrer-Policy", "no-referrer"),
            ],
            EMBEDDED_UI_HTML.as_bytes(),
        )
    } else {
        (
            404,
            &[
                ("Content-Security-Policy", CSP_HEADER),
                ("X-Content-Type-Options", "nosniff"),
                ("Cache-Control", "no-store"),
            ],
            b"",
        )
    }
}

pub fn is_navigation_allowed(uri: &str) -> bool {
    uri == "https://banana.localhost/"
}

pub fn is_new_window_allowed(_uri: &str) -> bool {
    false
}

pub fn browser_arguments() -> String {
    format!(
        "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,{}",
        banana_os::CHROMIUM_DISABLE_MEDIA_FEATURES
    )
}

pub fn check_webview2_env<'a, I>(vars: I, allow_cdp_test: bool) -> Result<(), String>
where
    I: IntoIterator<Item = (&'a str, &'a str)>,
{
    for (name, _) in vars {
        let is_webview2 = name
            .get(..9)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("WEBVIEW2_"));
        if !is_webview2 {
            continue;
        }
        if allow_cdp_test && name.eq_ignore_ascii_case("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS") {
            continue;
        }
        return Err(format!(
            "refusing to start with environment variable {name} set"
        ));
    }
    Ok(())
}

pub fn ui_data_directory(local_app_data: &Path) -> PathBuf {
    local_app_data.join("Banana").join("WebView2").join("ui")
}
