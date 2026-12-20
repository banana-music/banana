use super::*;

/// W9: the helper's diagnostics go to the local log after a failure, each line once, and never into an event.
#[test]
fn diagnostics_reach_only_the_local_log_after_a_failure() {
    let mut rig = new_rig(&[]);
    *rig.diagnostics.lock().unwrap() = vec!["apple-helper: one".into(), "apple-helper: two".into()];
    // Nothing is read while the helper is fine.
    let out = rig.send(WorkerMsg::Notice(Notice::Status(Status::Ready)));
    assert!(logs(&out).is_empty());
    let out = rig.send(WorkerMsg::Notice(Notice::Status(Status::Recovering)));
    assert_eq!(logs(&out), ["apple-helper: one", "apple-helper: two"]);
    rig.diagnostics
        .lock()
        .unwrap()
        .push("apple-helper: three".into());
    let out = rig.send(WorkerMsg::Notice(Notice::Status(Status::Unavailable(
        Why::HelperFailing,
    ))));
    assert_eq!(logs(&out), ["apple-helper: three"]);
    for event in events(&out) {
        assert!(!format!("{event:?}").contains("apple-helper"), "{event:?}");
    }
}

#[test]
fn diagnostics_lines_are_logged_once_as_the_ring_moves_on() {
    let s = |v: &[&str]| v.iter().map(|l| (*l).to_owned()).collect::<Vec<_>>();
    assert_eq!(unseen(&s(&[]), &s(&["a", "b"])), s(&["a", "b"]));
    assert_eq!(unseen(&s(&["a", "b"]), &s(&["a", "b", "c"])), s(&["c"]));
    assert_eq!(
        unseen(&s(&["a", "b", "c"]), &s(&["b", "c", "d"])),
        s(&["d"])
    );
    assert_eq!(unseen(&s(&["a"]), &s(&["x", "y"])), s(&["x", "y"]));
    assert!(unseen(&s(&["a", "b"]), &s(&["a", "b"])).is_empty());
}

/// Security (S3 Low 3): a forwarded notice can carry response data. Only names and codes reach the log.
#[test]
fn a_forwarded_notice_never_reaches_the_log_with_its_content() {
    const SECRET: &str = "eyJhbGciOiJFUzI1NiJ9.private-response-data";
    let mut rig = new_rig(&[]);
    let mut out = rig.send(notice(Event::ApiResult(ApiResult {
        ok: true,
        status: Some(200),
        data: Some(json!({"token": SECRET})),
        code: None,
    })));
    out.extend(rig.send(notice(Event::Error(HelperError {
        code: ErrorCode::ResponseFiltered,
        message: SECRET.into(),
    }))));
    for line in logs(&out) {
        assert!(!line.contains("eyJ") && !line.contains("private"), "{line}");
    }
    // The source never formats a value with Debug into a log line.
    for (name, source) in [
        ("worker.rs", include_str!("../../worker.rs")),
        ("engine.rs", include_str!("../../engine.rs")),
    ] {
        let runtime = source.split("#[cfg(test)]").next().unwrap_or(source);
        assert!(
            !formats_with_debug(runtime),
            "{name} formats a value with Debug"
        );
    }
}

/// Plain and pretty Debug formatting, with or without a name before the colon.
fn formats_with_debug(source: &str) -> bool {
    source.contains(":?}") || source.contains(":#?}")
}

/// Security (16597d4): the Debug scan also catches the pretty form.
#[test]
fn the_debug_scan_catches_plain_and_pretty_debug() {
    for planted in ["{x:?}", "{:?}", "{x:#?}", "{:#?}"] {
        let planted = format!("format!(\"{planted}\", x)");
        assert!(formats_with_debug(&planted), "{planted}");
    }
    assert!(!formats_with_debug("format!(\"{x}\", x)"));
}
