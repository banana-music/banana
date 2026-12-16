use crate::OsError;
use crate::diagnostics::{DiagnosticsBuilder, REDACTED};
use crate::instance::{InstanceGuard, InstanceOutcome, MockInstanceGuard};
use crate::media::{
    CHROMIUM_DISABLE_MEDIA_FEATURES, CloseOutcome, KeyDeduper, MediaControls, MediaKey,
    MediaPlayback, MockMediaControls, NowPlayingMeta, TrayAction, on_window_close,
};
use banana_core::account::{AccountScoped, WipeReason};
use banana_core::secret::Secret;
use banana_core::track::PlainText;
use std::sync::{Mutex, mpsc};

static MEDIA_TEST_LOCK: Mutex<()> = Mutex::new(());

fn meta() -> NowPlayingMeta {
    NowPlayingMeta {
        title: PlainText::sanitize("Harbor"),
        artist: PlainText::sanitize("North Hall"),
        album: Some(PlainText::sanitize("Shoreline")),
        duration_ms: Some(188_000),
    }
}

#[test]
fn mock_media_controls_accept_one_handler_and_deliver_presses() {
    let _guard = MEDIA_TEST_LOCK
        .lock()
        .unwrap_or_else(|err| err.into_inner());
    let mut controls = MockMediaControls::default();
    assert!(controls.metadata.is_none());
    assert!(controls.playback.is_none());
    let (tx, rx) = mpsc::channel::<MediaKey>();
    controls
        .attach(Box::new(move |key| {
            let _ = tx.send(key);
        }))
        .expect("first attach works");
    assert_eq!(
        controls.attach(Box::new(|_| {})).unwrap_err(),
        OsError::DuplicateHandler
    );
    controls.press(MediaKey::Next, 0);
    controls.press(MediaKey::Play, 10);
    assert_eq!(rx.try_recv().expect("key delivered"), MediaKey::Next);
    assert_eq!(rx.try_recv().expect("key delivered"), MediaKey::Play);
    assert!(rx.try_recv().is_err());

    controls
        .set_metadata(Some(&meta()))
        .expect("set metadata works");
    controls
        .set_playback(MediaPlayback::Playing { position_ms: 42 })
        .expect("set playback works");
    assert_eq!(controls.metadata, Some(meta()));
    assert_eq!(
        controls.playback,
        Some(MediaPlayback::Playing { position_ms: 42 })
    );

    let shown = format!("{controls:?}");
    assert!(shown.contains("MockMediaControls"));
    assert!(!shown.contains("handler: Some"));

    controls.wipe_account_state(WipeReason::SignOut);
    assert!(controls.metadata.is_none());
    assert!(controls.playback.is_none());

    controls.detach();
    controls.press(MediaKey::Stop, 20);
    assert!(rx.try_recv().is_err());
    controls
        .attach(Box::new(|_| {}))
        .expect("attach works again after detach");
    assert!(controls.attach(Box::new(|_| {})).is_err());
    controls.detach();
}

#[test]
fn mock_media_controls_enforce_one_handler_across_instances() {
    let _guard = MEDIA_TEST_LOCK
        .lock()
        .unwrap_or_else(|err| err.into_inner());
    let mut first = MockMediaControls::default();
    let mut second = MockMediaControls::default();
    first.attach(Box::new(|_| {})).expect("first attach works");
    assert_eq!(
        second.attach(Box::new(|_| {})).unwrap_err(),
        OsError::DuplicateHandler
    );
    first.detach();
    second
        .attach(Box::new(|_| {}))
        .expect("attach works after detach");

    let mut third = MockMediaControls::default();
    assert_eq!(
        third.attach(Box::new(|_| {})).unwrap_err(),
        OsError::DuplicateHandler
    );
    drop(second);
    third
        .attach(Box::new(|_| {}))
        .expect("attach works after the owner is dropped");

    let mut fourth = MockMediaControls::default();
    assert_eq!(
        fourth.attach(Box::new(|_| {})).unwrap_err(),
        OsError::DuplicateHandler
    );
    drop(first);
    assert_eq!(
        fourth.attach(Box::new(|_| {})).unwrap_err(),
        OsError::DuplicateHandler,
        "dropping an already detached instance must not release the slot"
    );
    third.detach();
    fourth
        .attach(Box::new(|_| {}))
        .expect("attach works after the owner detaches");
    fourth.detach();
}

#[test]
fn mock_media_handler_ownership_crosses_threads() {
    let _guard = MEDIA_TEST_LOCK
        .lock()
        .unwrap_or_else(|err| err.into_inner());
    let mut owner = MockMediaControls::default();
    owner.attach(Box::new(|_| {})).unwrap();

    std::thread::spawn(move || {
        let mut other = MockMediaControls::default();
        assert_eq!(
            other.attach(Box::new(|_| {})),
            Err(OsError::DuplicateHandler)
        );
        drop(owner);
        other.attach(Box::new(|_| {})).unwrap();
        other.detach();
    })
    .join()
    .unwrap();

    let mut controls = MockMediaControls::default();
    controls.attach(Box::new(|_| {})).unwrap();
    controls.detach();
}

#[test]
fn key_deduper_default_window_is_250ms_per_key() {
    let mut deduper = KeyDeduper::default();
    assert_eq!(deduper.window_ms, 250);
    assert!(deduper.accept(MediaKey::Play, 1_000));
    assert!(!deduper.accept(MediaKey::Play, 1_100));
    assert!(!deduper.accept(MediaKey::Play, 1_249));
    assert!(deduper.accept(MediaKey::Play, 1_250));
    assert!(deduper.accept(MediaKey::Next, 1_251));
    assert!(!deduper.accept(MediaKey::Next, 1_300));
    assert!(deduper.accept(MediaKey::Pause, 1_260));
    assert!(deduper.accept(MediaKey::Toggle, 1_260));
    assert!(deduper.accept(MediaKey::Previous, 1_260));
    assert!(deduper.accept(MediaKey::Stop, 1_260));
    // A backwards timestamp inside the window is a repeat.
    assert!(!deduper.accept(MediaKey::Play, 1_200));
}

#[test]
fn chromium_flag_disables_builtin_media_handling() {
    assert_eq!(
        CHROMIUM_DISABLE_MEDIA_FEATURES,
        "HardwareMediaKeyHandling,MediaSessionService"
    );
}

#[test]
fn single_instance_guard_forwards_second_instance() {
    let mut first = MockInstanceGuard;
    let mut second = MockInstanceGuard;
    assert_eq!(
        first.acquire("banana.test.orca.instance-a").expect("works"),
        InstanceOutcome::Primary
    );
    assert_eq!(
        second
            .acquire("banana.test.orca.instance-a")
            .expect("works"),
        InstanceOutcome::ForwardedToPrimary
    );
    let mut other = MockInstanceGuard;
    assert_eq!(
        other.acquire("banana.test.orca.instance-b").expect("works"),
        InstanceOutcome::Primary
    );
}

#[test]
fn close_to_tray_and_tray_actions_follow_config() {
    assert_eq!(on_window_close(true), CloseOutcome::HideToTray);
    assert_eq!(on_window_close(false), CloseOutcome::EndSession);
    let actions = [
        TrayAction::ShowWindow,
        TrayAction::PlayPause,
        TrayAction::Next,
        TrayAction::Previous,
        TrayAction::Quit,
    ];
    assert_eq!(actions.len(), 5);
    assert_ne!(TrayAction::Quit, TrayAction::PlayPause);
}

#[test]
fn diagnostics_keep_ordinary_content_and_redact_registered_secrets() {
    let mut builder = DiagnosticsBuilder::new();
    builder.register_secret(&Secret::new("s3cr3t!Value#42".to_owned()));
    builder.register_secret(&Secret::new(String::new()));
    builder.section("build", "version 0.1.0, error category network, step 2");
    builder.section(
        "auth",
        "credential was s3cr3t!Value#42 and also s3cr3t!Value#42 twice",
    );
    let bundle = builder.build().expect("bundle builds");
    assert!(
        bundle
            .text
            .contains("version 0.1.0, error category network, step 2")
    );
    assert!(bundle.text.contains("[auth]"));
    assert!(!bundle.text.contains("s3cr3t!Value#42"));
    assert!(bundle.text.contains(REDACTED));
}

#[test]
fn diagnostics_redact_jwt_bearer_email_paths_and_long_runs() {
    let jwt = "eyJhbGciOiJFUzI1NiIsImtpZCI6IksifQ.eyJpc3MiOiJURUFNMTIzIn0.c2lnbmF0dXJlLWFwcGxl";
    assert!(jwt.len() >= 40);
    let hex_run = "0123456789abcdef0123456789abcdef";
    let b64_run = "QWxhZGRpbjpvcGVuIHNlc2FtZSBhbmQgbW9yZQ==";
    let body = format!(
        "jwt {jwt}\nauth Bearer abcDEF123-._xyz here\nmail listener@example.com now\npath C:\\Users\\alice\\AppData\\Roaming\\banana\\prefs.json and /home/bob/.config/banana\nhex {hex_run}\nb64 {b64_run}\nversion 1.2.3 ok"
    );
    let mut builder = DiagnosticsBuilder::new();
    builder.section("report", &body);
    let shown = format!("{builder:?}");
    assert!(!shown.contains("s3cr3t"));
    let bundle = builder.build().expect("bundle builds");
    let text = bundle.text;

    assert!(!text.contains(jwt));
    assert!(!text.contains("abcDEF123-._xyz"));
    assert!(text.contains("Bearer [REDACTED]"));
    assert!(!text.contains("listener@example.com"));
    assert!(!text.contains("alice"));
    assert!(!text.contains("bob"));
    assert!(
        text.contains("prefs.json"),
        "only the user name part of the path is removed"
    );
    assert!(!text.contains(hex_run));
    assert!(!text.contains(b64_run));
    assert!(text.contains("version 1.2.3 ok"));
    assert!(text.contains("jwt [REDACTED]"));
}

#[test]
fn diagnostics_redact_trailing_email_period_and_unicode_profile_paths() {
    let mut builder = DiagnosticsBuilder::new();
    builder.section("contacts", "mail user@example.com. and keep this sentence.");
    builder.section(
        "profiles",
        "win D:\\Users\\Łukasz Kowalski\\AppData\\Roaming\\Banana\nunix /home/Jan Nowak/.config/banana\n",
    );
    let bundle = builder.build().expect("bundle builds");
    let text = bundle.text;
    assert!(text.contains("mail [REDACTED]. and keep this sentence."));
    assert!(!text.contains("user@example.com"));
    assert!(text.contains("[REDACTED]\\AppData\\Roaming\\Banana"));
    assert!(!text.contains("Łukasz"));
    assert!(!text.contains("Kowalski"));
    assert!(text.contains("[REDACTED]/.config/banana"));
    assert!(!text.contains("Jan Nowak"));
    assert!(!text.contains("Nowak"));
}

#[test]
fn diagnostics_redact_complete_terminal_profile_names() {
    let mut builder = DiagnosticsBuilder::new();
    builder.section(
        "profiles",
        concat!(
            "root C:\\Users\\Jan Kowalski\n",
            r#"quoted "D:\Users\Zażółć Gęśl\" and keep this"#,
            "\n",
            r#"quoted "D:\Users\Zoë d'Arcy" and keep this"#,
            "\n",
            "child E:/Users/Artur Zieliński/AppData/preferences.json\n",
            "unix /home/Marie Curie",
        ),
    );
    assert_eq!(
        builder.build().unwrap().text,
        concat!(
            "[profiles]\n",
            "root [REDACTED]\n",
            r#"quoted "[REDACTED]\" and keep this"#,
            "\n",
            r#"quoted "[REDACTED]" and keep this"#,
            "\n",
            "child [REDACTED]/AppData/preferences.json\n",
            "unix [REDACTED]\n\n",
        )
    );
}

#[test]
fn diagnostics_redact_single_quoted_profile_names_with_internal_apostrophes() {
    let mut builder = DiagnosticsBuilder::new();
    builder.section(
        "profiles",
        concat!(
            "single 'D:\\Users\\Zoë d'Arcy' and keep this\n",
            "child 'D:\\Users\\Zoë d'Arcy\\AppData\\Roaming\\Banana'\n",
            "unix '/home/Sean O'Connor/.config/banana'\n",
            "eof 'D:\\Users\\O'Connor'",
        ),
    );
    let text = builder.build().expect("bundle builds").text;
    assert!(!text.contains("Arcy"), "leaked in: {text}");
    assert!(!text.contains("Connor"), "leaked in: {text}");
    assert_eq!(
        text,
        concat!(
            "[profiles]\n",
            "single '[REDACTED]' and keep this\n",
            "child '[REDACTED]\\AppData\\Roaming\\Banana'\n",
            "unix '[REDACTED]/.config/banana'\n",
            "eof '[REDACTED]'\n\n",
        )
    );
}

#[test]
fn diagnostics_fail_closed_when_a_secret_would_survive() {
    let mut builder = DiagnosticsBuilder::new();
    builder.register_secret(&Secret::new("REDACTED".to_owned()));
    builder.section("note", "a value that leaves its own name behind: REDACTED");
    let result = builder.build();
    assert!(matches!(result, Err(OsError::SecretInDiagnostics)));
    assert_eq!(
        OsError::SecretInDiagnostics.to_string(),
        "diagnostics still contain a secret"
    );
    assert_eq!(
        OsError::DuplicateHandler.to_string(),
        "a media key handler is already attached"
    );
    assert_eq!(
        OsError::Unavailable.to_string(),
        "platform integration unavailable"
    );
    assert_eq!(
        OsError::AlreadyRunning.to_string(),
        "another instance is running"
    );
}
