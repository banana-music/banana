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
    for (name, source) in RUNTIME_SOURCES {
        assert!(
            !formats_with_debug(runtime(source)),
            "{name} formats a value with Debug"
        );
    }
}

/// The runtime source of the worker, each of its modules, and the engine.
const RUNTIME_SOURCES: [(&str, &str); 26] = [
    ("worker.rs", include_str!("../../worker.rs")),
    ("worker/art.rs", include_str!("../art.rs")),
    ("worker/artist.rs", include_str!("../artist.rs")),
    ("worker/artist_play.rs", include_str!("../artist_play.rs")),
    ("worker/browse.rs", include_str!("../browse.rs")),
    ("worker/browse_jobs.rs", include_str!("../browse_jobs.rs")),
    ("worker/browse_pages.rs", include_str!("../browse_pages.rs")),
    ("worker/browse_state.rs", include_str!("../browse_state.rs")),
    ("worker/writes.rs", include_str!("../writes.rs")),
    ("worker/helper.rs", include_str!("../helper.rs")),
    ("worker/hires.rs", include_str!("../hires.rs")),
    ("worker/listen.rs", include_str!("../listen.rs")),
    ("worker/lyrics.rs", include_str!("../lyrics.rs")),
    ("worker/mix.rs", include_str!("../mix.rs")),
    ("worker/motion.rs", include_str!("../motion.rs")),
    ("worker/moved.rs", include_str!("../moved.rs")),
    ("worker/page_art.rs", include_str!("../page_art.rs")),
    (
        "worker/playlist_counts.rs",
        include_str!("../playlist_counts.rs"),
    ),
    (
        "worker/playlist_order.rs",
        include_str!("../playlist_order.rs"),
    ),
    ("worker/queue_art.rs", include_str!("../queue_art.rs")),
    ("worker/refresh.rs", include_str!("../refresh.rs")),
    ("worker/rest.rs", include_str!("../rest.rs")),
    ("worker/settle.rs", include_str!("../settle.rs")),
    ("worker/station.rs", include_str!("../station.rs")),
    ("worker/storefront.rs", include_str!("../storefront.rs")),
    ("engine.rs", include_str!("../../engine.rs")),
];

/// A source without its test module. Only a test module at the top level ends the runtime code: a `#[cfg(test)]` field
/// or statement inside it does not.
fn runtime(source: &str) -> &str {
    let mut at = 0;
    let mut lines = source.split_inclusive('\n').peekable();
    while let Some(line) = lines.next() {
        if line.trim_end() == "#[cfg(test)]"
            && lines.peek().is_some_and(|next| next.starts_with("mod "))
        {
            return &source[..at];
        }
        at += line.len();
    }
    source
}

/// A new worker module is scanned too: every `.rs` file beside `tests.rs` is in [`RUNTIME_SOURCES`].
#[test]
fn the_debug_scan_reads_every_worker_module() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/apple/worker");
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if name.ends_with(".rs") && name != "tests.rs" {
            found.push(format!("worker/{name}"));
        }
    }
    assert!(!found.is_empty());
    for name in &found {
        assert!(
            RUNTIME_SOURCES.iter().any(|(known, _)| known == name),
            "{name} is not in the Debug scan"
        );
    }
    // Each listed source is cut only at its test module, so the whole runtime part is read.
    for (name, source) in RUNTIME_SOURCES {
        let rest = &source[runtime(source).len()..];
        assert!(
            rest.is_empty() || rest.starts_with("#[cfg(test)]"),
            "{name}"
        );
        assert!(
            !runtime(source).contains("\nmod tests"),
            "{name} keeps a test module in its runtime part"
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
