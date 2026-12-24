//! A Banana account in the app: sign-in through the listener's own browser, the songs they play and like going to the
//! Banana website, and likes from the website coming back. Only in builds with the `accounts` feature, off in public
//! builds, and only for a listener who signed in and left Sync on. Without that nothing here sends anything.
//!
//! The core thread owns [`Account`]. Network calls run one at a time on a worker thread ([`net`]) and come back as
//! [`AccountMsg::Net`]. The device key lives only in Windows Credential Manager and in the request header to the site:
//! never in the page, a log, a file or an add-on's environment.

mod net;
#[cfg(test)]
mod tests;

use crate::core_thread::CoreMsg;
use banana_account::{LikeBook, LikeChange, Outbox, Play, Song, Source};
use banana_core::ids::TrackIdentity;
use banana_host::{ListenEvent, ListenId, ListenSong, Router, Sources};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use zeroize::Zeroizing;

pub use net::Done;

/// The page's account script, injected only in builds with the feature.
pub const PAGE_SCRIPT: &str = include_str!("../assets/account/account.js");
/// The file with what waits to be sent and what Banana knows of the site's likes. No secret is in it.
const STATE_FILE: &str = "account.json";
const KEY_TARGET: &str = "Banana.Account.v1";
const REVOKE_TARGET: &str = "Banana.Account.Revoke.v1";
/// Waits after a failed call, then 60 minutes between tries.
const BACKOFF: [Duration; 4] = [
    Duration::from_secs(60),
    Duration::from_secs(120),
    Duration::from_secs(300),
    Duration::from_secs(900),
];
const LONGEST_WAIT: Duration = Duration::from_secs(3600);
/// A new play or like goes out this long after the last one, so a few go together.
const SEND_AFTER: Duration = Duration::from_secs(30);
const LIKES_EVERY: Duration = Duration::from_secs(600);
const STATE_EVERY: Duration = Duration::from_secs(900);
const SAVE_EVERY: Duration = Duration::from_secs(5);
/// The most like changes one page frame may carry.
const MAX_PAGE_CHANGES: usize = 50;

/// Where the site is. Fixed when Banana is built (`BANANA_ACCOUNT_SITE`, https only). A `cdp-test` build may point it
/// at a server on this PC (`http://localhost:<port>` or `http://127.0.0.1:<port>`) through the environment; that build
/// opens no browser and shows the connect address to the test instead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Site {
    pub base: String,
    pub local: bool,
}

impl Site {
    pub fn from_build() -> Option<Self> {
        if cfg!(feature = "cdp-test")
            && let Some(local) = std::env::var("BANANA_ACCOUNT_SITE")
                .ok()
                .and_then(|v| Self::local(&v))
        {
            return Some(local);
        }
        Self::public(option_env!("BANANA_ACCOUNT_SITE")?)
    }

    fn public(text: &str) -> Option<Self> {
        let host = text.strip_prefix("https://")?.trim_end_matches('/');
        let good = !host.is_empty()
            && host.len() <= 100
            && host
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-');
        good.then(|| Self {
            base: format!("https://{host}"),
            local: false,
        })
    }

    fn local(text: &str) -> Option<Self> {
        let rest = text
            .strip_prefix("http://localhost:")
            .or_else(|| text.strip_prefix("http://127.0.0.1:"))?;
        let port: u16 = rest.trim_end_matches('/').parse().ok()?;
        (port > 0).then(|| Self {
            base: format!("http://localhost:{port}"),
            local: true,
        })
    }
}

/// Test builds with their own data folder keep their own key, so two test copies never share one or touch Banana's.
fn credential_suffix() -> String {
    if !cfg!(feature = "cdp-test") {
        return String::new();
    }
    let Some(dir) = std::env::var_os("BANANA_DATA_DIR") else {
        return String::new();
    };
    // FNV-1a: a short, stable name for the folder, not a secret.
    let mut hash: u32 = 0x811c_9dc5;
    for byte in dir.to_string_lossy().bytes() {
        hash = (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
    }
    format!(".Test.{hash:08x}")
}

#[derive(Debug)]
pub enum AccountMsg {
    Page(PageRequest),
    Net(Done),
}

/// What the page may ask. Everything in it is checked again here.
#[derive(Debug, PartialEq)]
pub enum PageRequest {
    Status,
    SignIn,
    Cancel,
    SignOut,
    Sync(bool),
    /// The answer to "Also add the songs you already like?", with those likes when the answer is yes.
    Old(bool, Vec<PageLike>),
    Likes(Vec<PageLike>),
    /// Site likes the page has put in Banana's own lists, by the site's song id.
    Applied(Vec<String>),
    /// The PC's offset from UTC in minutes, from the page's clock.
    Tz(i16),
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PageLike {
    title: String,
    artist: String,
    #[serde(default)]
    album: String,
    #[serde(default)]
    length_ms: Option<u32>,
    source: Source,
    #[serde(default, rename = "ref")]
    reference: Option<String>,
    liked: bool,
    /// Milliseconds since 1970, from the page. Ignored when it lies in the future.
    #[serde(default)]
    at: Option<u64>,
}

impl PageLike {
    fn song(&self) -> Option<Song> {
        Song::new(
            &self.title,
            &self.artist,
            Some(&self.album),
            self.length_ms,
            self.source,
            self.reference.as_deref(),
        )
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    v: u16,
    id: u32,
    sender: String,
    op: String,
    payload: Payload,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Payload {
    #[serde(rename = "do")]
    what: String,
    #[serde(default)]
    on: Option<bool>,
    #[serde(default)]
    changes: Option<Vec<PageLike>>,
    #[serde(default)]
    ids: Option<Vec<String>>,
    #[serde(default)]
    minutes: Option<i16>,
}

/// The page's account frame in `body`, if it is one.
pub fn page_request(body: &str) -> Option<PageRequest> {
    if body.len() > 64 * 1024 || !body.contains("\"account\"") {
        return None;
    }
    let envelope: Envelope = serde_json::from_str(body).ok()?;
    if envelope.v != 1 || envelope.id == 0 || envelope.sender != "ui" || envelope.op != "account" {
        return None;
    }
    let Payload {
        what,
        on,
        changes,
        ids,
        minutes,
    } = envelope.payload;
    let changes = changes.filter(|c| c.len() <= MAX_PAGE_CHANGES);
    match (what.as_str(), on, changes, ids, minutes) {
        ("status", None, None, None, None) => Some(PageRequest::Status),
        ("signIn", None, None, None, None) => Some(PageRequest::SignIn),
        ("cancel", None, None, None, None) => Some(PageRequest::Cancel),
        ("signOut", None, None, None, None) => Some(PageRequest::SignOut),
        ("sync", Some(on), None, None, None) => Some(PageRequest::Sync(on)),
        ("old", Some(add), changes, None, None) => {
            Some(PageRequest::Old(add, changes.unwrap_or_default()))
        }
        ("likes", None, Some(changes), None, None) => Some(PageRequest::Likes(changes)),
        ("applied", None, None, Some(ids), None)
            if ids.len() <= 500 && ids.iter().all(|id| site_id(id)) =>
        {
            Some(PageRequest::Applied(ids))
        }
        ("tz", None, None, None, Some(minutes)) if (-840..=840).contains(&minutes) => {
            Some(PageRequest::Tz(minutes))
        }
        _ => None,
    }
}

/// The site's song ids: 1 to 32 of `a-z0-9`.
fn site_id(id: &str) -> bool {
    (1..=32).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// A like from the site that the page has not put in Banana's lists yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Incoming {
    song_id: String,
    song: Song,
    liked: bool,
}

/// What survives a restart, in `account.json`. The key is not in it.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Saved {
    handle: String,
    name: String,
    sync: bool,
    /// The first merge after sign-in has run: from then on, unlikes from the site apply too.
    merged: bool,
    /// The listener answered "Also add the songs you already like?".
    asked_old: bool,
    cursor: Option<String>,
    book: LikeBook,
    outbox: Outbox,
    /// Banana's own name for each song the site named back.
    site_keys: BTreeMap<String, String>,
    incoming: Vec<Incoming>,
}

/// The kinds of call, so an answer finds its way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Revoke,
    State,
    SetSync,
    Plays,
    LikesUp,
    LikesDown,
}

#[derive(Debug, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    SignedOut,
    Waiting,
    SignedIn,
}

/// What went wrong, for the Settings row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Problem {
    Offline,
    TooOld,
    SignedOutOnSite,
    SignInFailed,
}

/// The status the page shows.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Status<'a> {
    available: bool,
    state: &'static str,
    #[serde(skip_serializing_if = "str::is_empty")]
    handle: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    name: &'a str,
    sync: bool,
    history_paused: bool,
    waiting_plays: usize,
    dropped_plays: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    problem: Option<&'static str>,
    ask_old: bool,
    /// Only in test builds against a server on this PC, which open no browser.
    #[serde(skip_serializing_if = "Option::is_none")]
    connect_url: Option<&'a str>,
    likes_in: &'a [Incoming],
    /// Test builds only: the play followed now and how much of it was heard, for the running-copy checks.
    #[serde(skip_serializing_if = "Option::is_none")]
    test_heard: Option<(bool, bool, u64)>,
}

/// One time through the current song, while it is followed.
#[derive(Debug)]
struct Following {
    listen_play: u32,
    play: Play,
    heard: u64,
}

pub struct Account {
    site: Option<Site>,
    key_target: String,
    revoke_target: String,
    file: Option<PathBuf>,
    jobs: Option<mpsc::Sender<net::Job>>,
    phase: Phase,
    token: Option<Zeroizing<String>>,
    revoke: Option<Zeroizing<String>>,
    saved: Saved,
    history_paused: bool,
    problem: Option<Problem>,
    connect_url: Option<String>,
    busy: Option<Kind>,
    failures: usize,
    next_try: Option<Instant>,
    next_plays: Option<Instant>,
    next_likes_up: Option<Instant>,
    next_likes_down: Option<Instant>,
    next_state: Option<Instant>,
    sync_told: bool,
    tracker: Option<ListenId>,
    following: Option<Following>,
    tz: i16,
    dirty: bool,
    last_save: Option<Instant>,
    shown: Option<String>,
}

impl std::fmt::Debug for Account {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Account")
            .field("phase", &self.phase)
            .finish_non_exhaustive()
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// A random UUID (version 4), from the system's random source.
fn uuid() -> Option<String> {
    let mut b = *banana_win32::random_bytes::<16>()?;
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex: String = b.iter().map(|byte| format!("{byte:02x}")).collect();
    Some(format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    ))
}

/// What the site may hear of a song Banana plays: the PC's songs without any id, the services' songs with their public
/// song id. Add-on songs of another service are not sent.
pub fn song_of(song: &ListenSong) -> Option<Song> {
    let (source, reference) = match &song.identity {
        TrackIdentity::Local(_) => (Source::Pc, None),
        TrackIdentity::Catalog(id) => (Source::Apple, Some(id.as_str().to_owned())),
        TrackIdentity::LibraryUpload(_) => (Source::Apple, None),
        TrackIdentity::SoundCloud(link) => (Source::Soundcloud, Some(link.as_str().to_owned())),
        TrackIdentity::Addon(track) if track.source() == "spotify" => (
            Source::Spotify,
            track.id().rsplit(':').next().map(str::to_owned),
        ),
        TrackIdentity::Addon(_) => return None,
    };
    Song::new(
        &song.title,
        &song.artist,
        song.album.as_deref(),
        song.duration_ms,
        source,
        reference.as_deref(),
    )
}

impl Account {
    pub fn new(back: mpsc::Sender<CoreMsg>, data_dir: Option<&Path>) -> Self {
        let site = Site::from_build();
        let suffix = credential_suffix();
        let mut account = Self {
            jobs: site
                .as_ref()
                .and_then(|site| net::start(site.clone(), back)),
            site,
            key_target: format!("{KEY_TARGET}{suffix}"),
            revoke_target: format!("{REVOKE_TARGET}{suffix}"),
            file: data_dir.map(|dir| dir.join(STATE_FILE)),
            phase: Phase::SignedOut,
            token: None,
            revoke: None,
            saved: Saved::default(),
            history_paused: false,
            problem: None,
            connect_url: None,
            busy: None,
            failures: 0,
            next_try: None,
            next_plays: None,
            next_likes_up: None,
            next_likes_down: None,
            next_state: None,
            sync_told: true,
            tracker: None,
            following: None,
            tz: 0,
            dirty: false,
            last_save: None,
            shown: None,
        };
        if account.jobs.is_none() {
            return account;
        }
        account.revoke = read_text(&account.revoke_target);
        account.token = read_text(&account.key_target);
        if account.token.is_some() {
            account.saved = account.read_file();
            account.phase = Phase::SignedIn;
            let now = Instant::now();
            account.next_state = Some(now);
            account.next_likes_down = Some(now);
            account.next_plays = Some(now);
            account.next_likes_up = Some(now);
        }
        account
    }

    fn available(&self) -> bool {
        self.jobs.is_some()
    }

    fn read_file(&self) -> Saved {
        let Some(file) = &self.file else {
            return Saved::default();
        };
        let Ok(text) = fs::read_to_string(file) else {
            return Saved::default();
        };
        let mut saved: Saved = serde_json::from_str(&text).unwrap_or_default();
        // The outbox goes through its own checks and limits again, as for any file edited by hand.
        saved.outbox = Outbox::from_json(&serde_json::to_string(&saved.outbox).unwrap_or_default());
        saved
            .incoming
            .retain(|i| site_id(&i.song_id) && i.song.checked().is_some());
        saved.incoming.truncate(500);
        saved
    }

    fn save(&mut self, now: Instant, force: bool) {
        if !self.dirty
            || (!force
                && self
                    .last_save
                    .is_some_and(|at| now.duration_since(at) < SAVE_EVERY))
        {
            return;
        }
        let Some(file) = &self.file else {
            return;
        };
        self.dirty = false;
        self.last_save = Some(now);
        if self.phase != Phase::SignedIn {
            let _ = fs::remove_file(file);
            return;
        }
        let Ok(text) = serde_json::to_string(&self.saved) else {
            return;
        };
        let part = file.with_extension("json.part");
        if fs::write(&part, text).is_ok() {
            let _ = fs::rename(&part, file);
        }
    }

    fn signed_in(&self) -> bool {
        self.phase == Phase::SignedIn && self.token.is_some()
    }

    /// Plays are counted and sent only while signed in, with Sync on and history not paused on the site.
    fn counting(&self) -> bool {
        self.signed_in() && self.saved.sync && !self.history_paused
    }

    pub fn handle(&mut self, message: AccountMsg, router: &mut Router) {
        match message {
            AccountMsg::Page(request) => self.page(request, router),
            AccountMsg::Net(done) => self.done(done, router),
        }
        self.shown = None;
    }

    fn page(&mut self, request: PageRequest, router: &mut Router) {
        if !self.available() {
            return;
        }
        let now = Instant::now();
        match request {
            PageRequest::Status => {}
            PageRequest::Tz(minutes) => self.tz = minutes,
            PageRequest::SignIn if self.phase == Phase::SignedOut => {
                self.problem = None;
                self.phase = Phase::Waiting;
                self.send(net::Job::SignIn);
            }
            PageRequest::SignIn => {}
            PageRequest::Cancel if self.phase == Phase::Waiting => {
                net::cancel_sign_in();
                self.phase = Phase::SignedOut;
                self.connect_url = None;
            }
            PageRequest::Cancel => {}
            PageRequest::SignOut => self.sign_out(router, true),
            PageRequest::Sync(on) if self.signed_in() => {
                self.saved.sync = on;
                if !on {
                    // Nothing that waits may go later.
                    self.saved.outbox.clear_plays();
                    self.following = None;
                }
                self.sync_told = false;
                self.dirty = true;
            }
            PageRequest::Sync(_) => {}
            PageRequest::Old(add, likes) if self.signed_in() => {
                self.saved.asked_old = true;
                if add {
                    self.likes(likes, now);
                }
                self.dirty = true;
            }
            PageRequest::Old(..) => {}
            PageRequest::Likes(likes) => self.likes(likes, now),
            PageRequest::Applied(ids) => {
                self.saved.incoming.retain(|i| !ids.contains(&i.song_id));
                self.dirty = true;
            }
        }
    }

    /// Likes and unlikes made in Banana.
    fn likes(&mut self, likes: Vec<PageLike>, now: Instant) {
        if !self.signed_in() || !self.saved.sync {
            return;
        }
        let wall = now_ms();
        for like in likes {
            let Some(song) = like.song() else {
                continue;
            };
            let Some(op) = uuid() else {
                continue;
            };
            let at = like.at.filter(|at| *at <= wall).unwrap_or(wall);
            let change = self.saved.book.local(op, song, like.liked, at);
            self.saved.outbox.push_like(change);
            self.dirty = true;
        }
        self.next_likes_up = Some(
            self.next_likes_up
                .map_or(now + SEND_AFTER, |at| at.min(now + SEND_AFTER)),
        );
    }

    fn send(&mut self, job: net::Job) {
        if let Some(jobs) = &self.jobs {
            if let Some(kind) = job.kind() {
                self.busy = Some(kind);
            }
            let _ = jobs.send(job);
        }
    }

    /// Sign-out here (`ask_site`) cancels the key on the site too; a sign-out the site already made does not. What
    /// waited belonged to that account and goes.
    fn sign_out(&mut self, router: &mut Router, ask_site: bool) {
        if let Some(id) = self.tracker.take() {
            router.stop_listening(id);
        }
        self.following = None;
        if let Some(token) = self.token.take() {
            let _ = banana_win32::delete_generic_credential(&self.key_target);
            if ask_site {
                // Kept apart until the site has heard it, so a sign-out cut short finishes at the next start.
                let _ = banana_win32::write_generic_credential(
                    &self.revoke_target,
                    "Banana account sign-out",
                    token.as_bytes(),
                );
                self.revoke = Some(token);
            }
        }
        if self.phase == Phase::Waiting {
            net::cancel_sign_in();
        }
        self.phase = Phase::SignedOut;
        self.saved = Saved::default();
        self.history_paused = false;
        self.connect_url = None;
        self.dirty = true;
        self.save(Instant::now(), true);
    }

    fn done(&mut self, done: Done, router: &mut Router) {
        let now = Instant::now();
        match done {
            Done::Connect(url) => {
                self.connect_url = self.site.as_ref().filter(|s| s.local).map(|_| url)
            }
            Done::SignedIn {
                token,
                handle,
                name,
            } => {
                self.connect_url = None;
                if self.phase != Phase::Waiting {
                    return;
                }
                if banana_win32::write_generic_credential(
                    &self.key_target,
                    "Banana account",
                    token.as_bytes(),
                )
                .is_err()
                {
                    self.phase = Phase::SignedOut;
                    self.problem = Some(Problem::SignInFailed);
                    return;
                }
                self.token = Some(token);
                self.phase = Phase::SignedIn;
                self.saved = Saved {
                    handle,
                    name,
                    sync: true,
                    ..Saved::default()
                };
                self.problem = None;
                self.sync_told = false;
                self.next_state = Some(now);
                self.next_likes_down = Some(now);
                self.dirty = true;
            }
            Done::SignInFailed => {
                self.connect_url = None;
                if self.phase == Phase::Waiting {
                    self.phase = Phase::SignedOut;
                    self.problem = Some(Problem::SignInFailed);
                }
            }
            Done::Answer { kind, status, body } => {
                self.busy = None;
                self.answer(kind, status, &body, router, now);
            }
        }
    }

    fn failed(&mut self, now: Instant) {
        let wait = BACKOFF.get(self.failures).copied().unwrap_or(LONGEST_WAIT);
        self.failures += 1;
        self.next_try = Some(now + wait);
        self.problem = Some(Problem::Offline);
    }

    fn answer(&mut self, kind: Kind, status: u16, body: &str, router: &mut Router, now: Instant) {
        if kind == Kind::Revoke {
            // Done, or the site no longer knows the key: either way it's over.
            if matches!(status, 200..=299 | 401) {
                let _ = banana_win32::delete_generic_credential(&self.revoke_target);
                self.revoke = None;
            } else {
                self.failed(now);
            }
            return;
        }
        if !self.signed_in() {
            return;
        }
        match status {
            200..=299 => {}
            401 => {
                self.sign_out(router, false);
                self.problem = Some(Problem::SignedOutOnSite);
                return;
            }
            426 => {
                self.problem = Some(Problem::TooOld);
                self.next_try = Some(now + LONGEST_WAIT);
                return;
            }
            410 if kind == Kind::LikesDown => {
                // The site forgot changes this old: read everything again, adding only.
                self.saved.cursor = None;
                self.saved.merged = false;
                self.next_likes_down = Some(now);
                self.dirty = true;
                return;
            }
            400 if kind == Kind::Plays => {
                // A batch the site can't read at all would block every later play.
                let batch: Vec<String> = self
                    .saved
                    .outbox
                    .plays_batch()
                    .into_iter()
                    .map(|p| p.id)
                    .collect();
                self.saved.outbox.confirm_plays(&batch);
                self.dirty = true;
                return;
            }
            _ => return self.failed(now),
        }
        self.failures = 0;
        self.next_try = None;
        if self.problem == Some(Problem::Offline) {
            self.problem = None;
        }
        let value: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
        if let Some(paused) = value
            .get("historyPaused")
            .and_then(serde_json::Value::as_bool)
        {
            self.set_history_paused(paused);
        }
        match kind {
            Kind::Revoke => {}
            Kind::State | Kind::SetSync => {
                if kind == Kind::SetSync {
                    self.sync_told = true;
                }
                if let Some(handle) = value.get("handle").and_then(serde_json::Value::as_str) {
                    self.saved.handle = handle.chars().take(40).collect();
                }
                if let Some(name) = value.get("name").and_then(serde_json::Value::as_str) {
                    self.saved.name = name.chars().take(80).collect();
                }
                self.next_state = Some(now + STATE_EVERY);
                self.dirty = true;
            }
            Kind::Plays => {
                let ids: Vec<String> = ["accepted", "duplicate", "refused"]
                    .iter()
                    .filter_map(|k| value.get(*k).and_then(serde_json::Value::as_array))
                    .flatten()
                    .filter_map(|v| {
                        v.as_str()
                            .or_else(|| v.get("id").and_then(serde_json::Value::as_str))
                    })
                    .map(str::to_owned)
                    .collect();
                self.saved.outbox.confirm_plays(&ids);
                self.next_plays = (self.saved.outbox.waiting_plays() > 0).then_some(now);
                self.dirty = true;
            }
            Kind::LikesUp => {
                let mut done = Vec::new();
                let sent = self.saved.outbox.likes_batch();
                for result in value
                    .get("results")
                    .and_then(serde_json::Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let Some(op) = result.get("opId").and_then(serde_json::Value::as_str) else {
                        continue;
                    };
                    done.push(op.to_owned());
                    if let (Some(song_id), Some(change)) = (
                        result
                            .get("songId")
                            .and_then(serde_json::Value::as_str)
                            .filter(|id| site_id(id)),
                        sent.iter().find(|c| c.op_id == op),
                    ) {
                        self.saved
                            .site_keys
                            .insert(song_id.to_owned(), change.song.key());
                    }
                }
                self.saved.outbox.confirm_likes(&done);
                self.next_likes_up = (self.saved.outbox.waiting_likes() > 0).then_some(now);
                self.next_likes_down = Some(now);
                self.dirty = true;
            }
            Kind::LikesDown => self.likes_down(&value, now),
        }
    }

    fn set_history_paused(&mut self, paused: bool) {
        if paused && !self.history_paused {
            // Plays from a paused time would show up later.
            self.saved.outbox.clear_plays();
            self.following = None;
            self.dirty = true;
        }
        self.history_paused = paused;
    }

    fn likes_down(&mut self, value: &serde_json::Value, now: Instant) {
        let first = !self.saved.merged;
        for change in value
            .get("changes")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(song_id) = change
                .get("songId")
                .and_then(serde_json::Value::as_str)
                .filter(|id| site_id(id))
            else {
                continue;
            };
            let Some(liked) = change.get("liked").and_then(serde_json::Value::as_bool) else {
                continue;
            };
            let at = change
                .get("at")
                .and_then(serde_json::Value::as_str)
                .and_then(parse_iso_ms)
                .unwrap_or(0);
            let Some(song) = change.get("song").and_then(site_song) else {
                continue;
            };
            let key = self
                .saved
                .site_keys
                .get(song_id)
                .cloned()
                .unwrap_or_else(|| song.key());
            if self
                .saved
                .book
                .remote_keyed(key, song_id, liked, at, first)
                .is_some()
            {
                self.saved.incoming.retain(|i| i.song_id != song_id);
                if self.saved.incoming.len() < 500 {
                    self.saved.incoming.push(Incoming {
                        song_id: song_id.to_owned(),
                        song,
                        liked,
                    });
                }
            }
        }
        if let Some(cursor) = value
            .get("cursor")
            .and_then(serde_json::Value::as_str)
            .filter(|c| c.len() <= 200)
        {
            self.saved.cursor = Some(cursor.to_owned());
        }
        let more = value
            .get("more")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        if !more {
            self.saved.merged = true;
        }
        self.next_likes_down = Some(if more { now } else { now + LIKES_EVERY });
        self.dirty = true;
    }

    /// The next moment [`Account::step`] has something to do.
    pub fn wake(&self, now: Instant) -> Option<Instant> {
        if !self.signed_in() && self.revoke.is_none() {
            return None;
        }
        // Plays are followed on the core thread's own tick; this only wakes for calls.
        [
            self.next_try,
            self.next_plays,
            self.next_likes_up,
            self.next_likes_down,
            self.next_state,
        ]
        .into_iter()
        .flatten()
        .min()
        .map(|at| at.max(now))
    }

    /// Follows the current song and starts the next call that is due.
    pub fn step(&mut self, router: &mut Router, now: Instant) {
        if !self.available() {
            return;
        }
        self.follow(router);
        self.save(now, false);
        if self.busy.is_some() || self.next_try.is_some_and(|at| at > now) {
            return;
        }
        self.next_try = None;
        if let Some(token) = &self.revoke {
            let token = token.clone();
            return self.send(net::Job::call(
                Kind::Revoke,
                "POST",
                "/api/v1/device/revoke",
                None,
                token,
            ));
        }
        let Some(token) = self.token.clone() else {
            return;
        };
        let due = |at: Option<Instant>| at.is_some_and(|at| at <= now);
        if !self.sync_told {
            let body =
                serde_json::json!({"sync": if self.saved.sync { "on" } else { "off" }}).to_string();
            return self.send(net::Job::call(
                Kind::SetSync,
                "PUT",
                "/api/v1/device/state",
                Some(body),
                token,
            ));
        }
        if due(self.next_state) {
            return self.send(net::Job::call(
                Kind::State,
                "GET",
                "/api/v1/device/state",
                None,
                token,
            ));
        }
        if !self.saved.sync {
            return;
        }
        if due(self.next_plays) && self.saved.outbox.waiting_plays() > 0 && !self.history_paused {
            let plays: Vec<serde_json::Value> = self
                .saved
                .outbox
                .plays_batch()
                .iter()
                .map(play_json)
                .collect();
            let body = serde_json::Value::Array(plays).to_string();
            return self.send(net::Job::call(
                Kind::Plays,
                "POST",
                "/api/v1/me/plays",
                Some(body),
                token,
            ));
        }
        if due(self.next_likes_up) && self.saved.outbox.waiting_likes() > 0 {
            let likes: Vec<serde_json::Value> = self
                .saved
                .outbox
                .likes_batch()
                .iter()
                .map(like_json)
                .collect();
            let body = serde_json::Value::Array(likes).to_string();
            return self.send(net::Job::call(
                Kind::LikesUp,
                "POST",
                "/api/v1/me/likes/changes",
                Some(body),
                token,
            ));
        }
        if due(self.next_likes_down) {
            let path = match &self.saved.cursor {
                Some(cursor) => format!("/api/v1/me/likes/changes?since={}", query_text(cursor)),
                None => "/api/v1/me/likes/changes".to_owned(),
            };
            self.send(net::Job::call(Kind::LikesDown, "GET", &path, None, token));
        }
    }

    /// The tracker's events and heard time become plays while counting, and nothing at all otherwise.
    fn follow(&mut self, router: &mut Router) {
        if !self.counting() {
            if let Some(id) = self.tracker.take() {
                router.stop_listening(id);
            }
            self.following = None;
            return;
        }
        let id = *self
            .tracker
            .get_or_insert_with(|| router.listen_to_songs(Sources::AllButDemo));
        for event in router.take_listen_events(id) {
            match event {
                ListenEvent::Start {
                    id: listen_play,
                    song,
                    ago_ms,
                    ..
                } => {
                    self.following = song_of(&song).zip(uuid()).map(|(song, play_id)| Following {
                        listen_play,
                        play: Play::new(play_id, song, now_ms().saturating_sub(ago_ms), self.tz),
                        heard: 0,
                    });
                }
                ListenEvent::End {
                    id: listen_play, ..
                } => {
                    if self
                        .following
                        .as_ref()
                        .is_some_and(|f| f.listen_play == listen_play)
                    {
                        self.hear(router, id);
                        self.following = None;
                    }
                }
                ListenEvent::Pause { .. }
                | ListenEvent::Resume { .. }
                | ListenEvent::Seek { .. } => {}
            }
        }
        self.hear(router, id);
    }

    fn hear(&mut self, router: &Router, id: ListenId) {
        let Some(following) = &mut self.following else {
            return;
        };
        let Some((listen_play, heard)) = router.listen_heard_now(id) else {
            return;
        };
        if listen_play != following.listen_play || heard <= following.heard {
            return;
        }
        let more = heard - following.heard;
        following.heard = heard;
        if let Some(record) = following.play.hear(more) {
            self.saved.outbox.push_play(record);
            let now = Instant::now();
            self.next_plays = Some(
                self.next_plays
                    .map_or(now + SEND_AFTER, |at| at.min(now + SEND_AFTER)),
            );
            self.dirty = true;
        }
    }

    /// The status for the page, when it changed.
    pub fn take_status(&mut self) -> Option<String> {
        let status = Status {
            available: self.available(),
            state: match self.phase {
                Phase::SignedOut => "signedOut",
                Phase::Waiting => "waiting",
                Phase::SignedIn => "signedIn",
            },
            handle: &self.saved.handle,
            name: &self.saved.name,
            sync: self.saved.sync,
            history_paused: self.history_paused,
            waiting_plays: self.saved.outbox.waiting_plays(),
            dropped_plays: self.saved.outbox.dropped_plays(),
            problem: self.problem.map(|p| match p {
                Problem::Offline => "offline",
                Problem::TooOld => "tooOld",
                Problem::SignedOutOnSite => "signedOutOnSite",
                Problem::SignInFailed => "signInFailed",
            }),
            ask_old: self.signed_in() && !self.saved.asked_old,
            connect_url: self.connect_url.as_deref(),
            likes_in: if self.signed_in() {
                &self.saved.incoming
            } else {
                &[]
            },
            test_heard: cfg!(feature = "cdp-test").then(|| {
                (
                    self.tracker.is_some(),
                    self.following.is_some(),
                    self.following.as_ref().map_or(0, |f| f.heard),
                )
            }),
        };
        let text = serde_json::to_string(&status).ok()?;
        if self.shown.as_deref() == Some(text.as_str()) {
            return None;
        }
        self.shown = Some(text.clone());
        Some(text)
    }

    /// At quit: the last state goes to disk, and one short try sends what waits.
    pub fn shut(&mut self, router: &mut Router) {
        self.follow(router);
        self.save(Instant::now(), true);
        if let (Some(token), true) = (self.token.clone(), self.saved.sync) {
            let plays: Vec<serde_json::Value> = self
                .saved
                .outbox
                .plays_batch()
                .iter()
                .map(play_json)
                .collect();
            if !plays.is_empty() && !self.history_paused {
                net::send_now(
                    self.site.as_ref(),
                    "/api/v1/me/plays",
                    &serde_json::Value::Array(plays).to_string(),
                    &token,
                );
            }
        }
    }
}

fn read_text(target: &str) -> Option<Zeroizing<String>> {
    let bytes = banana_win32::read_generic_credential(target).ok()??;
    let text = std::str::from_utf8(&bytes).ok()?;
    (!text.is_empty() && text.len() <= 512 && text.bytes().all(|b| b.is_ascii_graphic()))
        .then(|| Zeroizing::new(text.to_owned()))
}

/// A song the site sent, checked like any input.
fn site_song(value: &serde_json::Value) -> Option<Song> {
    let text = |k: &str| value.get(k).and_then(serde_json::Value::as_str);
    let source = match text("source") {
        Some("apple") => Source::Apple,
        Some("spotify") => Source::Spotify,
        Some("soundcloud") => Source::Soundcloud,
        _ => Source::Pc,
    };
    let length = value
        .get("lengthMs")
        .and_then(serde_json::Value::as_u64)
        .and_then(|ms| u32::try_from(ms).ok());
    Song::new(
        text("title")?,
        text("artist")?,
        text("album"),
        length,
        source,
        text("ref"),
    )
}

fn play_json(play: &banana_account::PlayRecord) -> serde_json::Value {
    serde_json::json!({
        "id": play.id,
        "at": iso(play.at_ms),
        "tz": play.tz_minutes,
        "heardMs": play.heard_ms,
        "song": play.song,
    })
}

fn like_json(change: &LikeChange) -> serde_json::Value {
    serde_json::json!({"opId": change.op_id, "song": change.song, "liked": change.liked, "at": iso(change.at_ms)})
}

/// A cursor the site gave, for a query: only plain characters pass, anything else is escaped.
fn query_text(text: &str) -> String {
    text.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// Milliseconds since 1970 as `2026-12-24T17:08:13.785Z`.
pub fn iso(ms: u64) -> String {
    let secs = ms / 1000;
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    let rest = secs % 86_400;
    // Howard Hinnant's days-to-civil.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60,
        ms % 1000
    )
}

/// `2026-12-24T17:08:13.785Z` (or without the fraction) as milliseconds since 1970.
pub fn parse_iso_ms(text: &str) -> Option<u64> {
    let b = text.as_bytes();
    if b.len() < 20
        || b[4] != b'-'
        || b[7] != b'-'
        || b[10] != b'T'
        || b[13] != b':'
        || b[16] != b':'
        || !text.ends_with('Z')
    {
        return None;
    }
    let num = |r: std::ops::Range<usize>| text.get(r)?.parse::<i64>().ok();
    let (year, month, day) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (hour, minute, second) = (num(11..13)?, num(14..16)?, num(17..19)?);
    let millis = match text.get(19..text.len() - 1)? {
        "" => 0,
        frac => {
            let digits = frac.strip_prefix('.')?;
            let first: String = digits.chars().chain("000".chars()).take(3).collect();
            first.parse::<i64>().ok()?
        }
    };
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    // Days-from-civil.
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(((days * 86_400 + hour * 3600 + minute * 60 + second) * 1000) + millis).ok()
}
