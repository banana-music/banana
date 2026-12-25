//! The `banana-musickit-token` importer from the outside. These tests only send input that the importer must refuse before it
//! touches Credential Manager, so they can never replace a token stored on this PC.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use std::io::Write;
use std::process::{Command, Output, Stdio};

fn run(args: &[&str], stdin: &[u8]) -> Output {
    // The spawn rule (banana-desktop main.rs) covers tests too. Off Windows there are no pipe ends to protect.
    #[cfg(windows)]
    let spawn_guard = banana_win32::spawn_guard();
    let mut child = Command::new(env!("CARGO_BIN_EXE_banana-musickit-token"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("importer starts");
    #[cfg(windows)]
    drop(spawn_guard);
    // The importer stops reading at its limit, so a long write may hit a closed pipe: that is expected.
    let _ = child.stdin.take().expect("stdin").write_all(stdin);
    child.wait_with_output().expect("importer ends")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn unknown_arguments_print_usage_and_store_nothing() {
    for args in [
        &["--token", "x"][..],
        &["extra"][..],
        &["--remove", "now"][..],
    ] {
        let out = run(args, b"");
        assert_eq!(out.status.code(), Some(64), "{args:?}");
        assert!(out.stdout.is_empty());
        assert!(text(&out.stderr).contains("usage:"));
    }
}

#[test]
fn a_refused_token_is_not_echoed_and_the_exit_code_says_so() {
    // A well-formed token that expired long ago: refused by the check, before any store call.
    let b64 = |v: &str| URL_SAFE_NO_PAD.encode(v);
    let expired = format!(
        "{}.{}.c2lnbmF0dXJl",
        b64(r#"{"alg":"ES256","kid":"KEY1234567"}"#),
        b64(r#"{"iss":"TEAM123456","iat":1000,"exp":2000}"#)
    );
    let out = run(&[], format!("{expired}\n").as_bytes());
    assert_eq!(out.status.code(), Some(2));
    assert!(
        out.stdout.is_empty(),
        "nothing on stdout when nothing was stored"
    );
    let err = text(&out.stderr);
    assert!(
        err.starts_with("banana-musickit-token: not stored:"),
        "{err}"
    );
    for part in expired.split('.') {
        assert!(!err.contains(part), "stderr carries token text");
    }
}

#[test]
fn empty_and_oversized_input_are_refused() {
    let out = run(&[], b"\r\n");
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("no token came in"));
    let out = run(&[], &vec![b'a'; 64 * 1024]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("longer than any developer token"));
    assert!(out.stdout.is_empty());
}
