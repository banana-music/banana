use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use crate::{
    CallbackListener, SOUNDCLOUD_CALLBACK_PREFIX, delete_empty_key, extract_callback_arg,
    is_soundcloud_callback, read_url_protocol_command, register_url_protocol,
    send_callback_to_primary,
};

#[test]
fn protocol_registration_writes_and_reads_throwaway_hkcu_key() {
    let base = format!(r"Software\BananaTestProtocol_{}", std::process::id());
    let exe = Path::new(r"C:\Program Files\Banana\banana.exe");
    register_url_protocol(&base, exe).expect("protocol registration writes throwaway key");
    let command = read_url_protocol_command(&base)
        .expect("read protocol command")
        .expect("command exists");
    assert_eq!(command, r#""C:\Program Files\Banana\banana.exe" "%1""#);

    let _ = delete_empty_key(&format!(r"{base}\shell\open\command"));
    let _ = delete_empty_key(&format!(r"{base}\shell\open"));
    let _ = delete_empty_key(&format!(r"{base}\shell"));
    let _ = delete_empty_key(&base);
}

#[test]
fn callback_pipe_delivers_valid_soundcloud_callback_and_rejects_others() {
    let app_id = format!("test-cb-{}", std::process::id());
    let (tx, rx) = mpsc::channel();
    let listener = CallbackListener::start(&app_id, move |url| {
        let _ = tx.send(url);
    })
    .expect("start callback listener");

    assert!(!send_callback_to_primary(
        &app_id,
        "https://example.com/?code=1"
    ));
    assert!(!send_callback_to_primary(
        &app_id,
        "banana://other/callback?code=1"
    ));

    let valid = format!("{SOUNDCLOUD_CALLBACK_PREFIX}code=abc&state=xyz");
    assert!(is_soundcloud_callback(&valid));
    assert!(send_callback_to_primary(&app_id, &valid));
    let received = rx
        .recv_timeout(Duration::from_secs(2))
        .expect("callback arrives on primary listener");
    assert_eq!(received, valid);

    drop(listener);
}

#[test]
fn extract_callback_arg_skips_program_name_and_non_callbacks() {
    let args = vec![
        "banana.exe".to_owned(),
        "--ignored".to_owned(),
        "banana://soundcloud/callback?code=123&state=456".to_owned(),
    ];
    assert_eq!(
        extract_callback_arg(args).as_deref(),
        Some("banana://soundcloud/callback?code=123&state=456")
    );
}
