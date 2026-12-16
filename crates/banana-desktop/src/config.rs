use std::path::{Path, PathBuf};

pub const CUSTOM_SCHEME: &str = "banana";
pub const INITIAL_URL: &str = "banana://localhost/";
pub const UI_ORIGIN: &str = "https://banana.localhost";
pub const ORIGIN_ALLOWLIST: &[&str] = &[UI_ORIGIN];
pub const WINDOW_CLASS: &str = "Banana.Main";
pub const WINDOW_TITLE: &str = "Banana";
pub const EMBEDDED_UI_HTML: &str = include_str!("../../../ui/banana.html");

pub const CSP_HEADER: &str = concat!(
    "default-src 'none'; script-src 'sha256-OGnv62hpf7hkaT4QDyFckXdbxs7+FFpBzHrau4TCb9U='; ",
    "style-src 'unsafe-inline'; img-src 'self'; connect-src 'none'; media-src 'none'; ",
    "font-src 'self'; object-src 'none'; frame-src 'none'; base-uri 'none'; ",
    "form-action 'none'; frame-ancestors 'none'"
);

/// The bundled typefaces, served at fixed paths under the UI origin. Both are
/// SIL Open Font License; the license texts sit next to the files in `ui/fonts`.
pub const UI_FONTS: &[(&str, &[u8])] = &[
    (
        "banana://localhost/fonts/inter-latin.woff2",
        include_bytes!("../../../ui/fonts/inter-latin.woff2"),
    ),
    (
        "banana://localhost/fonts/inter-latin-ext.woff2",
        include_bytes!("../../../ui/fonts/inter-latin-ext.woff2"),
    ),
    (
        "banana://localhost/fonts/space-grotesk-latin.woff2",
        include_bytes!("../../../ui/fonts/space-grotesk-latin.woff2"),
    ),
    (
        "banana://localhost/fonts/space-grotesk-latin-ext.woff2",
        include_bytes!("../../../ui/fonts/space-grotesk-latin-ext.woff2"),
    ),
];

pub type UiHeaders = &'static [(&'static str, &'static str)];

const HTML_HEADERS: UiHeaders = &[
    ("Content-Type", "text/html; charset=utf-8"),
    ("Content-Security-Policy", CSP_HEADER),
    ("X-Content-Type-Options", "nosniff"),
    ("Cache-Control", "no-store"),
    ("Referrer-Policy", "no-referrer"),
];
const FONT_HEADERS: UiHeaders = &[
    ("Content-Type", "font/woff2"),
    ("Content-Security-Policy", CSP_HEADER),
    ("X-Content-Type-Options", "nosniff"),
    ("Cache-Control", "no-store"),
];
const NOT_FOUND_HEADERS: UiHeaders = &[
    ("Content-Security-Policy", CSP_HEADER),
    ("X-Content-Type-Options", "nosniff"),
    ("Cache-Control", "no-store"),
];

/// Serves the page and its fonts by exact URL match only: no path parsing,
/// no query strings, no fallback to the file system.
pub fn serve_ui_asset(method: &str, uri: &str) -> (u16, UiHeaders, &'static [u8]) {
    if method != "GET" {
        return (404, NOT_FOUND_HEADERS, b"");
    }
    if uri == INITIAL_URL {
        return (200, HTML_HEADERS, EMBEDDED_UI_HTML.as_bytes());
    }
    match UI_FONTS.iter().find(|(url, _)| *url == uri) {
        Some((_, body)) => (200, FONT_HEADERS, body),
        None => (404, NOT_FOUND_HEADERS, b""),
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

/// Where Banana keeps its own files (`prefs.json`, `library.json`):
/// `%LOCALAPPDATA%\Banana`. Test builds (`allow_override`, the `cdp-test`
/// feature) may point `BANANA_DATA_DIR` at another absolute folder so a test
/// run never touches the real settings. A relative override is ignored.
pub fn app_data_directory(
    local_app_data: &Path,
    override_dir: Option<&std::ffi::OsStr>,
    allow_override: bool,
) -> PathBuf {
    match override_dir.map(Path::new) {
        Some(dir) if allow_override && dir.is_absolute() => dir.to_path_buf(),
        _ => local_app_data.join("Banana"),
    }
}

/// The folder a test run picks instead of opening the dialog:
/// `BANANA_TEST_PICK_FOLDER`, honoured only in `cdp-test` builds (`allow_override`)
/// and only when it is an absolute path.
pub fn test_pick_folder(value: Option<&std::ffi::OsStr>, allow_override: bool) -> Option<PathBuf> {
    value
        .map(Path::new)
        .filter(|path| allow_override && path.is_absolute())
        .map(Path::to_path_buf)
}

pub const PREFS_FILE: &str = "prefs.json";
pub const LIBRARY_FILE: &str = "library.json";

pub fn ui_data_directory(local_app_data: &Path) -> PathBuf {
    local_app_data.join("Banana").join("WebView2").join("ui")
}
