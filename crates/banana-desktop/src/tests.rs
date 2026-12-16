use crate::config::*;

const HTTPS_ROOT: &str = "https://banana.localhost/";
const CUSTOM_ROOT: &str = "banana://localhost/";
const INVALID_SERVE_URLS: &[&str] = &[
    "banana://evil.com/",
    "https://banana.evil.com/",
    HTTPS_ROOT,
    "about:blank",
    "banana://LOCALHOST/",
    "banana://localhost",
    "banana://localhost/x",
    "banana://localhost/favicon.ico",
    "banana://localhost/?key=value",
    "banana://localhost/#fragment",
    "https://banana.localhost/x",
    "https://banana.localhost/?key=value",
    "https://banana.localhost/#fragment",
    "https://LOCALHOST/",
    "data:text/html,hello",
    "javascript:void(0)",
    "https://example.com/",
    "https://banana.localhost:443/",
    "file:///tmp/index.html",
];
const INVALID_NAV_URLS: &[&str] = &[
    CUSTOM_ROOT,
    "http://banana.localhost/",
    "https://banana.localhost",
    "https://banana.localhost/x",
    "https://banana.evil.com/",
    "https://banana.localhost.evil.test/",
    "https://banana.localhost:443/",
    "https://banana.localhost/?key=value",
    "https://banana.localhost/#fragment",
    "about:blank",
    "data:text/html,hello",
    "javascript:void(0)",
    "https://LOCALHOST/",
    "https://example.com/",
    "file:///tmp/index.html",
];
const SERVE_200_HEADERS: UiHeaders = &[
    ("Content-Type", "text/html; charset=utf-8"),
    ("Content-Security-Policy", CSP_HEADER),
    ("X-Content-Type-Options", "nosniff"),
    ("Cache-Control", "no-store"),
    ("Referrer-Policy", "no-referrer"),
];
const SERVE_404_HEADERS: UiHeaders = &[
    ("Content-Security-Policy", CSP_HEADER),
    ("X-Content-Type-Options", "nosniff"),
    ("Cache-Control", "no-store"),
];

#[test]
fn t_origin_pins_single_https_custom_protocol_origin() {
    assert_eq!(UI_ORIGIN, "https://banana.localhost");
    assert_eq!(ORIGIN_ALLOWLIST, &["https://banana.localhost"]);
    assert_eq!(CUSTOM_SCHEME, "banana");
    assert_eq!(INITIAL_URL, CUSTOM_ROOT);
}

#[test]
fn t_window_constants_pin_class_and_title() {
    assert_eq!(WINDOW_CLASS, "Banana.Main");
    assert_eq!(WINDOW_TITLE, "Banana");
}

#[test]
fn t_csp_matches_embedded_html_script_hash_and_lockdown_directives() {
    let meta_csp = EMBEDDED_UI_HTML
        .lines()
        .next()
        .and_then(|line| line.split_once("http-equiv=\"Content-Security-Policy\" content=\""))
        .and_then(|(_, rest)| rest.split_once('"'))
        .expect("embedded HTML declares a CSP on its first line")
        .0;

    assert!(meta_csp.contains("script-src 'sha256-wPcDqj+v9iH3/SIZNNfBHC/V7Xs5l8MDxDClNG5hAAs='"));
    assert!(meta_csp.contains("img-src 'none'"));
    assert_eq!(
        CSP_HEADER,
        format!("{meta_csp}; frame-ancestors 'none'")
            .replace("; base-uri", "; frame-src 'none'; base-uri")
    );
}

#[test]
fn t_404_serves_root_only_and_rejects_other_paths() {
    let (status, headers, body) = serve_ui_asset("GET", CUSTOM_ROOT);
    assert_eq!(status, 200);
    assert_eq!(headers, SERVE_200_HEADERS);
    assert_eq!(body, EMBEDDED_UI_HTML.as_bytes());

    for uri in INVALID_SERVE_URLS {
        let (status, headers, body) = serve_ui_asset("GET", uri);
        assert_eq!(status, 404, "GET {uri}");
        assert_eq!(headers, SERVE_404_HEADERS, "GET {uri}");
        assert!(body.is_empty(), "GET {uri}");
    }
    for method in ["POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS", "get"] {
        let (status, headers, body) = serve_ui_asset(method, CUSTOM_ROOT);
        assert_eq!(status, 404, "{method} {CUSTOM_ROOT}");
        assert_eq!(headers, SERVE_404_HEADERS, "{method} {CUSTOM_ROOT}");
        assert!(body.is_empty(), "{method} {CUSTOM_ROOT}");
    }
}

#[test]
fn t_nav_allows_only_root_ui_origin_and_denies_new_windows() {
    assert!(is_navigation_allowed(HTTPS_ROOT));
    assert!(!is_navigation_allowed(CUSTOM_ROOT));
    assert!(!is_new_window_allowed(HTTPS_ROOT));
    for uri in INVALID_NAV_URLS {
        assert!(!is_navigation_allowed(uri), "{uri}");
        assert!(!is_new_window_allowed(uri), "{uri}");
    }
}

#[test]
fn t_env_fails_closed_on_webview2_variables_with_name_only_log() {
    let secret = "secret-value-test";
    for name in [
        "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
        "webview2_additional_browser_arguments",
        "WEBVIEW2_BROWSER_EXECUTABLE_FOLDER",
        "WEBVIEW2_USER_DATA_FOLDER",
        "webview2_anything",
        "WebView2_",
    ] {
        let vars = [(name, secret)];
        let error = check_webview2_env(vars, false).expect_err("must reject the override");
        assert_eq!(
            error,
            format!("refusing to start with environment variable {name} set")
        );
        assert!(!error.contains(secret));
    }
    assert_eq!(
        check_webview2_env([("LOCALAPPDATA", ""), ("12345678é", "")], false),
        Ok(())
    );
}

#[test]
fn t_env_cdp_test_skips_only_additional_browser_arguments() {
    let secret = "secret-value-test";
    for name in [
        "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
        "webview2_additional_browser_arguments",
        "WebView2_Additional_Browser_Arguments",
    ] {
        for value in ["", secret, "--remote-debugging-port=9222"] {
            assert_eq!(check_webview2_env([(name, value)], true), Ok(()), "{name}");
        }
    }
    for name in [
        "WEBVIEW2_BROWSER_EXECUTABLE_FOLDER",
        "WEBVIEW2_USER_DATA_FOLDER",
        "webview2_anything",
        "WEBVIEW2_",
        "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS_EXTRA",
    ] {
        let error =
            check_webview2_env([(name, secret)], true).expect_err("must reject the override");
        assert_eq!(
            error,
            format!("refusing to start with environment variable {name} set")
        );
        assert!(!error.contains(secret));
    }
    let mixed = [
        ("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", secret),
        ("WEBVIEW2_USER_DATA_FOLDER", secret),
    ];
    let error = check_webview2_env(mixed, true).expect_err("must still reject other variables");
    assert_eq!(
        error,
        "refusing to start with environment variable WEBVIEW2_USER_DATA_FOLDER set"
    );
    assert!(!error.contains(secret));
    assert_eq!(
        check_webview2_env([("LOCALAPPDATA", ""), ("12345678é", "")], true),
        Ok(())
    );
}

#[test]
fn t_flags_include_chromium_disable_media_features() {
    assert_eq!(
        browser_arguments(),
        format!(
            "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,{}",
            banana_os::CHROMIUM_DISABLE_MEDIA_FEATURES
        )
    );
}
