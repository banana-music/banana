//! Tests for the Apple worker. The helper is two stand-ins: a port that records the engine's commands, and a catalog link
//! that answers `apiRequest`s from canned, synthetic JSON. Art comes from a fetcher that returns a tiny PNG.

use super::*;
use crate::apple::catalog::{HelperLink, LinkRecv};
use banana_apple::art::ArtError;
use banana_apple::machine::UnavailableReason as Why;
use banana_apple::protocol::{
    ApiResult, AuthStatus, Command, ErrorCode, HelperError, ParamValue, Received, RestoreTarget,
    TrackInfo,
};
use banana_apple::supervisor::CommandError;
use banana_core::ids::TrackIdentity;
use banana_core::player::{
    PlayerCommand, PlayerReport, PlayerWindow, UnavailableReason, WindowSlot,
};
use banana_core::track::{PlainText, TrackMeta};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, mpsc};

#[derive(Clone, Default)]
struct Port(Arc<Mutex<Vec<String>>>);

impl Port {
    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
}

impl HelperPort for Port {
    fn send(&mut self, command: &Command) -> Result<u32, CommandError> {
        self.0.lock().unwrap().push(command.op().to_owned());
        Ok(1)
    }
    fn set_restore_target(&mut self, _: Option<RestoreTarget>) -> Result<(), CommandError> {
        Ok(())
    }
    fn retry(&mut self) {}
}

/// How the fake catalog answers.
#[derive(Default)]
struct Answers {
    sent: Vec<String>,
    inbox: VecDeque<Notice>,
    next_id: u32,
    storefront_status: Option<u16>,
    /// The first this many storefront reads answer 429.
    storefront_limited: u32,
    search_status: Option<u16>,
    /// Catalog ids the storefront has.
    playable: Vec<&'static str>,
    /// Library song ids, in API order, and the status of a library read when it fails.
    library: Vec<&'static str>,
    library_status: Option<u16>,
}

#[derive(Clone, Default)]
struct Link(Arc<Mutex<Answers>>);

fn song(id: &str) -> Value {
    json!({"id": id, "type": "songs", "attributes": {
        "name": format!("Song {id}"), "artistName": "Artist", "playParams": {"id": id, "kind": "song"}}})
}

fn answer(id: u32, status: Option<u16>, data: Value) -> Notice {
    let ok = status.is_none();
    Notice::Event(Received {
        event: Event::ApiResult(ApiResult {
            ok,
            status: Some(status.unwrap_or(200)),
            data: ok.then_some(data),
            code: None,
        }),
        reply_to: Some(id),
    })
}

impl HelperLink for Link {
    fn send(&self, command: &Command) -> Result<u32, CommandError> {
        let mut a = self.0.lock().unwrap();
        a.next_id += 1;
        let id = a.next_id;
        let Command::ApiRequest { path, params } = command else {
            panic!("only catalog reads go through the link");
        };
        a.sent.push(path.clone());
        let notice = if path == "/v1/me/storefront" {
            let status = if a.storefront_limited > 0 {
                a.storefront_limited -= 1;
                Some(429)
            } else {
                a.storefront_status
            };
            answer(
                id,
                status,
                json!({"data": [{"id": "us", "type": "storefronts"}]}),
            )
        } else if path == "/v1/me/library/songs" {
            let items: Vec<Value> = a
                .library
                .iter()
                .map(|id| json!({"id": id, "type": "library-songs"}))
                .collect();
            answer(id, a.library_status, json!({"data": items}))
        } else if path.ends_with("/search") {
            answer(
                id,
                a.search_status,
                json!({"results": {"songs": {"data": [song("101"), song("102")]}}}),
            )
        } else {
            let Some(ParamValue::Text(ids)) = params.get("ids") else {
                panic!("a lookup names its ids");
            };
            let found: Vec<Value> = ids
                .split(',')
                .filter(|id| a.playable.contains(id))
                .map(song)
                .collect();
            answer(id, None, json!({"data": found}))
        };
        a.inbox.push_back(notice);
        Ok(id)
    }

    fn try_notice(&self) -> LinkRecv {
        match self.0.lock().unwrap().inbox.pop_front() {
            Some(notice) => LinkRecv::Notice(notice),
            None => LinkRecv::Empty,
        }
    }
}

const PNG: [u8; 12] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0];

#[derive(Default)]
struct Fetcher(AtomicUsize);

impl ArtFetcher for Fetcher {
    fn fetch(&self, _: &ArtworkUrl) -> Result<Vec<u8>, ArtError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(100));
        Ok(PNG.to_vec())
    }
}

struct Rig {
    worker: Worker<Port>,
    rx: mpsc::Receiver<WorkerMsg>,
    port: Port,
    link: Link,
    fetcher: Arc<Fetcher>,
    diagnostics: Arc<Mutex<Vec<String>>>,
}

fn new_rig(playable: &[&'static str]) -> Rig {
    let link = Link::default();
    link.0.lock().unwrap().playable = playable.to_vec();
    let catalog = Catalog::new(link.clone(), |_| {}).expect("catalog");
    let port = Port::default();
    let fetcher = Arc::new(Fetcher::default());
    let diagnostics = Arc::new(Mutex::new(Vec::new()));
    let ring = Arc::clone(&diagnostics);
    let (tx, rx) = mpsc::channel();
    let worker = Worker::new(
        port.clone(),
        catalog,
        Box::new(move || ring.lock().unwrap().clone()),
        ArtPipe {
            fetcher: fetcher.clone(),
            store: Arc::new(MemoryArt::default()),
        },
        tx,
    );
    Rig {
        worker,
        rx,
        port,
        link,
        fetcher,
        diagnostics,
    }
}

impl Rig {
    fn send(&mut self, message: WorkerMsg) -> Vec<WorkerOut> {
        let mut out = Vec::new();
        self.worker.handle(message, &mut out);
        out
    }

    /// Polls (and takes art results) until `done` holds for everything seen so far. Fails after 10 s.
    fn until(&mut self, mut done: impl FnMut(&[WorkerOut]) -> bool) -> Vec<WorkerOut> {
        let end = Instant::now() + Duration::from_secs(10);
        let mut seen = Vec::new();
        while !done(&seen) {
            assert!(Instant::now() < end, "timed out; saw {seen:?}");
            while let Ok(message) = self.rx.try_recv() {
                self.worker.handle(message, &mut seen);
            }
            self.worker.poll(&mut seen);
            std::thread::sleep(Duration::from_millis(5));
        }
        seen
    }

    /// Polls (and takes art results) for a while.
    fn drain(&mut self, time: Duration) -> Vec<WorkerOut> {
        let end = Instant::now() + time;
        self.until(|_| Instant::now() >= end)
    }

    fn sent(&self) -> Vec<String> {
        self.link.0.lock().unwrap().sent.clone()
    }
}

fn events(out: &[WorkerOut]) -> Vec<&AppleEvent> {
    out.iter()
        .filter_map(|o| match o {
            WorkerOut::Event(e) => Some(e),
            WorkerOut::Log(_) => None,
        })
        .collect()
}

fn logs(out: &[WorkerOut]) -> Vec<&str> {
    out.iter()
        .filter_map(|o| match o {
            WorkerOut::Log(line) => Some(line.as_str()),
            WorkerOut::Event(_) => None,
        })
        .collect()
}

fn notice(event: Event) -> WorkerMsg {
    WorkerMsg::Notice(Notice::Event(Received {
        event,
        reply_to: None,
    }))
}

fn auth(state: AuthState) -> WorkerMsg {
    notice(Event::AuthStatus(AuthStatus {
        configured: true,
        state,
        reason: None,
    }))
}

fn slot(entry: u64, id: &str) -> WindowSlot {
    WindowSlot {
        entry: EntryId::from_raw(entry),
        track: TrackMeta {
            identity: TrackIdentity::Catalog(CatalogId::new(id).unwrap()),
            library_id: None,
            title: PlainText::sanitize("t"),
            artist: PlainText::sanitize("a"),
            album: None,
            duration_ms: Some(180_000),
        },
    }
}

fn load(current: Option<WindowSlot>, next: [Option<WindowSlot>; 2]) -> WorkerMsg {
    WorkerMsg::Requests(vec![AppleRequest::Player(PlayerCommand::LoadWindow(
        PlayerWindow {
            rev: WindowRev(1),
            current,
            next,
            playing: true,
            position_ms: 0,
        },
    ))])
}

fn now_playing(id: &str, artwork: Option<&str>) -> WorkerMsg {
    notice(Event::NowPlaying(NowPlaying::Item(TrackInfo {
        id: id.into(),
        title: PlainText::sanitize("t"),
        artist: PlainText::sanitize("a"),
        album: PlainText::sanitize("b"),
        duration_ms: 180_000,
        artwork: artwork.and_then(ArtworkUrl::parse),
    })))
}

fn search(query_id: u32) -> WorkerMsg {
    WorkerMsg::Requests(vec![AppleRequest::Search {
        query_id,
        query: "song".into(),
    }])
}

#[test]
fn a_search_reads_the_storefront_once_then_returns_catalog_tracks() {
    let mut rig = new_rig(&[]);
    rig.send(search(7));
    let out = rig.until(|seen| !events(seen).is_empty());
    let [AppleEvent::SearchResults { query_id, tracks }] = events(&out)[..] else {
        panic!("{out:?}");
    };
    assert_eq!(*query_id, 7);
    let ids: Vec<_> = tracks
        .iter()
        .map(|t| match &t.identity {
            TrackIdentity::Catalog(id) => id.as_str().to_owned(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(ids, ["101", "102"]);
    rig.send(search(8));
    rig.until(|seen| !events(seen).is_empty());
    assert_eq!(
        rig.sent(),
        [
            "/v1/me/storefront",
            "/v1/catalog/us/search",
            "/v1/catalog/us/search"
        ]
    );
}

#[test]
fn a_failed_search_is_a_calm_failure_that_says_whether_to_ask_again() {
    for (status, busy) in [(429, true), (500, false)] {
        let mut rig = new_rig(&[]);
        rig.link.0.lock().unwrap().search_status = Some(status);
        rig.send(search(3));
        let out = rig.until(|seen| !events(seen).is_empty());
        assert_eq!(
            events(&out),
            [&AppleEvent::SearchFailed { query_id: 3, busy }],
            "{status}"
        );
    }
    let mut rig = new_rig(&[]);
    rig.link.0.lock().unwrap().storefront_status = Some(500);
    rig.send(search(4));
    let out = rig.until(|seen| !events(seen).is_empty());
    assert_eq!(
        events(&out),
        [&AppleEvent::SearchFailed {
            query_id: 4,
            busy: false
        }]
    );
}

#[test]
fn upcoming_items_are_confirmed_or_rejected_by_a_catalog_lookup() {
    let mut rig = new_rig(&["a2"]);
    rig.send(load(
        Some(slot(1, "a1")),
        [Some(slot(2, "a2")), Some(slot(3, "a3"))],
    ));
    let out = rig.until(|seen| {
        events(seen)
            .iter()
            .filter(|e| matches!(e, AppleEvent::Report(_)))
            .count()
            == 2
    });
    let events = events(&out);
    assert!(
        matches!(events[0], AppleEvent::Tracks(tracks) if tracks.len() == 1),
        "the playable one fills the allowlist first: {events:?}"
    );
    assert_eq!(
        events[1..],
        [
            &AppleEvent::Report(PlayerReport::Accepted {
                rev: WindowRev(1),
                entry: EntryId::from_raw(2)
            }),
            &AppleEvent::Report(PlayerReport::Rejected {
                rev: WindowRev(1),
                entry: EntryId::from_raw(3),
                reason: UnavailableReason::NotInStorefront
            }),
        ]
    );
    assert_eq!(rig.port.take(), ["setQueue", "play"]);
}

#[test]
fn a_sign_in_reads_the_storefront_as_account_evidence() {
    let mut rig = new_rig(&[]);
    rig.send(auth(AuthState::SignedIn));
    let out = rig.until(|seen| {
        events(seen)
            .iter()
            .any(|e| matches!(e, AppleEvent::Account(_)))
    });
    let us = StorefrontId::new("us").unwrap();
    assert!(
        events(&out).contains(&&AppleEvent::Account(AppleAccount::SignedIn(Some(
            AccountEvidence {
                storefront: us,
                library_fingerprint: None
            }
        )))),
        "an empty library has no fingerprint: {out:?}"
    );
    // The same sign-in reported again is not a new account.
    rig.send(auth(AuthState::SignedIn));
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(rig.sent(), ["/v1/me/storefront", "/v1/me/library/songs"]);
    // Evidence that cannot be read is unknown, never a guess.
    let mut rig = new_rig(&[]);
    rig.link.0.lock().unwrap().storefront_status = Some(500);
    rig.send(auth(AuthState::SignedIn));
    let out = rig.until(|seen| {
        events(seen)
            .iter()
            .any(|e| matches!(e, AppleEvent::Account(_)))
    });
    assert!(events(&out).contains(&&AppleEvent::Account(AppleAccount::SignedIn(None))));
}

/// Sol (98ec8ea) finding 3: after an expired playback authorization, signing in again reads the account evidence again, so
/// the router can confirm the same account and resume the suspended queue.
#[test]
fn a_sign_in_after_an_expired_authorization_reads_the_evidence_again() {
    let mut rig = new_rig(&[]);
    rig.send(auth(AuthState::SignedIn));
    rig.until(|seen| {
        events(seen)
            .iter()
            .any(|e| matches!(e, AppleEvent::Account(_)))
    });
    rig.send(load(Some(slot(1, "a1")), [None, None]));
    let out = rig.send(notice(Event::Error(HelperError {
        code: ErrorCode::PlaybackFailed,
        message: "AUTHORIZATION_ERROR: not authorized".into(),
    })));
    assert!(events(&out).contains(&&AppleEvent::Account(AppleAccount::Expired)));
    rig.send(auth(AuthState::SignedIn));
    let out = rig.until(|seen| {
        events(seen)
            .iter()
            .any(|e| matches!(e, AppleEvent::Account(AppleAccount::SignedIn(_))))
    });
    assert!(!events(&out).is_empty());
    assert_eq!(
        rig.sent(),
        [
            "/v1/me/storefront",
            "/v1/me/library/songs",
            "/v1/me/storefront",
            "/v1/me/library/songs"
        ]
    );
}

#[test]
fn sign_in_and_sign_out_reach_the_helper() {
    let mut rig = new_rig(&[]);
    rig.send(WorkerMsg::Requests(vec![
        AppleRequest::SignIn,
        AppleRequest::SignOut,
    ]));
    assert_eq!(rig.port.take(), ["authorize", "signOut"]);
}

#[test]
fn only_the_current_item_gets_art_and_each_image_is_fetched_once_at_a_time() {
    const ART: &str = "https://is1-ssl.mzstatic.com/image/thumb/a.jpg";
    let mut rig = new_rig(&[]);
    // No current item yet: nothing is fetched.
    rig.send(now_playing("a1", Some(ART)));
    rig.send(load(Some(slot(1, "a1")), [None, None]));
    // Another id, or no artwork: nothing is fetched.
    rig.send(now_playing("zz", Some(ART)));
    rig.send(now_playing("a1", None));
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(rig.fetcher.0.load(Ordering::SeqCst), 0);
    rig.send(now_playing("a1", Some(ART)));
    rig.send(now_playing("a1", Some(ART)));
    let out = rig.until(|seen| {
        events(seen)
            .iter()
            .any(|e| matches!(e, AppleEvent::Art { .. }))
    });
    assert_eq!(
        rig.fetcher.0.load(Ordering::SeqCst),
        1,
        "one fetch in flight"
    );
    let art: Vec<_> = events(&out)
        .into_iter()
        .filter_map(|e| match e {
            AppleEvent::Art { entry, path } => Some((*entry, path.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(art.len(), 1);
    assert_eq!(art[0].0, EntryId::from_raw(1));
    assert!(art[0].1.starts_with("/art/") && art[0].1.ends_with(".png"));
    // Art that arrives after the item changed is dropped.
    rig.send(now_playing("a1", Some(ART)));
    rig.send(load(Some(slot(2, "a2")), [None, None]));
    let late = rig.drain(Duration::from_millis(400));
    assert!(
        !events(&late)
            .iter()
            .any(|e| matches!(e, AppleEvent::Art { .. })),
        "{late:?}"
    );
}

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
        ("worker.rs", include_str!("worker.rs")),
        ("engine.rs", include_str!("engine.rs")),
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

/// Sol finding 3: a rate limited storefront read does not orphan an upcoming item; the retry confirms it.
#[test]
fn an_upcoming_item_is_confirmed_after_a_rate_limited_storefront_read() {
    let mut rig = new_rig(&["a2"]);
    rig.link.0.lock().unwrap().storefront_limited = 1;
    rig.send(load(Some(slot(1, "a1")), [Some(slot(2, "a2")), None]));
    let out = rig.until(|seen| {
        events(seen)
            .iter()
            .any(|e| matches!(e, AppleEvent::Report(PlayerReport::Accepted { .. })))
    });
    assert!(
        events(&out).contains(&&AppleEvent::Report(PlayerReport::Accepted {
            rev: WindowRev(1),
            entry: EntryId::from_raw(2)
        })),
        "{out:?}"
    );
    assert_eq!(
        rig.sent(),
        [
            "/v1/me/storefront",
            "/v1/me/storefront",
            "/v1/catalog/us/songs"
        ]
    );
}

fn evidence_after_sign_in(
    library: &[&'static str],
    library_status: Option<u16>,
) -> AccountEvidence {
    let mut rig = new_rig(&[]);
    {
        let mut answers = rig.link.0.lock().unwrap();
        answers.library = library.to_vec();
        answers.library_status = library_status;
    }
    rig.send(auth(AuthState::SignedIn));
    let out = rig.until(|seen| {
        events(seen)
            .iter()
            .any(|e| matches!(e, AppleEvent::Account(_)))
    });
    let found = events(&out).into_iter().find_map(|e| match e {
        AppleEvent::Account(AppleAccount::SignedIn(Some(evidence))) => Some(evidence.clone()),
        _ => None,
    });
    found.expect("evidence")
}

/// Sol finding 5: a sign-in reads the library, so a sign-in to the same account is recognised and another is not.
#[test]
fn a_sign_in_fingerprints_the_library_so_the_same_account_is_recognised() {
    use banana_core::account::AccountMatch;
    let first = evidence_after_sign_in(&["i.a1", "i.b2"], None);
    assert!(first.library_fingerprint.is_some(), "{first:?}");
    let again = evidence_after_sign_in(&["i.a1", "i.b2"], None);
    assert_eq!(first.compare(&again), AccountMatch::Confirmed);
    let other = evidence_after_sign_in(&["i.zz"], None);
    assert_eq!(first.compare(&other), AccountMatch::Different);
    // A library that cannot be read is unknown: the router fails closed on it.
    let unread = evidence_after_sign_in(&["i.a1", "i.b2"], Some(500));
    assert_eq!(unread.library_fingerprint, None);
    assert_eq!(first.compare(&unread), AccountMatch::Unknown);
}
