//! Tests for the Apple worker. The helper is two stand-ins: a port that records the engine's commands, and a catalog link
//! that answers `apiRequest`s from canned, synthetic JSON. Art comes from a fetcher that returns a tiny PNG.

use super::*;
use crate::apple::catalog::{HelperLink, LinkRecv};
use banana_api::apple_json::ArtworkTemplate;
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
use banana_ipc::{AppleArtistFailure, ArtistArtKind};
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
    /// The songs a search returns, when a test sets them. Otherwise two, 101 and 102.
    search_ids: Vec<String>,
    /// What artwork those songs carry.
    search_art: Art,
    /// The results of a search already name their artist.
    search_artists: bool,
    /// The status a lookup that asks for artists answers with, when it is not a success.
    refs_status: Option<u16>,
    /// The artist page: its status when not a success, and the songs and albums it lists.
    artist_status: Option<u16>,
    artist_songs: Vec<String>,
    artist_albums: Vec<String>,
    artist_art: Art,
    /// The artist page names this id instead of the one asked for.
    artist_answers_as: Option<String>,
    /// The answers to artist pages, and to lookups that ask for artists, wait here until a test lets them go.
    hold_artist: bool,
    hold_refs: bool,
    hold_search: bool,
    /// Playback lookups (plain `songs` reads) wait, and their answers name the artist of each song.
    hold_lookup: bool,
    lookup_artists: bool,
    /// The storefront read and the library read of a sign-in wait.
    hold_storefront: bool,
    hold_library: bool,
    held: Vec<Notice>,
}

/// Artwork of the songs a search returns.
#[derive(Clone, Copy, Default, PartialEq)]
enum Art {
    #[default]
    None,
    /// Each song has an image of its own.
    Own,
    /// Every song names the same image.
    Shared,
}

fn template(id: &str, art: Art) -> Option<String> {
    let name = match art {
        Art::None => return None,
        Art::Own => id,
        Art::Shared => "shared",
    };
    Some(format!(
        "https://is1-ssl.mzstatic.com/image/thumb/{name}/{{w}}x{{h}}bb.{{f}}"
    ))
}

/// The address a thumbnail of this song is fetched from.
fn thumb_url(id: &str, art: Art) -> String {
    template(id, art)
        .expect("a song with art")
        .replace("{w}", "300")
        .replace("{h}", "300")
        .replace("{f}", "jpg")
}

#[derive(Clone, Default)]
struct Link(Arc<Mutex<Answers>>);

fn song(id: &str) -> Value {
    json!({"id": id, "type": "songs", "attributes": {
        "name": format!("Song {id}"), "artistName": "Artist", "playParams": {"id": id, "kind": "song"}}})
}

/// The relationship that names the artist of song `id`: artist `a<id>`.
fn artist_of(id: &str) -> Value {
    json!({"artists": {"data": [{"id": format!("a{id}"), "type": "artists"}]}})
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
            let ids: Vec<String> = if a.search_ids.is_empty() {
                vec!["101".into(), "102".into()]
            } else {
                a.search_ids.clone()
            };
            let items: Vec<Value> = ids
                .iter()
                .map(|id| {
                    let mut item = song(id);
                    if let Some(url) = template(id, a.search_art) {
                        item["attributes"]["artwork"] =
                            json!({"url": url, "width": 3000, "height": 3000});
                    }
                    if a.search_artists {
                        item["relationships"] = artist_of(id);
                    }
                    item
                })
                .collect();
            answer(
                id,
                a.search_status,
                json!({"results": {"songs": {"data": items}}}),
            )
        } else if let Some(artist) = path.strip_prefix("/v1/catalog/us/artists/") {
            let songs: Vec<Value> = a
                .artist_songs
                .iter()
                .map(|id| {
                    let mut item = song(id);
                    if let Some(url) = template(&format!("song-{id}"), a.artist_art) {
                        item["attributes"]["artwork"] = json!({"url": url});
                    }
                    item
                })
                .collect();
            let albums: Vec<Value> = a
                .artist_albums
                .iter()
                .map(|id| {
                    let mut attributes = json!({"name": format!("Album {id}"), "releaseDate": "2021-02-03", "trackCount": 9});
                    if let Some(url) = template(&format!("album-{id}"), a.artist_art) {
                        attributes["artwork"] = json!({"url": url});
                    }
                    json!({"id": id, "type": "albums", "attributes": attributes})
                })
                .collect();
            let mut attributes = json!({"name": "Test Artist"});
            if let Some(url) = template(&format!("artist-{artist}"), a.artist_art) {
                attributes["artwork"] = json!({"url": url});
            }
            let named = a
                .artist_answers_as
                .clone()
                .unwrap_or_else(|| artist.to_owned());
            answer(
                id,
                a.artist_status,
                json!({"data": [{"id": named, "type": "artists", "attributes": attributes,
                    "views": {"top-songs": {"data": songs}, "full-albums": {"data": albums}}}]}),
            )
        } else if params.contains_key("include") {
            let Some(ParamValue::Text(ids)) = params.get("ids") else {
                panic!("a lookup names its ids");
            };
            let items: Vec<Value> = ids
                .split(',')
                .map(|id| {
                    let mut item = song(id);
                    item["relationships"] = artist_of(id);
                    item
                })
                .collect();
            answer(id, a.refs_status, json!({"data": items}))
        } else {
            let Some(ParamValue::Text(ids)) = params.get("ids") else {
                panic!("a lookup names its ids");
            };
            let found: Vec<Value> = ids
                .split(',')
                .filter(|id| a.playable.contains(id))
                .map(|id| {
                    let mut item = song(id);
                    if a.lookup_artists {
                        item["relationships"] = artist_of(id);
                    }
                    item
                })
                .collect();
            answer(id, None, json!({"data": found}))
        };
        let held = (a.hold_artist && path.contains("/artists/"))
            || (a.hold_refs && params.contains_key("include"))
            || (a.hold_search && path.ends_with("/search"))
            || (a.hold_lookup && path.ends_with("/songs") && !params.contains_key("include"))
            || (a.hold_storefront && path == "/v1/me/storefront")
            || (a.hold_library && path == "/v1/me/library/songs");
        if held {
            a.held.push(notice);
        } else {
            a.inbox.push_back(notice);
        }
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
struct Fetcher {
    /// Fetches started.
    count: AtomicUsize,
    /// Every address fetched, in order.
    urls: Mutex<Vec<String>>,
    running: AtomicUsize,
    /// The most fetches that ran at the same time.
    most: AtomicUsize,
    /// When not 0, the size of the image every fetch returns.
    size: AtomicUsize,
    /// Every fetch fails.
    broken: std::sync::atomic::AtomicBool,
    /// How long a fetch takes, in milliseconds. 0 means 100.
    delay: AtomicUsize,
}

impl ArtFetcher for Fetcher {
    fn fetch(&self, url: &ArtworkUrl) -> Result<Vec<u8>, ArtError> {
        self.count.fetch_add(1, Ordering::SeqCst);
        self.urls.lock().unwrap().push(url.as_str().to_owned());
        let now = self.running.fetch_add(1, Ordering::SeqCst) + 1;
        self.most.fetch_max(now, Ordering::SeqCst);
        let delay = self.delay.load(Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(if delay == 0 {
            100
        } else {
            delay as u64
        }));
        self.running.fetch_sub(1, Ordering::SeqCst);
        if self.broken.load(Ordering::SeqCst) {
            return Err(ArtError::Fetch);
        }
        match self.size.load(Ordering::SeqCst) {
            0 => Ok(PNG.to_vec()),
            size => {
                let mut body = PNG.to_vec();
                body.resize(size, 0);
                Ok(body)
            }
        }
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
    rig.until(|seen| !pairs(seen).is_empty());
    rig.drain(Duration::from_millis(100));
    // One storefront read, two searches, and after each search one lookup for the artists of its results.
    assert_eq!(
        rig.sent(),
        [
            "/v1/me/storefront",
            "/v1/catalog/us/search",
            "/v1/catalog/us/songs",
            "/v1/catalog/us/search",
            "/v1/catalog/us/songs",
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
    assert_eq!(rig.fetcher.count.load(Ordering::SeqCst), 0);
    rig.send(now_playing("a1", Some(ART)));
    rig.send(now_playing("a1", Some(ART)));
    let out = rig.until(|seen| {
        events(seen)
            .iter()
            .any(|e| matches!(e, AppleEvent::Art { .. }))
    });
    assert_eq!(
        rig.fetcher.count.load(Ordering::SeqCst),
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

// ---------- search thumbnails ----------

/// Sets what the fake catalog answers to a search.
fn answer_search(rig: &Rig, ids: &[&str], art: Art) {
    let mut answers = rig.link.0.lock().unwrap();
    answers.search_ids = ids.iter().map(|id| (*id).to_owned()).collect();
    answers.search_art = art;
}

/// The covers in some output: query, track id and route path, in order.
fn covers(out: &[WorkerOut]) -> Vec<(u32, String, String)> {
    events(out)
        .into_iter()
        .filter_map(|e| match e {
            AppleEvent::SearchArt { query_id, id, path } => {
                Some((*query_id, id.as_str().to_owned(), path.clone()))
            }
            _ => None,
        })
        .collect()
}

fn songs_with_art(ids: &[String], art: Art) -> Vec<AppleSong> {
    ids.iter()
        .map(|id| AppleSong {
            track: slot(1, id).track,
            artwork: template(id, art).and_then(|url| ArtworkTemplate::parse(&url)),
            artist: None,
        })
        .collect()
}

fn numbered(prefix: &str, count: usize) -> Vec<String> {
    (0..count).map(|n| format!("{prefix}{n}")).collect()
}

#[test]
fn search_results_go_out_first_without_art_then_each_cover_names_its_query_and_track() {
    let mut rig = new_rig(&[]);
    answer_search(&rig, &["101", "102"], Art::Own);
    rig.send(search(7));
    let first = rig.until(|seen| !events(seen).is_empty());
    assert!(
        matches!(
            events(&first)[..],
            [AppleEvent::SearchResults { query_id: 7, .. }]
        ),
        "the tracks are the first thing out, with no cover yet: {first:?}"
    );
    let rest = rig.until(|seen| covers(seen).len() == 2);
    let mut got = covers(&rest);
    got.sort();
    assert_eq!(got.len(), 2);
    for ((query_id, id, path), want) in got.iter().zip(["101", "102"]) {
        assert_eq!((*query_id, id.as_str()), (7, want));
        assert!(
            path.starts_with("/art/") && path.ends_with(".png"),
            "{path}"
        );
    }
    assert_ne!(got[0].2, got[1].2, "an image each");
    // Each image came from its own address, at the size of the now playing art.
    let mut urls = rig.fetcher.urls.lock().unwrap().clone();
    urls.sort();
    assert_eq!(
        urls,
        [thumb_url("101", Art::Own), thumb_url("102", Art::Own)]
    );
    assert!(urls.iter().all(|url| url.contains("/300x300bb.jpg")));
}

#[test]
fn results_with_no_artwork_start_no_download() {
    let mut rig = new_rig(&[]);
    rig.send(search(7));
    let out = rig.until(|seen| !events(seen).is_empty());
    assert_eq!(events(&out).len(), 1);
    let late = rig.drain(Duration::from_millis(250));
    assert!(covers(&late).is_empty());
    assert_eq!(rig.fetcher.count.load(Ordering::SeqCst), 0);
}

#[test]
fn an_image_wanted_by_several_tracks_is_fetched_once_and_each_track_gets_its_cover() {
    let mut rig = new_rig(&[]);
    answer_search(&rig, &["101", "102", "103"], Art::Shared);
    rig.send(search(7));
    let out = rig.until(|seen| covers(seen).len() == 3);
    let got = covers(&out);
    assert_eq!(rig.fetcher.count.load(Ordering::SeqCst), 1, "one download");
    assert!(
        got.iter()
            .all(|(query_id, _, path)| *query_id == 7 && *path == got[0].2)
    );
    let mut ids: Vec<_> = got.iter().map(|(_, id, _)| id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(ids, ["101", "102", "103"]);
    // A later search that names the same image gets its covers at once, with no download and no waiting for a thread.
    answer_search(&rig, &["201"], Art::Shared);
    rig.send(search(8));
    let out = rig.until(|seen| covers(seen).len() == 1);
    assert_eq!(covers(&out)[0].0, 8);
    assert_eq!(covers(&out)[0].2, got[0].2);
    assert_eq!(rig.fetcher.count.load(Ordering::SeqCst), 1);
}

#[test]
fn only_the_first_results_get_a_thumbnail_and_only_a_few_download_at_once() {
    let mut rig = new_rig(&[]);
    let ids = numbered("3", 40);
    let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    answer_search(&rig, &refs, Art::Own);
    rig.send(search(7));
    let out = rig.until(|seen| covers(seen).len() == MAX_THUMBS);
    let late = rig.drain(Duration::from_millis(300));
    assert!(covers(&late).is_empty(), "no cover past the limit");
    assert_eq!(rig.fetcher.count.load(Ordering::SeqCst), MAX_THUMBS);
    let got: HashSet<String> = covers(&out).into_iter().map(|(_, id, _)| id).collect();
    assert_eq!(got, ids[..MAX_THUMBS].iter().cloned().collect());
    let most = rig.fetcher.most.load(Ordering::SeqCst);
    assert!(
        (2..=THUMB_THREADS).contains(&most),
        "downloads run side by side, but never more than {THUMB_THREADS}: {most}"
    );
    assert!(rig.worker.thumb_running.is_empty());
    assert!(rig.worker.thumb_queue.is_empty() && rig.worker.thumb_waiters.is_empty());
}

#[test]
fn waiting_thumbnails_are_bounded_and_the_oldest_waiting_one_goes_first() {
    let mut rig = new_rig(&[]);
    let mut out = Vec::new();
    let all: Vec<Vec<String>> = (0..4)
        .map(|q| numbered(&format!("{q}-"), MAX_THUMBS))
        .collect();
    for (q, ids) in all.iter().enumerate() {
        let songs = songs_with_art(ids, Art::Own);
        rig.worker.queue_thumbs(q as u32 + 1, &songs, &mut out);
    }
    // 100 images were asked for; four are downloading and no more than the cap are waiting.
    assert_eq!(rig.worker.thumb_running.len(), THUMB_THREADS);
    assert_eq!(rig.worker.thumb_queue.len(), THUMB_QUEUE_CAP);
    assert_eq!(
        rig.worker.thumb_waiters.len(),
        THUMB_QUEUE_CAP + THUMB_THREADS,
        "a dropped image keeps no waiter"
    );
    // The oldest waiting images went: the first search's, after its first four that were already downloading.
    let waiting: HashSet<&str> = rig
        .worker
        .thumb_queue
        .iter()
        .map(|url| url.as_str())
        .collect();
    assert!(!waiting.contains(thumb_url("0-10", Art::Own).as_str()));
    assert!(waiting.contains(thumb_url("3-24", Art::Own).as_str()));
    assert!(covers(&out).is_empty());
}

#[test]
fn a_thumbnail_that_fails_or_is_too_big_gives_no_cover_and_frees_its_thread() {
    for (broken, size) in [(true, 0), (false, THUMB_MAX_BYTES as usize + 1)] {
        let mut rig = new_rig(&[]);
        rig.fetcher.broken.store(broken, Ordering::SeqCst);
        rig.fetcher.size.store(size, Ordering::SeqCst);
        answer_search(&rig, &["101", "102"], Art::Own);
        rig.send(search(7));
        let out = rig.until(|seen| !events(seen).is_empty());
        assert!(matches!(
            events(&out)[..],
            [AppleEvent::SearchResults { .. }]
        ));
        let fetcher = Arc::clone(&rig.fetcher);
        let late = rig.until(|_| fetcher.count.load(Ordering::SeqCst) == 2);
        let mut late = late;
        late.extend(rig.drain(Duration::from_millis(300)));
        assert!(covers(&late).is_empty(), "{late:?}");
        assert!(rig.worker.thumb_running.is_empty());
        assert!(rig.worker.thumb_waiters.is_empty());
        // A good image after that works again.
        rig.fetcher.broken.store(false, Ordering::SeqCst);
        rig.fetcher.size.store(0, Ordering::SeqCst);
        answer_search(&rig, &["103"], Art::Own);
        rig.send(search(8));
        let out = rig.until(|seen| covers(seen).len() == 1);
        assert_eq!(covers(&out)[0].0, 8);
    }
    // A thumbnail is held to the small limit; the same size is fine for the now playing art.
    let mut rig = new_rig(&[]);
    rig.fetcher
        .size
        .store(THUMB_MAX_BYTES as usize + 1, Ordering::SeqCst);
    rig.send(load(Some(slot(1, "a1")), [None, None]));
    rig.send(now_playing(
        "a1",
        Some("https://is1-ssl.mzstatic.com/image/thumb/a.jpg"),
    ));
    let out = rig.until(|seen| {
        events(seen)
            .iter()
            .any(|e| matches!(e, AppleEvent::Art { .. }))
    });
    assert_eq!(events(&out).len(), 1);
}

#[test]
fn the_song_that_plays_from_a_result_reuses_the_thumbnail_without_another_download() {
    let mut rig = new_rig(&[]);
    answer_search(&rig, &["101"], Art::Own);
    rig.send(search(7));
    let out = rig.until(|seen| covers(seen).len() == 1);
    let thumb = covers(&out)[0].2.clone();
    assert_eq!(rig.fetcher.count.load(Ordering::SeqCst), 1);
    rig.send(load(Some(slot(1, "101")), [None, None]));
    let out = rig.send(now_playing("101", Some(&thumb_url("101", Art::Own))));
    let arts: Vec<_> = events(&out)
        .into_iter()
        .filter(|e| matches!(e, AppleEvent::Art { .. }))
        .collect();
    let [AppleEvent::Art { entry, path }] = arts[..] else {
        panic!("the art is reported at once: {out:?}");
    };
    assert_eq!(*entry, EntryId::from_raw(1));
    assert!(path.starts_with("/art/") && path.ends_with(".png"));
    assert_ne!(
        *path, thumb,
        "a copy in the list that searches do not touch"
    );
    assert_eq!(
        rig.fetcher.count.load(Ordering::SeqCst),
        1,
        "no second download"
    );
    // Another image for the same song is still fetched as before.
    rig.send(now_playing(
        "101",
        Some("https://is1-ssl.mzstatic.com/image/thumb/other.jpg"),
    ));
    rig.until(|seen| {
        events(seen)
            .iter()
            .any(|e| matches!(e, AppleEvent::Art { .. }))
    });
    assert_eq!(rig.fetcher.count.load(Ordering::SeqCst), 2);
}

/// What a fetcher saw, sorted: every address it was asked for.
fn fetched(rig: &Rig) -> Vec<String> {
    let mut urls = rig.fetcher.urls.lock().unwrap().clone();
    urls.sort();
    urls
}

fn arts(out: &[WorkerOut]) -> Vec<(EntryId, String)> {
    events(out)
        .into_iter()
        .filter_map(|e| match e {
            AppleEvent::Art { entry, path } => Some((*entry, path.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn a_search_thumbnail_and_the_playing_song_share_one_download_search_first() {
    let mut rig = new_rig(&[]);
    rig.fetcher.delay.store(400, Ordering::SeqCst);
    answer_search(&rig, &["101"], Art::Own);
    rig.send(search(7));
    rig.until(|seen| !events(seen).is_empty());
    // The thumbnail is downloading now. The song plays from that result and wants the same image.
    assert_eq!(rig.worker.thumb_running.len(), 1);
    rig.send(load(Some(slot(1, "101")), [None, None]));
    let mut out = rig.send(now_playing("101", Some(&thumb_url("101", Art::Own))));
    assert!(
        arts(&out).is_empty(),
        "nothing yet: the download is still running"
    );
    out.extend(rig.until(|seen| !covers(seen).is_empty() && !arts(seen).is_empty()));
    assert_eq!(fetched(&rig), [thumb_url("101", Art::Own)], "one request");
    let (query_id, id, cover) = covers(&out).remove(0);
    assert_eq!((query_id, id.as_str()), (7, "101"));
    let art = arts(&out);
    assert_eq!(art.len(), 1);
    assert_eq!(art[0].0, EntryId::from_raw(1));
    assert!(art[0].1.starts_with("/art/") && art[0].1.ends_with(".png"));
    assert_ne!(
        art[0].1, cover,
        "the playing song has a copy in the list that searches do not touch"
    );
    assert!(rig.worker.play_after_thumb.is_empty() && rig.worker.art_in_flight.is_empty());
}

#[test]
fn a_search_thumbnail_and_the_playing_song_share_one_download_playback_first() {
    let mut rig = new_rig(&[]);
    rig.fetcher.delay.store(400, Ordering::SeqCst);
    rig.send(load(Some(slot(1, "101")), [None, None]));
    rig.send(now_playing("101", Some(&thumb_url("101", Art::Own))));
    assert_eq!(rig.worker.art_in_flight.len(), 1);
    // A search that names the same image while the song's fetch is running starts no download of its own.
    answer_search(&rig, &["101", "102"], Art::Own);
    rig.send(search(7));
    let out = rig.until(|seen| covers(seen).len() == 2 && !arts(seen).is_empty());
    assert_eq!(
        fetched(&rig),
        [thumb_url("101", Art::Own), thumb_url("102", Art::Own)],
        "one request for the shared image, one for the other"
    );
    let mut got: Vec<_> = covers(&out).into_iter().map(|(q, id, _)| (q, id)).collect();
    got.sort();
    assert_eq!(got, [(7, "101".to_owned()), (7, "102".to_owned())]);
    assert_eq!(arts(&out).len(), 1);
    assert!(rig.worker.thumb_waiters.is_empty() && rig.worker.art_in_flight.is_empty());
}

#[test]
fn an_image_too_big_for_a_thumbnail_is_still_fetched_for_the_playing_song() {
    let mut rig = new_rig(&[]);
    rig.fetcher.delay.store(300, Ordering::SeqCst);
    rig.fetcher
        .size
        .store(THUMB_MAX_BYTES as usize + 1, Ordering::SeqCst);
    answer_search(&rig, &["101"], Art::Own);
    rig.send(search(7));
    rig.until(|seen| !events(seen).is_empty());
    rig.send(load(Some(slot(1, "101")), [None, None]));
    rig.send(now_playing("101", Some(&thumb_url("101", Art::Own))));
    let out = rig.until(|seen| !arts(seen).is_empty());
    assert!(
        covers(&out).is_empty(),
        "the thumbnail was too big: no cover"
    );
    let late = rig.drain(Duration::from_millis(200));
    assert!(covers(&late).is_empty());
    // The thumbnail download, then the playing song's own fetch after it said no.
    assert_eq!(
        fetched(&rig),
        [thumb_url("101", Art::Own), thumb_url("101", Art::Own)]
    );
    assert_eq!(arts(&out).len(), 1);
    assert!(rig.worker.play_after_thumb.is_empty() && rig.worker.thumb_waiters.is_empty());
    assert!(rig.worker.thumb_running.is_empty() && rig.worker.art_in_flight.is_empty());
}

#[test]
fn a_playing_song_takes_over_a_thumbnail_that_is_still_waiting_for_a_thread() {
    let mut rig = new_rig(&[]);
    rig.fetcher.delay.store(200, Ordering::SeqCst);
    let ids = numbered("w", 10);
    let mut out = Vec::new();
    rig.worker
        .queue_thumbs(7, &songs_with_art(&ids, Art::Own), &mut out);
    assert_eq!(rig.worker.thumb_running.len(), THUMB_THREADS);
    assert_eq!(rig.worker.thumb_queue.len(), 6);
    // w9 has not started. The playing song wants it now.
    rig.send(load(Some(slot(1, "w9")), [None, None]));
    rig.send(now_playing("w9", Some(&thumb_url("w9", Art::Own))));
    assert_eq!(rig.worker.thumb_queue.len(), 5, "it left the queue");
    assert_eq!(rig.worker.art_in_flight.len(), 1);
    let out = rig.until(|seen| covers(seen).len() == 10 && !arts(seen).is_empty());
    let mut urls = fetched(&rig);
    urls.dedup();
    assert_eq!(urls.len(), 10);
    assert_eq!(
        fetched(&rig).len(),
        10,
        "every image once, also the shared one"
    );
    assert!(
        covers(&out).iter().any(|(_, id, _)| id == "w9"),
        "the track in the results got its cover from that fetch"
    );
    assert_eq!(arts(&out).len(), 1);
    assert!(rig.worker.thumb_waiters.is_empty() && rig.worker.thumb_queue.is_empty());
}

#[test]
fn an_oversized_image_the_playing_song_fetched_first_is_never_a_search_thumbnail() {
    let mut rig = new_rig(&[]);
    rig.fetcher.delay.store(400, Ordering::SeqCst);
    // Valid for playback, one byte over what a search thumbnail may be.
    rig.fetcher
        .size
        .store(THUMB_MAX_BYTES as usize + 1, Ordering::SeqCst);
    rig.send(load(Some(slot(1, "101")), [None, None]));
    rig.send(now_playing("101", Some(&thumb_url("101", Art::Own))));
    answer_search(&rig, &["101"], Art::Own);
    rig.send(search(7));
    let out = rig.until(|seen| !arts(seen).is_empty());
    assert!(
        covers(&out).is_empty(),
        "a shared download does not give search art: {out:?}"
    );
    let late = rig.drain(Duration::from_millis(200));
    assert!(covers(&late).is_empty());
    assert_eq!(fetched(&rig), [thumb_url("101", Art::Own)], "one request");
    assert!(rig.worker.thumb_waiters.is_empty() && rig.worker.thumb_queue.is_empty());
}

#[test]
fn an_oversized_image_already_in_the_main_list_gives_no_cover_and_no_new_download() {
    let mut rig = new_rig(&[]);
    rig.fetcher
        .size
        .store(THUMB_MAX_BYTES as usize + 1, Ordering::SeqCst);
    rig.send(load(Some(slot(1, "101")), [None, None]));
    rig.send(now_playing("101", Some(&thumb_url("101", Art::Own))));
    rig.until(|seen| !arts(seen).is_empty());
    assert_eq!(rig.fetcher.count.load(Ordering::SeqCst), 1);
    // A search that names the image that playback holds, too big for a thumbnail.
    answer_search(&rig, &["101", "102"], Art::Own);
    rig.fetcher.size.store(0, Ordering::SeqCst);
    rig.send(search(7));
    let out = rig.until(|seen| covers(seen).len() == 1);
    let late = rig.drain(Duration::from_millis(250));
    assert!(covers(&late).is_empty());
    assert_eq!(covers(&out)[0].1, "102", "only the other song gets a cover");
    assert_eq!(
        fetched(&rig),
        [thumb_url("101", Art::Own), thumb_url("102", Art::Own)],
        "the held image is not downloaded again"
    );
    // A normal sized image already held is still a cover at once.
    answer_search(&rig, &["102"], Art::Own);
    rig.send(search(8));
    let out = rig.until(|seen| covers(seen).len() == 1);
    assert_eq!(covers(&out)[0].0, 8);
    assert_eq!(rig.fetcher.count.load(Ordering::SeqCst), 2);
}

#[test]
fn a_playback_fetch_that_cannot_start_after_a_takeover_puts_the_search_covers_back() {
    let mut rig = new_rig(&[]);
    rig.fetcher.delay.store(200, Ordering::SeqCst);
    rig.worker.fail_spawn = vec!["apple-art"];
    let ids = numbered("w", 10);
    let mut out = Vec::new();
    rig.worker
        .queue_thumbs(7, &songs_with_art(&ids, Art::Own), &mut out);
    assert_eq!(rig.worker.thumb_queue.len(), 6);
    // w9 is waiting for a thread; the song takes it over, and its fetch thread does not start.
    rig.send(load(Some(slot(1, "w9")), [None, None]));
    let out = rig.send(now_playing("w9", Some(&thumb_url("w9", Art::Own))));
    assert!(
        logs(&out)
            .iter()
            .any(|line| line.contains("art fetch not started"))
    );
    assert!(rig.worker.art_in_flight.is_empty());
    assert!(
        rig.worker
            .thumb_waiters
            .contains_key(&thumb_url("w9", Art::Own)),
        "its search waiter is still there"
    );
    assert_eq!(
        rig.worker.thumb_queue.len(),
        6,
        "and its download is queued again"
    );
    // Every cover still arrives, w9 from a thumbnail thread.
    let out = rig.until(|seen| covers(seen).len() == 10);
    assert!(covers(&out).iter().any(|(_, id, _)| id == "w9"));
    assert_eq!(fetched(&rig).len(), 10);
    // A later search for the same image does not stall on a leftover record.
    answer_search(&rig, &["w9"], Art::Own);
    rig.send(search(8));
    let out = rig.until(|seen| covers(seen).iter().any(|(q, ..)| *q == 8));
    assert_eq!(covers(&out).iter().filter(|(q, ..)| *q == 8).count(), 1);
    assert!(rig.worker.thumb_waiters.is_empty() && rig.worker.thumb_queue.is_empty());
}

#[test]
fn signing_out_drops_the_waiting_thumbnails_and_the_song_waiting_for_one() {
    let mut rig = new_rig(&[]);
    rig.fetcher.delay.store(200, Ordering::SeqCst);
    let ids = numbered("w", 10);
    let mut out = Vec::new();
    rig.worker
        .queue_thumbs(7, &songs_with_art(&ids, Art::Own), &mut out);
    rig.send(load(Some(slot(1, "w0")), [None, None]));
    rig.send(now_playing("w0", Some(&thumb_url("w0", Art::Own))));
    assert_eq!(rig.worker.play_after_thumb.len(), 1);
    rig.send(WorkerMsg::Requests(vec![AppleRequest::SignOut]));
    assert!(rig.worker.play_after_thumb.is_empty());
    assert!(rig.worker.thumb_queue.is_empty() && rig.worker.thumb_waiters.is_empty());
    // The downloads that were running end without a word for anyone.
    let late = rig.drain(Duration::from_millis(500));
    assert!(
        covers(&late).is_empty() && arts(&late).is_empty(),
        "{late:?}"
    );
    assert!(rig.worker.thumb_running.is_empty());
}

#[test]
fn a_search_after_sign_out_waits_for_the_old_download_instead_of_starting_a_second() {
    let mut rig = new_rig(&[]);
    rig.fetcher.delay.store(300, Ordering::SeqCst);
    let ids = numbered("w", 8);
    let mut out = Vec::new();
    rig.worker
        .queue_thumbs(7, &songs_with_art(&ids, Art::Own), &mut out);
    assert_eq!(rig.worker.thumb_running.len(), THUMB_THREADS);
    rig.send(WorkerMsg::Requests(vec![AppleRequest::SignOut]));
    assert!(rig.worker.thumb_waiters.is_empty() && rig.worker.thumb_queue.is_empty());
    // The same account (or another) signs in again and searches while w0 and w1 are still downloading, and w6 is new.
    let again = numbered("w", 2)
        .into_iter()
        .chain(["w6".to_owned()])
        .collect::<Vec<_>>();
    rig.worker
        .queue_thumbs(8, &songs_with_art(&again, Art::Own), &mut out);
    assert_eq!(
        rig.worker.thumb_queue.len(),
        1,
        "only the new image is queued: {:?}",
        rig.worker.thumb_queue
    );
    assert_eq!(
        rig.worker.thumb_queue[0].as_str(),
        thumb_url("w6", Art::Own)
    );
    assert!(rig.worker.thumb_running.len() <= THUMB_THREADS);
    let out = rig.until(|seen| covers(seen).len() == 3);
    let mut got: Vec<_> = covers(&out).into_iter().map(|(q, id, _)| (q, id)).collect();
    got.sort();
    assert_eq!(
        got,
        [
            (8, "w0".to_owned()),
            (8, "w1".to_owned()),
            (8, "w6".to_owned())
        ]
    );
    let urls = fetched(&rig);
    let mut unique = urls.clone();
    unique.dedup();
    assert_eq!(urls, unique, "no image was downloaded twice");
    assert!(
        rig.fetcher.most.load(Ordering::SeqCst) <= THUMB_THREADS,
        "never more than {THUMB_THREADS} downloads at once"
    );
    assert!(rig.worker.thumb_waiters.is_empty() && rig.worker.thumb_queue.is_empty());
}

// ---------- artists of results, and artist pages ----------

/// The `(song, artist)` pairs in some output, in order.
fn pairs(out: &[WorkerOut]) -> Vec<(String, String)> {
    events(out)
        .into_iter()
        .filter_map(|e| match e {
            AppleEvent::TrackArtists(pairs) => Some(pairs.clone()),
            _ => None,
        })
        .flatten()
        .map(|(song, artist)| (song.as_str().to_owned(), artist.as_str().to_owned()))
        .collect()
}

fn artist_request(request: u32, artist: &str) -> WorkerMsg {
    WorkerMsg::Requests(vec![AppleRequest::Artist {
        request,
        artist: CatalogId::new(artist).unwrap(),
    }])
}

/// The pictures of an artist page in some output: request, kind, id and path, in order.
fn pictures(out: &[WorkerOut]) -> Vec<(u32, ArtistArtKind, String, String)> {
    events(out)
        .into_iter()
        .filter_map(|e| match e {
            AppleEvent::ArtistArt {
                request,
                kind,
                id,
                path,
            } => Some((*request, *kind, id.as_str().to_owned(), path.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn after_a_search_each_result_gets_its_artist_in_a_message_of_its_own() {
    let mut rig = new_rig(&[]);
    rig.send(search(7));
    let first = rig.until(|seen| !events(seen).is_empty());
    assert!(
        matches!(
            events(&first)[..],
            [AppleEvent::SearchResults { query_id: 7, .. }]
        ),
        "the results are first, with no artists yet: {first:?}"
    );
    let out = rig.until(|seen| !pairs(seen).is_empty());
    assert_eq!(
        pairs(&out),
        [
            ("101".to_owned(), "a101".to_owned()),
            ("102".to_owned(), "a102".to_owned())
        ]
    );
    assert_eq!(
        rig.sent(),
        [
            "/v1/me/storefront",
            "/v1/catalog/us/search",
            "/v1/catalog/us/songs"
        ]
    );
}

#[test]
fn results_that_come_with_their_artist_need_no_lookup() {
    let mut rig = new_rig(&[]);
    rig.link.0.lock().unwrap().search_artists = true;
    rig.send(search(7));
    let out = rig.until(|seen| !pairs(seen).is_empty());
    assert_eq!(
        pairs(&out),
        [
            ("101".to_owned(), "a101".to_owned()),
            ("102".to_owned(), "a102".to_owned())
        ]
    );
    rig.drain(Duration::from_millis(150));
    assert_eq!(rig.sent(), ["/v1/me/storefront", "/v1/catalog/us/search"]);
}

#[test]
fn twenty_five_results_ask_for_their_artists_in_two_lookups() {
    let mut rig = new_rig(&[]);
    let ids = numbered("7", 25);
    let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    answer_search(&rig, &refs, Art::None);
    rig.send(search(7));
    let out = rig.until(|seen| pairs(seen).len() == 25);
    assert_eq!(pairs(&out).len(), 25);
    let lookups = rig.sent().iter().filter(|p| p.ends_with("/songs")).count();
    assert_eq!(lookups, 2, "20 ids at most in one lookup");
}

#[test]
fn a_lookup_for_artists_that_fails_changes_nothing_but_the_log() {
    let mut rig = new_rig(&[]);
    rig.link.0.lock().unwrap().refs_status = Some(500);
    rig.send(search(7));
    let out = rig.until(|seen| {
        logs(seen)
            .iter()
            .any(|l| l.contains("artist references failed"))
    });
    assert!(pairs(&out).is_empty());
    assert!(
        matches!(events(&out)[..], [AppleEvent::SearchResults { .. }]),
        "the results stand: {out:?}"
    );
}

#[test]
fn an_artist_page_gives_the_page_first_then_the_artists_of_its_songs_then_each_picture() {
    let mut rig = new_rig(&[]);
    {
        let mut a = rig.link.0.lock().unwrap();
        a.artist_songs = vec!["201".into(), "202".into()];
        a.artist_albums = vec!["301".into(), "302".into(), "303".into()];
        a.artist_art = Art::Own;
    }
    rig.send(artist_request(9, "5765"));
    let first = rig.until(|seen| !events(seen).is_empty());
    let AppleEvent::ArtistPage {
        request,
        artist,
        name,
        songs,
        albums,
    } = events(&first)[0]
    else {
        panic!("the page is first: {first:?}");
    };
    assert_eq!(
        (*request, artist.as_str(), name.as_str()),
        (9, "5765", "Test Artist")
    );
    assert_eq!(songs.len(), 2);
    let album_ids: Vec<_> = albums
        .iter()
        .map(|a| (a.id.as_str(), a.year, a.track_count))
        .collect();
    assert_eq!(
        album_ids,
        [
            ("301", Some(2021), Some(9)),
            ("302", Some(2021), Some(9)),
            ("303", Some(2021), Some(9))
        ]
    );
    assert_eq!(
        pairs(&first),
        [
            ("201".to_owned(), "5765".to_owned()),
            ("202".to_owned(), "5765".to_owned())
        ]
    );
    // 1 artist, 3 albums and 2 songs: six images.
    let out = rig.until(|seen| pictures(seen).len() == 6);
    let mut got: Vec<_> = pictures(&out)
        .into_iter()
        .map(|(r, k, id, _)| (r, format!("{k:?}"), id))
        .collect();
    got.sort();
    assert_eq!(
        got,
        [
            (9, "Album".to_owned(), "301".to_owned()),
            (9, "Album".to_owned(), "302".to_owned()),
            (9, "Album".to_owned(), "303".to_owned()),
            (9, "Artist".to_owned(), "5765".to_owned()),
            (9, "Song".to_owned(), "201".to_owned()),
            (9, "Song".to_owned(), "202".to_owned()),
        ]
    );
    assert!(
        pictures(&out)
            .iter()
            .all(|(.., path)| path.starts_with("/art/") && path.ends_with(".png"))
    );
    assert_eq!(rig.fetcher.count.load(Ordering::SeqCst), 6);
    assert_eq!(
        rig.sent(),
        ["/v1/me/storefront", "/v1/catalog/us/artists/5765"]
    );
}

#[test]
fn an_image_two_items_of_a_page_share_is_fetched_once_and_each_gets_its_picture() {
    let mut rig = new_rig(&[]);
    {
        let mut a = rig.link.0.lock().unwrap();
        a.artist_songs = vec!["201".into(), "202".into()];
        a.artist_albums = vec!["301".into()];
        a.artist_art = Art::Shared;
    }
    rig.send(artist_request(9, "5765"));
    let out = rig.until(|seen| pictures(seen).len() == 4);
    assert_eq!(
        rig.fetcher.count.load(Ordering::SeqCst),
        1,
        "one image for all four"
    );
    let paths: HashSet<_> = pictures(&out).into_iter().map(|(.., path)| path).collect();
    assert_eq!(paths.len(), 1);
    // A second visit to the same page finds the image held and reports every picture at once, with no download.
    rig.send(artist_request(10, "5765"));
    let out = rig.until(|seen| pictures(seen).len() == 4);
    assert!(pictures(&out).iter().all(|(request, ..)| *request == 10));
    assert_eq!(rig.fetcher.count.load(Ordering::SeqCst), 1);
}

#[test]
fn a_full_artist_page_stays_inside_the_download_caps() {
    let mut rig = new_rig(&[]);
    {
        let mut a = rig.link.0.lock().unwrap();
        a.artist_songs = numbered("2", 20);
        a.artist_albums = numbered("4", 24);
        a.artist_art = Art::Own;
    }
    rig.send(artist_request(9, "5765"));
    let out = rig.until(|seen| pictures(seen).len() == 1 + 24 + 20);
    assert_eq!(pictures(&out).len(), 45);
    assert_eq!(rig.fetcher.count.load(Ordering::SeqCst), 45);
    assert!(rig.fetcher.most.load(Ordering::SeqCst) <= THUMB_THREADS);
    assert!(rig.worker.thumb_waiters.is_empty() && rig.worker.thumb_queue.is_empty());
}

#[test]
fn an_artist_page_that_cannot_be_read_is_a_calm_failure_that_says_why() {
    for (status, want) in [
        (404, AppleArtistFailure::NotFound),
        (429, AppleArtistFailure::AppleBusy),
        (500, AppleArtistFailure::AppleUnavailable),
        (401, AppleArtistFailure::AppleUnavailable),
    ] {
        let mut rig = new_rig(&[]);
        rig.link.0.lock().unwrap().artist_status = Some(status);
        rig.send(artist_request(9, "5765"));
        let out = rig.until(|seen| !events(seen).is_empty());
        assert!(
            matches!(events(&out)[..], [AppleEvent::ArtistFailed { request: 9, failure }] if *failure == want),
            "{status}: {out:?}"
        );
        assert!(
            logs(&out).iter().any(|l| l.contains("artist failed")),
            "{status}"
        );
    }
    // The storefront read fails: still a failure that names the request.
    let mut rig = new_rig(&[]);
    rig.link.0.lock().unwrap().storefront_status = Some(500);
    rig.send(artist_request(4, "5765"));
    let out = rig.until(|seen| !events(seen).is_empty());
    assert!(
        matches!(
            events(&out)[..],
            [AppleEvent::ArtistFailed {
                request: 4,
                failure: AppleArtistFailure::AppleUnavailable
            }]
        ),
        "{out:?}"
    );
    // After the storefront read failed, the artist itself was never asked for.
    assert!(rig.sent().iter().all(|p| !p.contains("artists")));
}

/// Everything of artist pages and artist lookups in some output.
fn artist_traffic(out: &[WorkerOut]) -> usize {
    events(out)
        .into_iter()
        .filter(|e| {
            matches!(
                e,
                AppleEvent::ArtistPage { .. }
                    | AppleEvent::ArtistFailed { .. }
                    | AppleEvent::ArtistArt { .. }
                    | AppleEvent::TrackArtists(_)
            )
        })
        .count()
}

/// Lets the held answers go, as if the helper answered now.
fn release(rig: &Rig) {
    let mut a = rig.link.0.lock().unwrap();
    let held = std::mem::take(&mut a.held);
    a.inbox.extend(held);
}

/// Polls until the catalog has been asked for a path that contains `part`.
fn wait_for_request(rig: &mut Rig, part: &str) {
    for _ in 0..200 {
        rig.drain(Duration::from_millis(10));
        if rig.sent().iter().any(|p| p.contains(part)) {
            return;
        }
    }
    panic!("never asked for {part}: {:?}", rig.sent());
}

#[test]
fn an_artist_page_in_flight_at_sign_out_or_a_new_sign_in_is_never_reported() {
    for new_sign_in in [false, true] {
        let mut rig = new_rig(&[]);
        {
            let mut a = rig.link.0.lock().unwrap();
            a.hold_artist = true;
            a.artist_songs = vec!["201".into()];
            a.artist_albums = vec!["301".into()];
            a.artist_art = Art::Own;
        }
        rig.send(artist_request(9, "5765"));
        wait_for_request(&mut rig, "/artists/");
        assert!(
            rig.worker
                .waiting
                .iter()
                .any(|w| matches!(w, Waiting::Artist(9, _))),
            "the page is waiting"
        );
        if new_sign_in {
            // Signed out and in again as someone else: the earlier account's page is not answered.
            rig.send(auth(AuthState::SignedIn));
            rig.send(auth(AuthState::SignedOut));
            rig.send(auth(AuthState::SignedIn));
        } else {
            rig.send(WorkerMsg::Requests(vec![AppleRequest::SignOut]));
        }
        assert!(
            !rig.worker
                .waiting
                .iter()
                .any(|w| matches!(w, Waiting::Artist(..))),
            "new_sign_in {new_sign_in}"
        );
        release(&rig);
        let late = rig.drain(Duration::from_millis(300));
        assert_eq!(artist_traffic(&late), 0, "{late:?}");
    }
}

/// Everything a search says in some output: results, covers, failures and artists.
fn search_traffic(out: &[WorkerOut]) -> usize {
    events(out)
        .into_iter()
        .filter(|e| {
            matches!(
                e,
                AppleEvent::SearchResults { .. }
                    | AppleEvent::SearchFailed { .. }
                    | AppleEvent::SearchArt { .. }
                    | AppleEvent::TrackArtists(_)
            )
        })
        .count()
}

#[test]
fn a_search_in_flight_at_sign_out_or_a_new_sign_in_is_never_reported_and_a_fresh_one_works() {
    for new_sign_in in [false, true] {
        let mut rig = new_rig(&[]);
        {
            let mut a = rig.link.0.lock().unwrap();
            a.hold_search = true;
            a.search_art = Art::Own;
        }
        rig.send(search(7));
        wait_for_request(&mut rig, "/search");
        assert!(
            rig.worker
                .waiting
                .iter()
                .any(|w| matches!(w, Waiting::Search(7, _))),
            "the search is waiting"
        );
        if new_sign_in {
            rig.send(auth(AuthState::SignedIn));
            rig.send(auth(AuthState::SignedOut));
            rig.send(auth(AuthState::SignedIn));
        } else {
            rig.send(WorkerMsg::Requests(vec![AppleRequest::SignOut]));
        }
        assert!(
            !rig.worker
                .waiting
                .iter()
                .any(|w| matches!(w, Waiting::Search(..))),
            "new_sign_in {new_sign_in}"
        );
        release(&rig);
        let late = rig.drain(Duration::from_millis(300));
        assert_eq!(search_traffic(&late), 0, "{late:?}");
        assert_eq!(rig.fetcher.count.load(Ordering::SeqCst), 0, "no cover");
        // After the reconnect a new search works as usual, with its artists and covers.
        rig.link.0.lock().unwrap().hold_search = false;
        rig.send(search(8));
        let out = rig.until(|seen| !pairs(seen).is_empty() && !covers(seen).is_empty());
        assert!(
            events(&out)
                .iter()
                .any(|e| matches!(e, AppleEvent::SearchResults { query_id: 8, .. })),
            "{out:?}"
        );
        assert!(
            events(&out)
                .iter()
                .all(|e| !matches!(e, AppleEvent::SearchResults { query_id: 7, .. }))
        );
    }
}

/// What a playback lookup tells the router: track metadata and artist links.
fn lookup_traffic(out: &[WorkerOut]) -> usize {
    events(out)
        .into_iter()
        .filter(|e| matches!(e, AppleEvent::Tracks(_) | AppleEvent::TrackArtists(_)))
        .count()
}

#[test]
fn a_playback_lookup_in_flight_at_sign_out_or_a_new_sign_in_tells_the_router_nothing() {
    for new_sign_in in [false, true] {
        let mut rig = new_rig(&["a2"]);
        {
            let mut a = rig.link.0.lock().unwrap();
            a.hold_lookup = true;
            a.lookup_artists = true;
        }
        rig.send(load(
            Some(slot(1, "a1")),
            [Some(slot(2, "a2")), Some(slot(3, "a3"))],
        ));
        wait_for_request(&mut rig, "/songs");
        assert!(
            rig.worker
                .waiting
                .iter()
                .any(|w| matches!(w, Waiting::Lookup(..))),
            "the lookup is waiting"
        );
        if new_sign_in {
            rig.send(auth(AuthState::SignedIn));
            rig.send(auth(AuthState::SignedOut));
            rig.send(auth(AuthState::SignedIn));
        } else {
            rig.send(WorkerMsg::Requests(vec![AppleRequest::SignOut]));
        }
        release(&rig);
        let late = rig.drain(Duration::from_millis(300));
        assert_eq!(
            lookup_traffic(&late),
            0,
            "no track and no artist link of the old account: {late:?}"
        );
        assert!(
            !events(&late)
                .iter()
                .any(|e| matches!(e, AppleEvent::Report(PlayerReport::Accepted { .. }))),
            "the old answer confirms nothing"
        );
        // The same account asks again for a fresh playback window: its lookup works as usual.
        rig.link.0.lock().unwrap().hold_lookup = false;
        rig.send(load(
            Some(slot(11, "a1")),
            [Some(slot(12, "a2")), Some(slot(13, "a3"))],
        ));
        let out = rig.until(|seen| {
            lookup_traffic(seen) == 2
                && events(seen)
                    .iter()
                    .any(|e| matches!(e, AppleEvent::Report(PlayerReport::Accepted { .. })))
        });
        assert!(
            events(&out)
                .iter()
                .any(|e| matches!(e, AppleEvent::Tracks(tracks) if tracks.len() == 1)),
            "{out:?}"
        );
        assert_eq!(pairs(&out), [("a2".to_owned(), "aa2".to_owned())]);
    }
}

#[test]
fn an_old_playback_answer_is_dropped_and_the_engine_asks_again_for_what_it_still_waits_for() {
    let mut rig = new_rig(&["a2"]);
    {
        let mut a = rig.link.0.lock().unwrap();
        a.hold_lookup = true;
        a.lookup_artists = true;
    }
    rig.send(load(
        Some(slot(1, "a1")),
        [Some(slot(2, "a2")), Some(slot(3, "a3"))],
    ));
    wait_for_request(&mut rig, "/songs");
    rig.send(WorkerMsg::Requests(vec![AppleRequest::SignOut]));
    release(&rig);
    let late = rig.drain(Duration::from_millis(200));
    assert_eq!(lookup_traffic(&late), 0, "{late:?}");
    // The same window is still the engine's: after its back-off it asks again, and the new answer is taken.
    rig.link.0.lock().unwrap().hold_lookup = false;
    let out = rig.until(|seen| lookup_traffic(seen) == 2);
    assert_eq!(pairs(&out), [("a2".to_owned(), "aa2".to_owned())]);
    assert!(
        events(&out)
            .iter()
            .any(|e| matches!(e, AppleEvent::Report(PlayerReport::Accepted { .. })))
    );
}

#[test]
fn a_playback_lookup_that_still_waits_for_its_storefront_at_sign_out_is_not_read() {
    let mut rig = new_rig(&["a2"]);
    rig.link.0.lock().unwrap().lookup_artists = true;
    rig.send(load(
        Some(slot(1, "a1")),
        [Some(slot(2, "a2")), Some(slot(3, "a3"))],
    ));
    assert!(
        rig.worker
            .waiting
            .iter()
            .any(|w| matches!(w, Waiting::Storefront(_, _, AfterStorefront::Lookup(..))))
    );
    rig.send(WorkerMsg::Requests(vec![AppleRequest::SignOut]));
    let late = rig.drain(Duration::from_millis(300));
    assert_eq!(lookup_traffic(&late), 0, "{late:?}");
    assert!(
        rig.sent().iter().all(|p| !p.ends_with("/songs")),
        "{:?}",
        rig.sent()
    );
}

/// The sign-in evidence in some output.
fn evidence_events(out: &[WorkerOut]) -> usize {
    events(out)
        .into_iter()
        .filter(|e| matches!(e, AppleEvent::Account(AppleAccount::SignedIn(_))))
        .count()
}

fn signed_in_rig(playable: &[&'static str]) -> Rig {
    let mut rig = new_rig(playable);
    rig.send(auth(AuthState::SignedIn));
    rig.until(|seen| evidence_events(seen) == 1);
    rig
}

#[test]
fn a_sign_out_the_helper_reports_retires_the_playback_lookups_in_flight() {
    // The second round starts after an expired authorization, when the worker already took the account for signed out.
    for already_taken_for_signed_out in [false, true] {
        let mut rig = signed_in_rig(&["a2"]);
        {
            let mut a = rig.link.0.lock().unwrap();
            a.hold_lookup = true;
            a.lookup_artists = true;
        }
        rig.send(load(
            Some(slot(1, "a1")),
            [Some(slot(2, "a2")), Some(slot(3, "a3"))],
        ));
        wait_for_request(&mut rig, "/songs");
        let before = rig.worker.account_gen;
        if already_taken_for_signed_out {
            rig.worker.signed_in = false;
        }
        rig.send(auth(AuthState::SignedOut));
        assert_ne!(rig.worker.account_gen, before, "the account ended");
        assert!(
            rig.worker.storefront.is_none(),
            "the signed out account's storefront is forgotten"
        );
        release(&rig);
        let late = rig.drain(Duration::from_millis(300));
        assert_eq!(
            lookup_traffic(&late),
            0,
            "no track and no artist link of the signed out account: {late:?}"
        );
        assert!(
            !events(&late)
                .iter()
                .any(|e| matches!(e, AppleEvent::Report(_))),
            "and no confirmation: {late:?}"
        );
        // The same account signs in again: a new lookup works as usual.
        rig.link.0.lock().unwrap().hold_lookup = false;
        rig.send(auth(AuthState::SignedIn));
        rig.send(load(
            Some(slot(11, "a1")),
            [Some(slot(12, "a2")), Some(slot(13, "a3"))],
        ));
        let out = rig.until(|seen| {
            lookup_traffic(seen) == 2
                && events(seen)
                    .iter()
                    .any(|e| matches!(e, AppleEvent::Report(PlayerReport::Accepted { .. })))
        });
        assert_eq!(pairs(&out), [("a2".to_owned(), "aa2".to_owned())]);
    }
}

#[test]
fn the_page_s_sign_out_forgets_the_storefront_of_the_account() {
    let mut rig = signed_in_rig(&[]);
    assert!(rig.worker.storefront.is_some(), "read for the evidence");
    rig.send(WorkerMsg::Requests(vec![AppleRequest::SignOut]));
    assert!(rig.worker.storefront.is_none());
}

#[test]
fn a_storefront_read_that_an_account_change_outdated_is_not_kept_and_the_engine_asks_again() {
    let mut rig = new_rig(&["a2"]);
    rig.link.0.lock().unwrap().hold_storefront = true;
    rig.send(load(
        Some(slot(1, "a1")),
        [Some(slot(2, "a2")), Some(slot(3, "a3"))],
    ));
    wait_for_request(&mut rig, "/v1/me/storefront");
    rig.send(WorkerMsg::Requests(vec![AppleRequest::SignOut]));
    release(&rig);
    let late = rig.drain(Duration::from_millis(300));
    assert!(
        rig.worker.storefront.is_none(),
        "the old read must not fill the cache"
    );
    assert!(rig.sent().iter().all(|p| !p.ends_with("/songs")));
    assert_eq!(lookup_traffic(&late), 0, "{late:?}");
    // The engine still waits for its items: after its back-off it asks again, reads the storefront for itself, and is answered.
    rig.link.0.lock().unwrap().hold_storefront = false;
    let out = rig.until(|seen| {
        events(seen)
            .iter()
            .any(|e| matches!(e, AppleEvent::Report(PlayerReport::Accepted { .. })))
    });
    assert!(lookup_traffic(&out) >= 1, "{out:?}");
    assert!(rig.worker.storefront.is_some());
    // The same for a sign-out that the helper reports.
    let mut rig = new_rig(&["a2"]);
    rig.link.0.lock().unwrap().hold_storefront = true;
    rig.send(auth(AuthState::SignedIn));
    rig.send(load(
        Some(slot(1, "a1")),
        [Some(slot(2, "a2")), Some(slot(3, "a3"))],
    ));
    wait_for_request(&mut rig, "/v1/me/storefront");
    rig.send(auth(AuthState::SignedOut));
    release(&rig);
    rig.drain(Duration::from_millis(300));
    assert!(rig.worker.storefront.is_none());
}

#[test]
fn the_evidence_of_a_sign_in_that_a_sign_out_outdated_is_never_reported() {
    // The storefront read is still waiting, then the library read.
    for hold_library in [false, true] {
        let mut rig = new_rig(&[]);
        {
            let mut a = rig.link.0.lock().unwrap();
            a.hold_storefront = !hold_library;
            a.hold_library = hold_library;
        }
        rig.send(auth(AuthState::SignedIn));
        wait_for_request(
            &mut rig,
            if hold_library {
                "/v1/me/library/songs"
            } else {
                "/v1/me/storefront"
            },
        );
        rig.send(auth(AuthState::SignedOut));
        release(&rig);
        let late = rig.drain(Duration::from_millis(300));
        assert_eq!(
            evidence_events(&late),
            0,
            "hold_library {hold_library}: {late:?}"
        );
        assert!(rig.worker.storefront.is_none() || hold_library);
        // The next sign-in reads its own evidence.
        {
            let mut a = rig.link.0.lock().unwrap();
            a.hold_storefront = false;
            a.hold_library = false;
        }
        rig.send(auth(AuthState::SignedIn));
        let out = rig.until(|seen| evidence_events(seen) == 1);
        assert_eq!(evidence_events(&out), 1);
    }
}

#[test]
fn a_search_that_still_waits_for_its_storefront_at_sign_out_is_dropped() {
    let mut rig = new_rig(&[]);
    rig.send(search(7));
    assert!(
        rig.worker
            .waiting
            .iter()
            .any(|w| matches!(w, Waiting::Storefront(_, _, AfterStorefront::Search(7, _))))
    );
    rig.send(WorkerMsg::Requests(vec![AppleRequest::SignOut]));
    let late = rig.drain(Duration::from_millis(300));
    assert_eq!(search_traffic(&late), 0, "{late:?}");
    assert!(rig.sent().iter().all(|p| !p.ends_with("/search")));
}

#[test]
fn an_artist_read_that_still_waits_for_its_storefront_at_sign_out_is_dropped() {
    let mut rig = new_rig(&[]);
    rig.send(artist_request(9, "5765"));
    assert!(
        rig.worker
            .waiting
            .iter()
            .any(|w| matches!(w, Waiting::Storefront(_, _, AfterStorefront::Artist(9, _))))
    );
    rig.send(WorkerMsg::Requests(vec![AppleRequest::SignOut]));
    let late = rig.drain(Duration::from_millis(300));
    assert_eq!(artist_traffic(&late), 0, "{late:?}");
    assert!(rig.sent().iter().all(|p| !p.contains("/artists/")));
}

#[test]
fn the_artists_of_results_in_flight_at_sign_out_are_never_reported() {
    let mut rig = new_rig(&[]);
    rig.link.0.lock().unwrap().hold_refs = true;
    rig.send(search(7));
    rig.until(|seen| {
        events(seen)
            .iter()
            .any(|e| matches!(e, AppleEvent::SearchResults { .. }))
    });
    wait_for_request(&mut rig, "/songs");
    assert!(
        rig.worker
            .waiting
            .iter()
            .any(|w| matches!(w, Waiting::Artists(_)))
    );
    rig.send(WorkerMsg::Requests(vec![AppleRequest::SignOut]));
    assert!(
        !rig.worker
            .waiting
            .iter()
            .any(|w| matches!(w, Waiting::Artists(_)))
    );
    release(&rig);
    let late = rig.drain(Duration::from_millis(300));
    assert_eq!(artist_traffic(&late), 0, "{late:?}");
}

#[test]
fn a_page_for_another_artist_than_the_one_asked_for_is_a_failure_and_names_nothing() {
    let mut rig = new_rig(&[]);
    {
        let mut a = rig.link.0.lock().unwrap();
        a.artist_answers_as = Some("9999".into());
        a.artist_songs = vec!["201".into()];
        a.artist_albums = vec!["301".into()];
        a.artist_art = Art::Own;
    }
    rig.send(artist_request(9, "5765"));
    let out = rig.until(|seen| !events(seen).is_empty());
    assert!(
        matches!(
            events(&out)[..],
            [AppleEvent::ArtistFailed {
                request: 9,
                failure: AppleArtistFailure::AppleUnavailable
            }]
        ),
        "{out:?}"
    );
    let more = rig.drain(Duration::from_millis(300));
    assert_eq!(
        artist_traffic(&more),
        0,
        "no songs, artists or pictures: {more:?}"
    );
    assert_eq!(rig.fetcher.count.load(Ordering::SeqCst), 0);
}

#[test]
fn artist_lookups_after_a_search_leave_two_catalog_slots_free() {
    let mut rig = new_rig(&[]);
    rig.link.0.lock().unwrap().hold_refs = true;
    let ids = numbered("7", 25);
    let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    answer_search(&rig, &refs, Art::None);
    let lookups = |rig: &Rig| rig.sent().iter().filter(|p| p.ends_with("/songs")).count();
    rig.send(search(7));
    rig.until(|seen| {
        events(seen)
            .iter()
            .any(|e| matches!(e, AppleEvent::SearchResults { .. }))
    });
    wait_for_request(&mut rig, "/songs");
    rig.drain(Duration::from_millis(100));
    assert_eq!(lookups(&rig), 2, "two lookups for 25 results");
    assert_eq!(rig.worker.catalog.in_flight(), 2);
    // Another search while both wait: its results arrive, and no lookup takes a third slot.
    rig.send(search(8));
    rig.until(|seen| {
        events(seen)
            .iter()
            .any(|e| matches!(e, AppleEvent::SearchResults { query_id: 8, .. }))
    });
    rig.drain(Duration::from_millis(100));
    assert_eq!(
        lookups(&rig),
        2,
        "no more lookups while two slots are in use"
    );
    assert!(rig.worker.catalog.in_flight() <= 2);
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
