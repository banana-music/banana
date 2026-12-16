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
const FONT_SERVE_HEADERS: UiHeaders = &[
    ("Content-Type", "font/woff2"),
    ("Content-Security-Policy", CSP_HEADER),
    ("X-Content-Type-Options", "nosniff"),
    ("Cache-Control", "no-store"),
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

    let script = EMBEDDED_UI_HTML
        .split_once("<script>")
        .and_then(|(_, rest)| rest.split_once("</script>"))
        .expect("embedded HTML has one inline script")
        .0;
    assert_eq!(EMBEDDED_UI_HTML.matches("<script").count(), 1);
    assert!(
        !EMBEDDED_UI_HTML.contains('\r'),
        "CRLF would change the hash"
    );
    let hash = sha256_base64(script.as_bytes());
    // The whole policy, exactly. Loosening any directive has to edit this string.
    assert_eq!(
        meta_csp,
        format!(
            "default-src 'none'; script-src 'sha256-{hash}'; style-src 'unsafe-inline'; \
             img-src 'self'; connect-src 'none'; media-src 'none'; font-src 'self'; \
             object-src 'none'; base-uri 'none'; form-action 'none'"
        )
    );
    assert_eq!(
        CSP_HEADER,
        format!("{meta_csp}; frame-ancestors 'none'")
            .replace("; base-uri", "; frame-src 'none'; base-uri")
    );
}

#[test]
fn t_settings_version_matches_the_crate_version() {
    let expected = format!("const APP_VERSION = '{}';", env!("CARGO_PKG_VERSION"));
    assert!(EMBEDDED_UI_HTML.contains(&expected), "{expected}");
}

#[test]
fn t_fonts_serve_by_exact_url_only() {
    assert_eq!(UI_FONTS.len(), 4);
    for (url, bytes) in UI_FONTS {
        let (status, headers, body) = serve_ui_asset("GET", url);
        assert_eq!(status, 200, "GET {url}");
        assert_eq!(headers, FONT_SERVE_HEADERS, "GET {url}");
        assert_eq!(body, *bytes);
        assert!(body.starts_with(b"wOF2"), "{url} is WOFF2");
        let path = url.trim_start_matches(CUSTOM_ROOT);
        assert!(
            EMBEDDED_UI_HTML.contains(&format!("url(/{path})")),
            "{url} is referenced by the page"
        );
        let (status, _, _) = serve_ui_asset("HEAD", url);
        assert_eq!(status, 404, "HEAD {url}");
    }
    for uri in [
        "banana://localhost/fonts/",
        "banana://localhost/fonts/inter-latin.woff2?v=1",
        "banana://localhost/fonts/inter-latin.woff2#x",
        "banana://localhost/fonts/../ui/banana.html",
        "banana://localhost/fonts/%2e%2e/Cargo.toml",
        "banana://localhost/fonts/OFL-Inter.txt",
        "banana://LOCALHOST/fonts/inter-latin.woff2",
        "https://banana.localhost/fonts/inter-latin.woff2",
        "banana://evil.com/fonts/inter-latin.woff2",
    ] {
        let (status, headers, body) = serve_ui_asset("GET", uri);
        assert_eq!(status, 404, "GET {uri}");
        assert_eq!(headers, SERVE_404_HEADERS, "GET {uri}");
        assert!(body.is_empty(), "GET {uri}");
    }
}

/// FIPS 180-4 SHA-256, kept local so the test needs no extra dependency.
fn sha256_base64(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, v) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(v);
        }
    }
    let digest: Vec<u8> = h.iter().flat_map(|v| v.to_be_bytes()).collect();
    const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for group in digest.chunks(3) {
        let n = group.iter().enumerate().fold(0u32, |acc, (i, byte)| {
            acc | u32::from(*byte) << (16 - 8 * i)
        });
        for i in 0..4 {
            if i <= group.len() {
                out.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[test]
fn t_sha256_matches_a_known_vector() {
    assert_eq!(
        sha256_base64(b"abc"),
        "ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0="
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

#[test]
fn bridge_delivery_requires_exact_root_in_both_checks() {
    use crate::bridge::{guard_delivery_script, is_delivery_url};

    let script = "window.__bananaReceive({});";
    assert_eq!(
        guard_delivery_script(script),
        r#"if (window.location.href === "https://banana.localhost/") { window.__bananaReceive({}); }"#,
    );
    assert!(is_delivery_url("https://banana.localhost/"));
    for url in [
        "https://banana.localhost",
        "https://banana.localhost/library",
        "https://banana.localhost/?view=library",
        "https://banana.localhost/#library",
        "https://example.com/",
    ] {
        assert!(!is_delivery_url(url), "unexpected delivery URL: {url}");
    }
}

#[test]
fn bridge_ipc_checks_origin_size_and_rate() {
    use crate::bridge::IpcBridge;
    use crate::core_thread::CoreMsg;
    use banana_ipc::{MAX_FRAME_BYTES, Reject, Sender, UI_ORIGIN};

    let bridge = IpcBridge::new();
    let body = r#"{"v":1,"id":1,"sender":"ui","op":"togglePlay","payload":{}}"#;
    let oversized = "x".repeat(MAX_FRAME_BYTES + 1);
    assert!(matches!(
        bridge.admit_at("https://elsewhere.invalid/", &oversized, 0),
        Err(Reject::Origin)
    ));
    assert!(matches!(
        bridge.admit_at(UI_ORIGIN, &oversized, 0),
        Err(Reject::TooLarge)
    ));
    for _ in 0..240 {
        let Ok(CoreMsg::Frame(Sender::Ui, bytes)) = bridge.admit_at(UI_ORIGIN, body, 0) else {
            panic!("expected admitted UI frame");
        };
        assert_eq!(&bytes[4..], body.as_bytes());
    }
    assert!(matches!(
        bridge.admit_at(UI_ORIGIN, body, 0),
        Err(Reject::Rate)
    ));
    assert_eq!(bridge.drop_counts(), (1, 1));
}

#[test]
fn bridge_shell_ids_start_at_one_and_skip_zero_on_wrap() {
    use crate::bridge::ShellIds;

    let ids = ShellIds::default();
    assert_eq!(ids.next(), 1);
    assert_eq!(ids.next(), 2);
    let ids = ShellIds::seeded(u32::MAX);
    assert_eq!(ids.next(), u32::MAX);
    assert_eq!(ids.next(), 1);
}

#[test]
fn bridge_probe_resets_on_callback_and_ignores_old_generations() {
    use crate::bridge::{Probe, ProbeAction};

    let mut probe = Probe::default();
    assert_eq!(probe.deadline(2000), ProbeAction::Send(0));
    assert_eq!(probe.deadline(4000), ProbeAction::Send(0));
    probe.callback(0);
    assert_eq!(probe.deadline(6000), ProbeAction::Send(0));
    assert_eq!(probe.deadline(8000), ProbeAction::Send(0));
    assert_eq!(
        probe.deadline(10000),
        ProbeAction::Rebuild {
            generation: 1,
            count: 1
        }
    );
    assert_eq!(probe.deadline(12000), ProbeAction::Send(1));
    probe.callback(0);
    assert_eq!(probe.deadline(14000), ProbeAction::Send(1));
    assert_eq!(
        probe.deadline(16000),
        ProbeAction::Rebuild {
            generation: 2,
            count: 2
        }
    );
    assert_eq!(probe.deadline(18000), ProbeAction::Send(2));
    assert_eq!(probe.deadline(20000), ProbeAction::Send(2));
    assert_eq!(probe.deadline(22000), ProbeAction::Fatal { count: 3 });
}

#[test]
fn bridge_probe_expires_rebuilds_outside_the_rolling_window() {
    use crate::bridge::{Probe, ProbeAction};

    let mut probe = Probe::default();
    assert_eq!(probe.deadline(2000), ProbeAction::Send(0));
    assert_eq!(probe.deadline(4000), ProbeAction::Send(0));
    assert_eq!(
        probe.deadline(6000),
        ProbeAction::Rebuild {
            generation: 1,
            count: 1
        }
    );
    assert_eq!(probe.deadline(8000), ProbeAction::Send(1));
    assert_eq!(probe.deadline(10000), ProbeAction::Send(1));
    assert_eq!(
        probe.deadline(12000),
        ProbeAction::Rebuild {
            generation: 2,
            count: 2
        }
    );
    assert_eq!(probe.deadline(62000), ProbeAction::Send(2));
    assert_eq!(probe.deadline(64000), ProbeAction::Send(2));
    assert_eq!(
        probe.deadline(66000),
        ProbeAction::Rebuild {
            generation: 3,
            count: 3
        }
    );
}

#[test]
fn bridge_core_activates_ticks_while_idle_and_quits_explicitly() {
    use crate::core_thread::{CoreEvent, CoreHandle, CoreMsg};
    use banana_ipc::{IpcError, MAX_FRAME_BYTES, Outbound, Sender, UI_ORIGIN, encode_shell_quit};
    use std::{sync::mpsc, time::Duration};

    let timeout = Duration::from_secs(3);
    let (events_tx, events_rx) = mpsc::channel();
    let (ticks_tx, ticks_rx) = mpsc::channel();
    let (core, worker) = CoreHandle::spawn(
        banana_host::HostMode::Demo,
        move |event| events_tx.send(event).is_ok(),
        move |now_ms| {
            let _ = ticks_tx.send(now_ms);
        },
    )
    .unwrap();

    core.window_closed().unwrap();
    crate::bridge::IpcBridge::new().receive(UI_ORIGIN, &"x".repeat(MAX_FRAME_BYTES + 1), &core);
    assert!(matches!(
        events_rx.recv_timeout(timeout),
        Ok(CoreEvent::Deliver(messages)) if matches!(messages.as_slice(), [Outbound::Error { code: IpcError::TooLarge }])
    ));
    core.activate().unwrap();
    assert!(
        matches!(events_rx.recv_timeout(timeout), Ok(CoreEvent::Deliver(messages)) if matches!(messages.as_slice(), [Outbound::Snapshot(_)]))
    );
    assert!(ticks_rx.recv_timeout(timeout).unwrap() >= 250);

    core.send(CoreMsg::Frame(Sender::Ui, encode_shell_quit(1).unwrap()))
        .unwrap();
    assert!(matches!(
        events_rx.recv_timeout(timeout),
        Ok(CoreEvent::Deliver(messages)) if matches!(messages.as_slice(), [Outbound::Error { code: IpcError::SenderMismatch }])
    ));
    core.quit().unwrap();
    assert!(matches!(
        events_rx.recv_timeout(timeout),
        Ok(CoreEvent::Quit)
    ));
    worker.join().unwrap();
}

#[test]
fn bridge_probe_rebuilds_when_the_page_does_not_load_within_the_deadline() {
    use crate::bridge::{Probe, ProbeAction};

    let mut probe = Probe::default();
    // The first load has the long budget, so the short one does not fire.
    probe.expect_load(1000);
    assert_eq!(probe.deadline(2000), ProbeAction::Send(0));
    probe.callback(0);
    assert_eq!(probe.deadline(16000), ProbeAction::Send(0));
    probe.callback(0);
    assert_eq!(probe.deadline(60000), ProbeAction::Send(0));
    probe.callback(0);
    assert_eq!(
        probe.deadline(61000),
        ProbeAction::Rebuild {
            generation: 1,
            count: 1
        }
    );

    // Later loads keep the 15 s budget. A stale load marker never satisfies
    // the new generation.
    probe.expect_load(61000);
    probe.page_loaded(0);
    assert_eq!(probe.deadline(63000), ProbeAction::Send(1));
    probe.callback(1);
    assert_eq!(probe.deadline(75000), ProbeAction::Send(1));
    probe.callback(1);
    assert_eq!(
        probe.deadline(76000),
        ProbeAction::Rebuild {
            generation: 2,
            count: 2
        }
    );

    // A loaded page stops the load clock for good.
    probe.expect_load(76000);
    probe.page_loaded(2);
    assert_eq!(probe.deadline(78000), ProbeAction::Send(2));
    probe.callback(2);
    assert_eq!(probe.deadline(105000), ProbeAction::Send(2));
    probe.callback(2);

    // Load timeouts count toward the rolling rebuild limit.
    probe.expect_load(105000);
    assert_eq!(probe.deadline(120000), ProbeAction::Fatal { count: 3 });
}

#[test]
fn bridge_probe_first_load_finishing_at_40_seconds_never_rebuilds() {
    use crate::bridge::{Probe, ProbeAction};

    let mut probe = Probe::default();
    probe.expect_load(0);
    // A healthy but slow cold start: the probe answers, the page loads at 40 s.
    for now in (2000..40_000).step_by(2000) {
        assert_eq!(probe.deadline(now), ProbeAction::Send(0), "at {now} ms");
        probe.callback(0);
    }
    probe.page_loaded(0);
    for now in (40_000..300_000).step_by(2000) {
        assert_eq!(probe.deadline(now), ProbeAction::Send(0), "at {now} ms");
        probe.callback(0);
    }
}

#[test]
fn bridge_probe_first_load_that_never_finishes_rebuilds_after_the_long_budget() {
    use crate::bridge::{FIRST_LOAD_DEADLINE_MS, PAGE_LOAD_DEADLINE_MS, Probe, ProbeAction};

    assert_eq!(FIRST_LOAD_DEADLINE_MS, 60_000);
    assert_eq!(PAGE_LOAD_DEADLINE_MS, 15_000);
    let mut probe = Probe::default();
    probe.expect_load(0);
    for now in (2000..FIRST_LOAD_DEADLINE_MS).step_by(2000) {
        assert_eq!(probe.deadline(now), ProbeAction::Send(0), "at {now} ms");
        probe.callback(0);
    }
    assert_eq!(
        probe.deadline(FIRST_LOAD_DEADLINE_MS),
        ProbeAction::Rebuild {
            generation: 1,
            count: 1
        }
    );
    // The rebuilt page is back on the short budget.
    probe.expect_load(FIRST_LOAD_DEADLINE_MS);
    assert_eq!(
        probe.deadline(FIRST_LOAD_DEADLINE_MS + PAGE_LOAD_DEADLINE_MS - 1),
        ProbeAction::Send(1)
    );
    probe.callback(1);
    assert_eq!(
        probe.deadline(FIRST_LOAD_DEADLINE_MS + PAGE_LOAD_DEADLINE_MS),
        ProbeAction::Rebuild {
            generation: 2,
            count: 2
        }
    );
}

#[test]
fn bridge_core_quit_returns_err_once_the_core_thread_is_gone() {
    use crate::core_thread::CoreHandle;
    use banana_host::HostMode;

    let (core, worker) = CoreHandle::spawn(HostMode::Demo, |_| true, |_| {}).unwrap();
    assert!(core.quit().is_ok());
    core.shutdown().unwrap();
    worker.join().unwrap();
    // The tray Quit fallback relies on this Err to exit the event loop itself.
    assert!(core.quit().is_err());
    assert!(core.shutdown().is_err());
}

#[test]
fn bridge_core_drops_error_replies_to_shell_frames() {
    use crate::core_thread::{CoreEvent, CoreHandle};
    use banana_host::HostMode;
    use banana_ipc::TrayActionWire;
    use std::{sync::mpsc, time::Duration};

    let timeout = Duration::from_secs(3);
    let (events_tx, events_rx) = mpsc::channel();
    let (core, worker) = CoreHandle::spawn(
        HostMode::Live,
        move |event| events_tx.send(event).is_ok(),
        |_| {},
    )
    .unwrap();

    // Live mode refuses Shell tray actions with NotAllowed. The page must not see it.
    core.tray_action(TrayActionWire::Next).unwrap();
    core.quit().unwrap();
    assert!(matches!(
        events_rx.recv_timeout(timeout),
        Ok(CoreEvent::Quit)
    ));
    worker.join().unwrap();
}

#[test]
fn bridge_core_quits_on_tray_quit_in_demo_mode() {
    use crate::core_thread::{CoreEvent, CoreHandle};
    use banana_host::HostMode;
    use std::{sync::mpsc, time::Duration};

    let (events_tx, events_rx) = mpsc::channel();
    let (core, worker) = CoreHandle::spawn(
        HostMode::Demo,
        move |event| events_tx.send(event).is_ok(),
        |_| {},
    )
    .unwrap();
    core.tray_action(banana_ipc::TrayActionWire::Quit).unwrap();
    assert!(matches!(
        events_rx.recv_timeout(Duration::from_secs(3)),
        Ok(CoreEvent::Quit)
    ));
    worker.join().unwrap();
}

#[test]
fn t_app_data_directory_is_local_app_data_banana_with_a_test_only_override() {
    use std::ffi::OsStr;
    use std::path::Path;

    let local = Path::new("C:\\Users\\x\\AppData\\Local");
    let default = local.join("Banana");
    assert_eq!(app_data_directory(local, None, false), default);
    assert_eq!(app_data_directory(local, None, true), default);
    let custom = OsStr::new("C:\\scratch\\banana-test");
    // Only a test build honours the override.
    assert_eq!(app_data_directory(local, Some(custom), false), default);
    assert_eq!(
        app_data_directory(local, Some(custom), true),
        Path::new("C:\\scratch\\banana-test")
    );
    // A relative override is never trusted.
    for relative in ["data", ".\\data", "..\\data", ""] {
        assert_eq!(
            app_data_directory(local, Some(OsStr::new(relative)), true),
            default,
            "{relative:?}"
        );
    }
    assert_eq!(PREFS_FILE, "prefs.json");
    assert_eq!(LIBRARY_FILE, "library.json");
}

mod settings_wiring {
    use crate::core_thread::{CoreEvent, CoreHandle, CoreMsg};
    use banana_host::HostMode;
    use banana_ipc::{IpcError, Outbound, Sender};
    use banana_store::{Preferences, PrefsBackend, load_prefs};
    use serde_json::{Value, json};
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::Duration;

    const TIMEOUT: Duration = Duration::from_secs(3);

    type Bytes = Arc<Mutex<Option<Vec<u8>>>>;

    /// A backend two cores can share, like one prefs file across a restart.
    #[derive(Clone, Default)]
    struct SharedBackend(Bytes);

    impl PrefsBackend for SharedBackend {
        fn read(&self) -> std::io::Result<Option<Vec<u8>>> {
            Ok(self.0.lock().unwrap().clone())
        }
        fn write_atomic(&mut self, bytes: &[u8]) -> std::io::Result<()> {
            *self.0.lock().unwrap() = Some(bytes.to_vec());
            Ok(())
        }
    }

    struct FailingWrites;

    impl PrefsBackend for FailingWrites {
        fn read(&self) -> std::io::Result<Option<Vec<u8>>> {
            Ok(None)
        }
        fn write_atomic(&mut self, _: &[u8]) -> std::io::Result<()> {
            Err(std::io::Error::other("disk full"))
        }
    }

    fn ui_frame(op: &str, payload: Value) -> CoreMsg {
        let body = serde_json::to_vec(
            &json!({"v": 1, "id": 9, "sender": "ui", "op": op, "payload": payload}),
        )
        .unwrap();
        let mut frame = u32::try_from(body.len()).unwrap().to_le_bytes().to_vec();
        frame.extend_from_slice(&body);
        CoreMsg::Frame(Sender::Ui, frame)
    }

    fn start(
        prefs: Preferences,
        store: Box<dyn PrefsBackend + Send>,
    ) -> (
        CoreHandle,
        std::thread::JoinHandle<()>,
        mpsc::Receiver<CoreEvent>,
    ) {
        let (tx, rx) = mpsc::channel();
        let (core, worker) = CoreHandle::spawn_with_prefs(
            HostMode::Demo,
            prefs,
            store,
            move |event| tx.send(event).is_ok(),
            |_| {},
        )
        .unwrap();
        (core, worker, rx)
    }

    /// The settings payload of the next delivery, skipping nothing: it must be one.
    fn next_settings(events: &mpsc::Receiver<CoreEvent>) -> Value {
        match events.recv_timeout(TIMEOUT) {
            Ok(CoreEvent::Deliver(messages)) => match messages.as_slice() {
                [message @ Outbound::Settings(_)] => {
                    let frame = banana_ipc::encode(message).unwrap();
                    let value: Value = serde_json::from_slice(&frame[4..]).unwrap();
                    assert_eq!(value["op"], "settings");
                    value["payload"].clone()
                }
                other => panic!("expected settings, got {other:?}"),
            },
            other => panic!("expected a delivery, got {other:?}"),
        }
    }

    #[test]
    fn loaded_preferences_reach_the_page_and_are_not_written_back() {
        let store = SharedBackend::default();
        let loaded = Preferences {
            close_to_tray: false,
            media_keys: false,
            ..Preferences::default()
        };
        let (core, worker, events) = start(loaded, Box::new(store.clone()));
        core.send(ui_frame("requestSettings", json!({}))).unwrap();
        let settings = next_settings(&events);
        assert_eq!(settings["keepInTray"], false);
        assert_eq!(settings["mediaKeys"], false);
        // Asking neither saves nor tells the main thread anything.
        core.shutdown().unwrap();
        worker.join().unwrap();
        assert!(events.try_recv().is_err());
        assert_eq!(store.read().unwrap(), None);
    }

    #[test]
    fn set_setting_answers_tells_the_main_thread_and_persists_across_a_restart() {
        let store = SharedBackend::default();
        let (core, worker, events) = start(Preferences::default(), Box::new(store.clone()));

        core.send(ui_frame(
            "setSetting",
            json!({"key": "mediaKeys", "value": false}),
        ))
        .unwrap();
        let settings = next_settings(&events);
        assert_eq!(
            (
                settings["keepInTray"].clone(),
                settings["mediaKeys"].clone()
            ),
            (true.into(), false.into())
        );
        assert!(matches!(
            events.recv_timeout(TIMEOUT),
            Ok(CoreEvent::Settings {
                keep_in_tray: true,
                media_keys: false
            })
        ));

        core.send(ui_frame(
            "setSetting",
            json!({"key": "keepInTray", "value": false}),
        ))
        .unwrap();
        assert_eq!(next_settings(&events)["keepInTray"], false);
        assert!(matches!(
            events.recv_timeout(TIMEOUT),
            Ok(CoreEvent::Settings {
                keep_in_tray: false,
                media_keys: false
            })
        ));

        // The same value again: an answer, no event, no second write.
        core.send(ui_frame(
            "setSetting",
            json!({"key": "keepInTray", "value": false}),
        ))
        .unwrap();
        assert_eq!(next_settings(&events)["keepInTray"], false);

        core.shutdown().unwrap();
        worker.join().unwrap();
        assert!(events.try_recv().is_err());
        // A dead core refuses the quit request, which the tray falls back from.
        assert!(core.quit().is_err());

        // "Restart": a new core loads what the first one wrote.
        let (restored, warning) = load_prefs(&store);
        assert_eq!(warning, None);
        assert!(!restored.close_to_tray && !restored.media_keys);
        let (core, worker, events) = start(restored, Box::new(store.clone()));
        core.send(ui_frame("requestSettings", json!({}))).unwrap();
        let settings = next_settings(&events);
        assert_eq!(
            (
                settings["keepInTray"].clone(),
                settings["mediaKeys"].clone()
            ),
            (false.into(), false.into())
        );
        core.shutdown().unwrap();
        worker.join().unwrap();
    }

    #[test]
    fn a_failed_write_still_applies_and_tells_the_page_once() {
        let (core, worker, events) = start(Preferences::default(), Box::new(FailingWrites));
        core.send(ui_frame(
            "setSetting",
            json!({"key": "keepInTray", "value": false}),
        ))
        .unwrap();
        assert_eq!(next_settings(&events)["keepInTray"], false);
        // The value applies for this run: the main thread hears it first.
        assert!(matches!(
            events.recv_timeout(TIMEOUT),
            Ok(CoreEvent::Settings {
                keep_in_tray: false,
                media_keys: true
            })
        ));
        match events.recv_timeout(TIMEOUT) {
            Ok(CoreEvent::Deliver(messages)) => {
                assert!(matches!(
                    messages.as_slice(),
                    [Outbound::SettingsSaveFailed]
                ));
            }
            other => panic!("expected the save-failed notice, got {other:?}"),
        }
        // And the host still answers with the applied value.
        core.send(ui_frame("requestSettings", json!({}))).unwrap();
        assert_eq!(next_settings(&events)["keepInTray"], false);
        core.shutdown().unwrap();
        worker.join().unwrap();
        assert!(events.try_recv().is_err());
    }

    #[test]
    fn locked_keys_and_non_ui_senders_change_nothing() {
        let store = SharedBackend::default();
        let (core, worker, events) = start(Preferences::default(), Box::new(store.clone()));
        core.send(ui_frame(
            "setSetting",
            json!({"key": "openAtStartup", "value": true}),
        ))
        .unwrap();
        assert!(matches!(
            events.recv_timeout(TIMEOUT),
            Ok(CoreEvent::Deliver(messages))
                if matches!(messages.as_slice(), [Outbound::Error { code: IpcError::Schema }])
        ));
        // A Shell frame may not set settings either (its errors are not shown).
        let body = serde_json::to_vec(
            &json!({"v": 1, "id": 3, "sender": "shell", "op": "setSetting",
            "payload": {"key": "keepInTray", "value": false}}),
        )
        .unwrap();
        let mut frame = u32::try_from(body.len()).unwrap().to_le_bytes().to_vec();
        frame.extend_from_slice(&body);
        core.send(CoreMsg::Frame(Sender::Shell, frame)).unwrap();
        core.shutdown().unwrap();
        worker.join().unwrap();
        assert!(events.try_recv().is_err());
        assert_eq!(store.read().unwrap(), None);
    }
}
