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

    assert!(meta_csp.contains("script-src 'sha256-lLFP5UdVlVNndSYAOmKCXMD+YPT1zwFUSLF5TXwRX4w='"));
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
    probe.expect_load(1000);
    assert_eq!(probe.deadline(2000), ProbeAction::Send(0));
    probe.callback(0);
    assert_eq!(probe.deadline(14000), ProbeAction::Send(0));
    probe.callback(0);
    assert_eq!(
        probe.deadline(16000),
        ProbeAction::Rebuild {
            generation: 1,
            count: 1
        }
    );

    // A stale load marker never satisfies the new generation.
    probe.expect_load(16000);
    probe.page_loaded(0);
    assert_eq!(probe.deadline(18000), ProbeAction::Send(1));
    probe.callback(1);
    assert_eq!(
        probe.deadline(31000),
        ProbeAction::Rebuild {
            generation: 2,
            count: 2
        }
    );

    // A loaded page stops the load clock for good.
    probe.expect_load(31000);
    probe.page_loaded(2);
    assert_eq!(probe.deadline(33000), ProbeAction::Send(2));
    probe.callback(2);
    assert_eq!(probe.deadline(60000), ProbeAction::Send(2));
    probe.callback(2);

    // Load timeouts count toward the rolling rebuild limit.
    probe.expect_load(60000);
    assert_eq!(probe.deadline(75000), ProbeAction::Fatal { count: 3 });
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
