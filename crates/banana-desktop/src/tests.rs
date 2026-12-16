use crate::config::*;

const HTTPS_ROOT: &str = "https://banana.localhost/";
const CUSTOM_ROOT: &str = "banana://localhost/";
const INVALID_URLS: &[&str] = &[
    "https://example.com/",
    "file:///tmp/index.html",
    "data:text/html,hello",
    "javascript:void(0)",
    "https://banana.localhost/other",
    "banana://localhost/other",
    "https://banana.localhost/?key=value",
    "banana://localhost/#fragment",
    "https://banana.localhost:443/",
    "https://banana.localhost.evil.test/",
    "http://banana.localhost/",
];

#[test]
fn t_origin_pins_single_https_custom_protocol_origin() {
    assert_eq!(UI_ORIGIN, "https://banana.localhost");
    assert_eq!(ORIGIN_ALLOWLIST, &["https://banana.localhost"]);
    assert_eq!(CUSTOM_SCHEME, "banana");
    assert_eq!(INITIAL_URL, CUSTOM_ROOT);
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
    for uri in [HTTPS_ROOT, CUSTOM_ROOT] {
        let (status, headers, body) = serve_ui_asset(uri);
        assert_eq!(status, 200);
        assert!(headers.contains(&("Content-Type", "text/html; charset=utf-8")));
        assert!(headers.contains(&("Content-Security-Policy", CSP_HEADER)));
        assert_eq!(body, EMBEDDED_UI_HTML.as_bytes());
    }
    for uri in INVALID_URLS {
        let (status, headers, body) = serve_ui_asset(uri);
        assert_eq!(status, 404, "{uri}");
        assert!(headers.contains(&("Content-Type", "text/plain; charset=utf-8")));
        assert!(headers.contains(&("Content-Security-Policy", CSP_HEADER)));
        assert_eq!(body, b"Not Found");
    }
}

#[test]
fn t_nav_allows_only_root_ui_origin_and_denies_new_windows() {
    for uri in [HTTPS_ROOT, CUSTOM_ROOT] {
        assert!(is_navigation_allowed(uri));
        assert!(!is_new_window_allowed(uri));
    }
    for uri in INVALID_URLS {
        assert!(!is_navigation_allowed(uri), "{uri}");
        assert!(!is_new_window_allowed(uri), "{uri}");
    }
}

#[test]
fn t_env_fails_closed_on_webview2_variables_with_name_only_log() {
    let secret = "secret-value-test";
    for name in ["WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", "webview2_anything"] {
        let vars = [(name, secret)];
        let error = check_webview2_env(vars, false).expect_err("must reject the override");
        assert_eq!(
            error,
            format!("refusing to start with environment variable {name} set")
        );
        assert!(!error.contains(secret));
        assert_eq!(check_webview2_env(vars, true), Ok(()));
    }
    assert_eq!(
        check_webview2_env([("LOCALAPPDATA", ""), ("12345678é", "")], false),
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
