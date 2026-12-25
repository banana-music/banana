//! Listen together on one network, first step (the `listen-together` feature, off in normal builds).
//!
//! The core thread owns one [`Listen`]. As host it tells the guest which local song plays and where; as guest it finds
//! the same song among its own files and keeps its player with the host's: it loads, plays, pauses and seeks through the
//! router like a listener would. The network, pairing and the decisions live in `banana-listen`.
//!
//! The page talks to it with its own small frames (`listenTogether`), handled here and never by the router, and hears
//! back through `window.__bananaListen`. Its panel is [`PANEL_SCRIPT`], injected only in these builds.

use std::fs::File;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use banana_core::ids::{EntryId, TrackIdentity};
use banana_core::queue::Origin;
use banana_core::session::{Command, QueueSnapshot};
use banana_core::track::TrackMeta;
use banana_host::Router;
use banana_ipc::{Inbound, Outbound};
use banana_listen::clock::{Action, Follower, HostState, LocalState, Offset};
use banana_listen::code::Code;
use banana_listen::matching::{Candidate, best_match};
use banana_listen::net::{self, End, Event};
use banana_listen::relay;
use banana_listen::wire::{Song, ToGuest, ToHost};
use serde::{Deserialize, Serialize};

use crate::core_thread::CoreMsg;

mod internet;

/// The panel and its styles, run in the main page next to the bridge.
pub const PANEL_SCRIPT: &str = include_str!("../assets/listen/panel.js");

/// While a session is open the core loop looks at both players this often.
const STEP: Duration = Duration::from_millis(50);
/// The same link again within this counts once.
const LINK_REPEAT: Duration = Duration::from_secs(1);
/// Over the internet two states are at least this far apart.
const INTERNET_STATE_GAP: Duration = Duration::from_millis(100);
/// The host repeats where it is this often, even when nothing changed.
const STATE_EVERY: Duration = Duration::from_secs(1);
/// A host position further than this from where the last message put it is news (a seek, a stall).
const JUMP_MS: i64 = 15;
/// Pings: quickly at first to learn the clock, then now and then to follow it.
const FIRST_PINGS: u32 = 8;
const PING_FIRST: Duration = Duration::from_millis(250);
const PING_EVERY: Duration = Duration::from_secs(2);
/// The guest's own copy may end a little earlier: it does not start the song again in its last seconds.
const END_SLACK_MS: i64 = 2_000;
/// The guest looks a song up at most this often, and tells the host whether it has it once the song held this long.
const MATCH_EVERY: Duration = Duration::from_secs(1);
/// The file the measurements go to, when `BANANA_LISTEN_MEASURE` is set.
const MEASURE_FILE: &str = "listen-measure.csv";

#[derive(Debug)]
pub enum ListenMsg {
    Page(PageRequest),
    /// An event of session number `.0`. A session that was ended may still send one, seconds later over the internet:
    /// only the current session's count.
    Host(u32, Event<ToHost>),
    Guest(u32, Event<ToGuest>),
    /// A `banana-music://listen/…` link Windows gave Banana, at start or from a later start. It only fills the join
    /// field; joining waits for the listener's click.
    Link(String),
}

#[derive(Debug)]
pub enum PageRequest {
    /// A session on this network, or over the internet through Banana's server.
    Host {
        internet: bool,
    },
    /// A code: `ABC-DEF` on this network, `ROOM-SECRET` over the internet.
    Join(String),
    Leave,
    Status,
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
    code: Option<String>,
    #[serde(default)]
    over: Option<String>,
}

/// The page's listen together frame in `body`, if it is one.
pub fn page_request(body: &str) -> Option<PageRequest> {
    if body.len() > 512 || !body.contains("\"listenTogether\"") {
        return None;
    }
    let envelope: Envelope = serde_json::from_str(body).ok()?;
    if envelope.v != 1
        || envelope.id == 0
        || envelope.sender != "ui"
        || envelope.op != "listenTogether"
    {
        return None;
    }
    let Payload { what, code, over } = envelope.payload;
    match (what.as_str(), code, over.as_deref()) {
        ("host", None, None) => Some(PageRequest::Host { internet: false }),
        ("host", None, Some("internet")) => Some(PageRequest::Host { internet: true }),
        ("join", Some(code), None) => Some(PageRequest::Join(code)),
        ("leave", None, None) => Some(PageRequest::Leave),
        ("status", None, None) => Some(PageRequest::Status),
        _ => None,
    }
}

/// What the page shows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    /// `off`, `waiting` (host with a code), `joining`, `together` or `ended`.
    state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<String>,
    /// The host: guests in the session now, counted from the paired, open links (one at most today).
    #[serde(skip_serializing_if = "Option::is_none")]
    connected: Option<u8>,
    /// Wrong codes the host still takes.
    #[serde(skip_serializing_if = "Option::is_none")]
    left: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    artist: Option<String>,
    /// The guest lacks the song (the host hears it from the guest).
    missing: bool,
    /// The host plays something this step does not share (another service).
    unshared: bool,
    /// How far apart the players were last, in ms (positive: guest ahead).
    #[serde(skip_serializing_if = "Option::is_none")]
    off_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'static str>,
    /// This build can open a session over the internet.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    internet: bool,
    /// The session runs through Banana's server.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    over_internet: bool,
    /// A code a link brought, for the join field, with its number so the page fills it once.
    #[serde(skip_serializing_if = "Option::is_none")]
    offer: Option<Offer>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct Offer {
    n: u32,
    code: String,
}

fn reason(end: End) -> &'static str {
    match end {
        End::Closed => "closed",
        End::Left => "left",
        End::Lost | End::Refused => "lost",
        End::TooManyTries => "tooManyTries",
        End::Expired => "expired",
        End::NotFound => "notFound",
        End::WrongCode => "wrongCode",
        End::PortBusy => "portBusy",
        End::Failed => "failed",
    }
}

/// The host's side of an open session.
struct Leading {
    host: net::Host,
    over_internet: bool,
    joined: bool,
    /// Song number and the queue entry it stands for.
    n: u32,
    entry: Option<EntryId>,
    /// The guest heard about the current song.
    announced: bool,
    shared: bool,
    song: Option<Song>,
    /// What the last state message said: playing, position, when.
    sent: Option<(bool, i64, Instant)>,
    guest_has: Option<(u32, bool)>,
    off_ms: Option<i64>,
    wrong_left: Option<u8>,
}

/// The guest's side.
struct Following {
    guest: net::Guest,
    over_internet: bool,
    joined: bool,
    offset: Offset,
    pings: Vec<(u32, u64)>,
    next_ping: u32,
    ping_at: Instant,
    song: Option<(u32, Song)>,
    matched: Option<TrackMeta>,
    told: Option<u32>,
    state: Option<HostState>,
    follower: Follower,
    off_ms: Option<i64>,
    last_off_sent: Option<Instant>,
    /// The host's song number for which the guest's own song was paused, because the host plays nothing it shares.
    hushed: Option<u32>,
    /// The song number `matched` was looked up for, when the newest song arrived, and the last lookup.
    matched_n: Option<u32>,
    song_at: Instant,
    last_match: Option<Instant>,
}

enum Role {
    Off,
    Leading(Box<Leading>),
    Following(Box<Following>),
    Ended(&'static str, End),
}

pub struct Listen {
    back: mpsc::Sender<CoreMsg>,
    /// Banana's server, for a session over the internet. None in a test build without a server on this PC.
    place: Option<internet::Place>,
    /// The number of the current session; events of an earlier one are dropped.
    session: u32,
    /// The last code a link brought, and when, so the same link twice within a second counts once.
    offer: Option<(Offer, Instant)>,
    role: Role,
    epoch: Instant,
    shown: Option<Status>,
    measure: Option<File>,
}

impl std::fmt::Debug for Listen {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Listen").finish_non_exhaustive()
    }
}

fn sink<M: Send + 'static>(
    back: &mpsc::Sender<CoreMsg>,
    session: u32,
    wrap: fn(u32, Event<M>) -> ListenMsg,
) -> impl Fn(Event<M>) + Send + Sync + 'static {
    let back = Mutex::new(back.clone());
    move |event| {
        let _ = back
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(CoreMsg::Listen(wrap(session, event)));
    }
}

/// The current song as the router has it, and the engine's playhead when it belongs to that song.
struct Now {
    entry: Option<(EntryId, TrackMeta)>,
    /// The engine's reading, when it belongs to that song. `None` while it was not heard yet.
    head: Option<Head>,
}

#[derive(Clone, Copy)]
struct Head {
    /// As heard, `since` ago.
    heard_ms: u32,
    since: Duration,
    playing: bool,
    /// Moved on to now while it plays.
    now_ms: i64,
}

fn now_of(router: &Router, now: Instant) -> Now {
    let (entry, paused_at) = match router.current_only() {
        QueueSnapshot::Open {
            current: Some(view),
            playing,
            play_pending,
            position_ms,
            ..
        } => (
            Some((view.entry.id, view.entry.track)),
            (!playing && !play_pending).then_some(position_ms),
        ),
        _ => (None, None),
    };
    // A paused engine may let its output go, and its reading with it: then the router's position stands.
    let paused = paused_at.map(|position_ms| Head {
        heard_ms: position_ms,
        since: Duration::ZERO,
        playing: false,
        now_ms: i64::from(position_ms),
    });
    let head = router.playhead().and_then(|head| {
        let (id, _) = entry.as_ref()?;
        if head.entry != *id {
            return None;
        }
        let since = now.saturating_duration_since(head.at);
        let moved = if head.playing { since.as_micros() } else { 0 };
        Some(Head {
            heard_ms: head.position_ms,
            since,
            playing: head.playing,
            now_ms: i64::from(head.position_ms) + i64::try_from(moved / 1000).unwrap_or(0),
        })
    });
    let head = match (head, paused) {
        // A reading from before a pause or a seek the router already made says less than the router.
        (Some(head), Some(paused)) if head.playing || head.heard_ms != paused.heard_ms => {
            Some(paused)
        }
        (None, paused) => paused,
        (head, _) => head,
    };
    Now { entry, head }
}

impl Listen {
    pub fn new(back: mpsc::Sender<CoreMsg>, data_dir: Option<&Path>) -> Self {
        let measure = std::env::var_os("BANANA_LISTEN_MEASURE")
            .and(data_dir)
            .and_then(|dir| File::create(dir.join(MEASURE_FILE)).ok());
        Self {
            back,
            place: internet::Place::from_build(),
            session: 0,
            offer: None,
            role: Role::Off,
            epoch: Instant::now(),
            shown: None,
            measure,
        }
    }

    fn micros(&self, at: Instant) -> u64 {
        u64::try_from(at.saturating_duration_since(self.epoch).as_micros()).unwrap_or(u64::MAX)
    }

    /// When the core loop should look again, while a session is open.
    pub fn wake(&self, now: Instant) -> Option<Instant> {
        matches!(self.role, Role::Leading(_) | Role::Following(_)).then(|| now + STEP)
    }

    /// A page request or a network event. Returns what the router answered, for the page.
    pub fn handle(&mut self, message: ListenMsg, router: &mut Router) -> Vec<Outbound> {
        match message {
            ListenMsg::Page(request) => self.page(request),
            ListenMsg::Host(session, event) if session == self.session => {
                self.host_event(event, router);
            }
            ListenMsg::Guest(session, event) if session == self.session => {
                return self.guest_event(event, router);
            }
            ListenMsg::Host(..) | ListenMsg::Guest(..) => {}
            ListenMsg::Link(link) => self.link(&link, Instant::now()),
        }
        Vec::new()
    }

    fn close(&mut self) {
        match std::mem::replace(&mut self.role, Role::Off) {
            Role::Leading(leading) => leading.host.link.close(Some(&ToGuest::Bye)),
            Role::Following(following) => following.guest.link.close(Some(&ToHost::Bye)),
            Role::Off | Role::Ended(..) => {}
        }
    }

    /// A link from a website: only its code, and only while no session runs, so a link can't end or change one.
    fn link(&mut self, link: &str, now: Instant) {
        let Some(code) = relay::parse_link(link) else {
            return;
        };
        if self.place.is_none() || matches!(self.role, Role::Leading(_) | Role::Following(_)) {
            return;
        }
        if let Some((last, at)) = &self.offer
            && last.code == code
            && now.saturating_duration_since(*at) < LINK_REPEAT
        {
            return;
        }
        let n = self
            .offer
            .as_ref()
            .map_or(1, |(last, _)| last.n.wrapping_add(1));
        self.offer = Some((Offer { n, code }, now));
    }

    fn page(&mut self, request: PageRequest) {
        match request {
            PageRequest::Status => self.shown = None,
            PageRequest::Leave => self.close(),
            PageRequest::Host { internet } => {
                self.close();
                self.offer = None;
                self.session = self.session.wrapping_add(1);
                let session = self.session;
                let on_server = self.place.as_ref().filter(|_| internet);
                let hosted = match on_server {
                    Some(place) => relay::host(
                        internet::introducer(place),
                        sink(&self.back, session, ListenMsg::Host),
                    ),
                    None => net::host(sink(&self.back, session, ListenMsg::Host)),
                };
                self.role = match hosted {
                    Ok(host) => Role::Leading(Box::new(Leading {
                        host,
                        over_internet: on_server.is_some(),
                        joined: false,
                        n: 0,
                        entry: None,
                        announced: false,
                        shared: false,
                        song: None,
                        sent: None,
                        guest_has: None,
                        off_ms: None,
                        wrong_left: None,
                    })),
                    Err(end) => Role::Ended("host", end),
                };
            }
            PageRequest::Join(typed) => {
                self.close();
                self.offer = None;
                self.session = self.session.wrapping_add(1);
                let session = self.session;
                // An internet code is longer than one for this network, so the code alone says which it is.
                let internet = self.place.as_ref().zip(relay::parse_code(&typed));
                let over_internet = internet.is_some();
                let joined = match internet {
                    Some((place, (room, secret))) => relay::join(
                        internet::introducer(place),
                        room,
                        secret,
                        sink(&self.back, session, ListenMsg::Guest),
                    ),
                    None => {
                        let Some(code) = Code::parse(&typed) else {
                            self.role = Role::Ended("guest", End::WrongCode);
                            return;
                        };
                        net::join(code, sink(&self.back, session, ListenMsg::Guest))
                    }
                };
                self.role = match joined {
                    Ok(guest) => Role::Following(Box::new(Following {
                        guest,
                        over_internet,
                        joined: false,
                        offset: Offset::default(),
                        pings: Vec::new(),
                        next_ping: 1,
                        ping_at: Instant::now(),
                        song: None,
                        matched: None,
                        told: None,
                        state: None,
                        follower: Follower::default(),
                        off_ms: None,
                        last_off_sent: None,
                        hushed: None,
                        matched_n: None,
                        song_at: Instant::now(),
                        last_match: None,
                    })),
                    Err(end) => Role::Ended("guest", end),
                };
            }
        }
    }

    fn host_event(&mut self, event: Event<ToHost>, router: &Router) {
        let Role::Leading(leading) = &mut self.role else {
            return;
        };
        match event {
            Event::Joined => {
                leading.joined = true;
                leading.wrong_left = None;
                // Everything is news to a new guest.
                leading.announced = false;
                self.lead(router, Instant::now());
            }
            Event::Code(code) => leading.host.code = code,
            Event::WrongTry { left } => leading.wrong_left = Some(left),
            Event::Message(ToHost::Ping { id }) => {
                let at = self.micros(Instant::now());
                if let Role::Leading(leading) = &self.role {
                    leading.host.link.send(&ToGuest::Pong { id, at });
                }
            }
            Event::Message(ToHost::Have { n, found }) => leading.guest_has = Some((n, found)),
            Event::Message(ToHost::Off { n, ms }) => {
                if n == leading.n {
                    leading.off_ms = Some(i64::from(ms));
                }
            }
            Event::Message(ToHost::Hello { .. } | ToHost::Bye) => {}
            Event::Ended(end) => self.role = Role::Ended("host", end),
        }
    }

    fn guest_event(&mut self, event: Event<ToGuest>, router: &mut Router) -> Vec<Outbound> {
        let back = self.micros(Instant::now());
        let Role::Following(following) = &mut self.role else {
            return Vec::new();
        };
        match event {
            Event::Joined => following.joined = true,
            Event::Code(_)
            | Event::WrongTry { .. }
            | Event::Message(ToGuest::Welcome { .. } | ToGuest::Bye) => {}
            Event::Message(ToGuest::Pong { id, at }) => {
                if let Some(place) = following.pings.iter().position(|(sent, _)| *sent == id) {
                    let (_, sent) = following.pings.swap_remove(place);
                    following.offset.add(sent, at, back);
                }
            }
            Event::Message(ToGuest::Song { n, song }) => {
                // Looked up in `follow`, at most once a second.
                following.matched = None;
                following.matched_n = None;
                following.song_at = Instant::now();
                following.song = Some((n, song));
                following.state = None;
                following.off_ms = None;
            }
            Event::Message(ToGuest::Nothing { n }) => {
                following.song = None;
                following.matched = None;
                following.state = Some(HostState {
                    n,
                    playing: false,
                    pos_ms: 0,
                    at_us: 0,
                });
                following.off_ms = None;
            }
            Event::Message(ToGuest::State {
                n,
                playing,
                pos,
                at,
            }) => {
                if following
                    .song
                    .as_ref()
                    .is_some_and(|(song_n, _)| *song_n == n)
                {
                    following.state = Some(HostState {
                        n,
                        playing,
                        pos_ms: pos,
                        at_us: at,
                    });
                }
            }
            Event::Ended(end) => {
                self.role = Role::Ended("guest", end);
                return Vec::new();
            }
        }
        self.follow(router, Instant::now())
    }

    /// One look at both players; called after every message and on every wake.
    pub fn step(&mut self, router: &mut Router, now: Instant) -> Vec<Outbound> {
        match &self.role {
            Role::Leading(_) => {
                self.lead(router, now);
                Vec::new()
            }
            Role::Following(_) => self.follow(router, now),
            Role::Off | Role::Ended(..) => Vec::new(),
        }
    }

    fn lead(&mut self, router: &Router, now: Instant) {
        let current = now_of(router, now);
        let at = self.micros(now);
        let Role::Leading(leading) = &mut self.role else {
            return;
        };
        let entry = current.entry.as_ref().map(|(id, _)| *id);
        if entry != leading.entry || !leading.announced {
            if entry != leading.entry {
                leading.n = leading.n.wrapping_add(1);
            }
            leading.entry = entry;
            leading.announced = leading.joined;
            leading.sent = None;
            leading.off_ms = None;
            let song = current
                .entry
                .as_ref()
                .and_then(|(_, track)| match track.identity {
                    TrackIdentity::Local(_) => Some(Song::bounded(
                        track.title.as_str(),
                        track.artist.as_str(),
                        track.album.as_ref().map(|album| album.as_str()),
                        track.duration_ms,
                    )),
                    _ => None,
                });
            leading.shared = song.is_some() || current.entry.is_none();
            leading.song = song.clone();
            if leading.joined {
                let n = leading.n;
                match song {
                    Some(song) => leading.host.link.send(&ToGuest::Song { n, song }),
                    None => leading.host.link.send(&ToGuest::Nothing { n }),
                };
            }
        }
        if let Some(Head {
            now_ms: pos,
            playing,
            since,
            ..
        }) = current.head
        {
            if leading.joined && leading.song.is_some() {
                let news = match leading.sent {
                    None => true,
                    Some((was_playing, was_pos, when)) => {
                        let moved = if was_playing {
                            i64::try_from(now.saturating_duration_since(when).as_millis())
                                .unwrap_or(0)
                        } else {
                            0
                        };
                        was_playing != playing
                            || (was_pos + moved - pos).abs() > JUMP_MS
                            || now.saturating_duration_since(when) >= STATE_EVERY
                    }
                };
                // The server ends a connection past 20 messages a second: over the internet a state goes at most every
                // 100 ms. One held back isn't lost: the next step compares with what was sent and sends the newest.
                let room = !leading.over_internet
                    || leading.sent.is_none_or(|(_, _, when)| {
                        now.saturating_duration_since(when) >= INTERNET_STATE_GAP
                    });
                if news && room {
                    leading.sent = Some((playing, pos, now));
                    leading.host.link.send(&ToGuest::State {
                        n: leading.n,
                        playing,
                        pos: u32::try_from(pos.max(0)).unwrap_or(u32::MAX),
                        at,
                    });
                }
            }
            if let Some(file) = &mut self.measure {
                measure(
                    file,
                    "host",
                    leading.n,
                    playing,
                    pos,
                    now,
                    Some(since),
                    None,
                    "",
                );
            }
        }
    }

    fn follow(&mut self, router: &mut Router, now: Instant) -> Vec<Outbound> {
        let now_us = self.micros(now);
        let current = now_of(router, now);
        let Role::Following(following) = &mut self.role else {
            return Vec::new();
        };
        if !following.joined {
            return Vec::new();
        }
        // Pings, to read the host's clock.
        let every = if following.next_ping <= FIRST_PINGS {
            PING_FIRST
        } else {
            PING_EVERY
        };
        if now.saturating_duration_since(following.ping_at) >= every {
            let id = following.next_ping;
            following.next_ping = id.wrapping_add(1);
            following.ping_at = now;
            following
                .pings
                .retain(|(_, sent)| now_us.saturating_sub(*sent) < 10_000_000);
            following.pings.push((id, now_us));
            following.guest.link.send(&ToHost::Ping { id });
        }
        let Some((n, _)) = &following.song else {
            // The host plays nothing it shares: the guest's own song does not play on alone.
            if let Some(state) = following.state
                && following.hushed != Some(state.n)
                && current.head.is_some_and(|head| head.playing)
            {
                following.hushed = Some(state.n);
                return router.relay(Inbound::Command(Command::TogglePlay));
            }
            return Vec::new();
        };
        let n = *n;
        // A paired host could send song after song to read the guest's library one answer at a time, and make the core
        // thread search it each time: one lookup a second, and an answer only for a song that stayed a second.
        if following.matched_n != Some(n) {
            if following
                .last_match
                .is_some_and(|at| now.saturating_duration_since(at) < MATCH_EVERY)
            {
                return Vec::new();
            }
            following.last_match = Some(now);
            following.matched_n = Some(n);
            following.matched = following.song.as_ref().and_then(|(_, song)| {
                best_match(
                    song,
                    router.local_songs().map(|track| {
                        (
                            track,
                            Candidate {
                                title: track.title.as_str(),
                                artist: track.artist.as_str(),
                                album: track.album.as_ref().map(|album| album.as_str()),
                                duration_ms: track.duration_ms,
                            },
                        )
                    }),
                )
                .cloned()
            });
        }
        if following.told != Some(n)
            && now.saturating_duration_since(following.song_at) >= MATCH_EVERY
        {
            following.told = Some(n);
            following.guest.link.send(&ToHost::Have {
                n,
                found: following.matched.is_some(),
            });
        }
        let (Some(state), Some(offset)) = (following.state, following.offset.offset_us()) else {
            return Vec::new();
        };
        let matched = following.matched.clone();
        // Without a match, "on the song" means the guest plays anything at all, which then stops.
        let on_song = match &matched {
            Some(track) => current
                .entry
                .as_ref()
                .is_some_and(|(_, playing)| playing.identity == track.identity),
            None => current.entry.is_some(),
        };
        let local = match current.head {
            Some(head) => LocalState {
                on_song,
                playing: head.playing,
                pos_ms: head.heard_ms,
                at_us: now_us
                    .saturating_sub(u64::try_from(head.since.as_micros()).unwrap_or(u64::MAX)),
            },
            // The song is loading, or was just moved: nothing to decide until it is heard.
            None if on_song => return Vec::new(),
            None => LocalState {
                on_song: false,
                playing: false,
                pos_ms: 0,
                at_us: now_us,
            },
        };
        // Near its end the host's song is about to change: the guest does not start its copy again.
        let expected = state.expected_ms(now_us, offset);
        let ending = matched
            .as_ref()
            .and_then(|track| track.duration_ms)
            .is_some_and(|ms| expected > i64::from(ms) - END_SLACK_MS);
        let decision = if !on_song && ending {
            banana_listen::clock::Decision {
                action: None,
                error_ms: None,
            }
        } else {
            following
                .follower
                .decide(now_us, &state, offset, &local, matched.is_some())
        };
        if let Some(error) = decision.error_ms {
            following.off_ms = Some(error);
            if following
                .last_off_sent
                .is_none_or(|at| now.saturating_duration_since(at) >= STATE_EVERY)
            {
                following.last_off_sent = Some(now);
                following.guest.link.send(&ToHost::Off {
                    n,
                    ms: i32::try_from(error).unwrap_or(i32::MAX),
                });
            }
        }
        if let (Some(file), Some(head)) = (&mut self.measure, current.head) {
            let action = match decision.action {
                None => String::new(),
                Some(Action::Load) => "load".to_owned(),
                Some(Action::Toggle) => "toggle".to_owned(),
                Some(Action::Seek(ms)) => {
                    format!("seek {ms} lead {}", following.follower.lead_ms())
                }
            };
            measure(
                file,
                "guest",
                n,
                head.playing,
                head.now_ms,
                now,
                Some(head.since),
                decision.error_ms,
                &action,
            );
        }
        let command = match decision.action {
            None => return Vec::new(),
            Some(Action::Load) => match matched {
                Some(track) => Command::PlayNow {
                    track,
                    origin: Origin::Pick,
                },
                None => return Vec::new(),
            },
            Some(Action::Toggle) => Command::TogglePlay,
            Some(Action::Seek(position_ms)) => Command::SeekCommit { position_ms },
        };
        router.relay(Inbound::Command(command))
    }

    /// The page's status as JSON, when it changed since the page last heard it.
    pub fn take_status(&mut self) -> Option<String> {
        let status = self.status();
        if self.shown.as_ref() == Some(&status) {
            return None;
        }
        self.shown = Some(status.clone());
        serde_json::to_string(&status).ok()
    }

    fn status(&self) -> Status {
        let mut status = self.role_status();
        status.internet = self.place.is_some();
        // Offered while nothing runs; a session started since makes it old news.
        status.offer = self
            .offer
            .as_ref()
            .filter(|_| matches!(self.role, Role::Off | Role::Ended(..)))
            .map(|(offer, _)| offer.clone());
        status.over_internet = match &self.role {
            Role::Leading(leading) => leading.over_internet,
            Role::Following(following) => following.over_internet,
            Role::Off | Role::Ended(..) => false,
        };
        status
    }

    fn role_status(&self) -> Status {
        match &self.role {
            Role::Off => Status {
                state: "off",
                ..Status::default()
            },
            Role::Ended(role, end) => Status {
                state: if *end == End::Closed { "off" } else { "ended" },
                role: Some(role),
                reason: Some(reason(*end)),
                ..Status::default()
            },
            Role::Leading(leading) if !leading.joined => Status {
                state: "waiting",
                role: Some("host"),
                code: Some(leading.host.code.clone()),
                connected: Some(0),
                left: leading.wrong_left,
                ..Status::default()
            },
            Role::Leading(leading) => Status {
                state: "together",
                role: Some("host"),
                // `joined` is set only once the guest proved the code, and the role ends the moment its link does.
                connected: Some(u8::from(leading.joined)),
                title: leading.song.as_ref().map(|song| song.title.clone()),
                artist: leading.song.as_ref().map(|song| song.artist.clone()),
                missing: leading.guest_has == Some((leading.n, false)),
                unshared: !leading.shared,
                off_ms: leading.off_ms,
                ..Status::default()
            },
            Role::Following(following) if !following.joined => Status {
                state: "joining",
                role: Some("guest"),
                ..Status::default()
            },
            Role::Following(following) => {
                let song = following.song.as_ref().map(|(_, song)| song);
                Status {
                    state: "together",
                    role: Some("guest"),
                    title: song.map(|song| song.title.clone()),
                    artist: song.map(|song| song.artist.clone()),
                    missing: song.is_some() && following.matched.is_none(),
                    unshared: following.song.is_none() && following.state.is_some(),
                    off_ms: following.off_ms,
                    ..Status::default()
                }
            }
        }
    }

    /// The session ends with Banana.
    pub fn shut(&mut self) {
        self.close();
    }
}

/// One line of the measurement file: wall clock (µs since 1970), side, song, playing, position now (ms), age of the
/// engine's reading (ms), the guest's own estimate of the gap (ms), and what the guest did about it.
#[expect(clippy::too_many_arguments, reason = "one column each")]
fn measure(
    file: &mut File,
    side: &str,
    n: u32,
    playing: bool,
    pos: i64,
    now: Instant,
    since: Option<Duration>,
    error: Option<i64>,
    action: &str,
) {
    // The wall clock read as close to `now` as possible, so two copies on one PC can be compared.
    let wall = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_micros())
        .saturating_sub(Instant::now().saturating_duration_since(now).as_micros());
    let _ = writeln!(
        file,
        "{wall},{side},{n},{},{pos},{},{},{action}",
        u8::from(playing),
        since.map_or(String::new(), |since| since.as_millis().to_string()),
        error.map_or(String::new(), |error| error.to_string()),
    );
}

/// Where the measurements of a copy go, for the proof scripts.
pub fn measure_path(data_dir: &Path) -> PathBuf {
    data_dir.join(MEASURE_FILE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_exact_page_frame_is_a_listen_request() {
        let frame = |payload: &str| {
            format!(r#"{{"v":1,"id":3,"sender":"ui","op":"listenTogether","payload":{payload}}}"#)
        };
        assert!(matches!(
            page_request(&frame(r#"{"do":"host"}"#)),
            Some(PageRequest::Host { internet: false })
        ));
        assert!(matches!(
            page_request(&frame(r#"{"do":"host","over":"internet"}"#)),
            Some(PageRequest::Host { internet: true })
        ));
        assert!(matches!(
            page_request(&frame(r#"{"do":"join","code":"ABC-DEF"}"#)),
            Some(PageRequest::Join(code)) if code == "ABC-DEF"
        ));
        assert!(matches!(
            page_request(&frame(r#"{"do":"leave"}"#)),
            Some(PageRequest::Leave)
        ));
        for bad in [
            frame(r#"{"do":"seek"}"#),
            frame(r#"{"do":"host","port":1}"#),
            frame(r#"{"do":"host","over":"lan"}"#),
            frame(r#"{"do":"join","code":"ABC-DEF","over":"internet"}"#),
            frame(r#"{"do":"join"}"#),
            r#"{"v":1,"id":3,"sender":"shell","op":"listenTogether","payload":{"do":"host"}}"#
                .to_owned(),
            r#"{"v":1,"id":0,"sender":"ui","op":"listenTogether","payload":{"do":"host"}}"#
                .to_owned(),
            r#"{"v":1,"id":3,"sender":"ui","op":"togglePlay","payload":{}}"#.to_owned(),
            frame(&format!(r#"{{"do":"join","code":"{}"}}"#, "A".repeat(600))),
        ] {
            assert!(page_request(&bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn the_status_names_every_way_a_session_ends() {
        for end in [
            End::Closed,
            End::Left,
            End::Lost,
            End::Refused,
            End::TooManyTries,
            End::Expired,
            End::NotFound,
            End::WrongCode,
            End::PortBusy,
            End::Failed,
        ] {
            assert!(!reason(end).is_empty());
        }
    }

    #[test]
    fn a_new_listen_is_off_and_says_so_once() {
        let (tx, _rx) = mpsc::channel();
        let mut listen = Listen::new(tx, None);
        let first: serde_json::Value =
            serde_json::from_str(&listen.take_status().unwrap()).unwrap();
        assert_eq!(first["state"], "off");
        assert_eq!(first.get("code"), None);
        assert_eq!(listen.take_status(), None);
        listen.page(PageRequest::Status);
        assert!(listen.take_status().is_some());
        assert_eq!(listen.wake(Instant::now()), None);
    }

    #[test]
    fn a_link_only_offers_its_code_and_never_joins() {
        let (tx, _rx) = mpsc::channel();
        let mut listen = Listen::new(tx, None);
        listen.place = Some(internet::Place::ThisPc(1));
        let now = Instant::now();
        listen.link("banana-music://listen/k7mq4-xp2rt9", now);
        let status: serde_json::Value =
            serde_json::from_str(&listen.take_status().unwrap()).unwrap();
        assert_eq!(status["state"], "off", "nothing joins by itself");
        assert_eq!(status["offer"]["code"], "K7MQ4-XP2RT9");
        assert_eq!(status["offer"]["n"], 1);
        // The same link again at once counts once; later it is offered again.
        listen.link(
            "banana-music://listen/K7MQ4-XP2RT9",
            now + Duration::from_millis(300),
        );
        assert_eq!(listen.take_status(), None);
        listen.link(
            "banana-music://listen/K7MQ4-XP2RT9",
            now + Duration::from_secs(2),
        );
        assert!(listen.take_status().unwrap().contains(r#""n":2"#));
        // Anything else is not a link to Listen together.
        listen.link(
            "banana-music://listen/K7MQ4-XP2RT9?join=1",
            now + Duration::from_secs(4),
        );
        listen.link(
            "banana-music://song/k3v9x2m1qa",
            now + Duration::from_secs(4),
        );
        assert_eq!(listen.take_status(), None);
        // While a session runs a link changes nothing.
        listen.page(PageRequest::Join("K7MQ4-XP2RT9".into()));
        listen.take_status();
        listen.link(
            "banana-music://listen/AAAAA-XP2RT9",
            now + Duration::from_secs(6),
        );
        let status: serde_json::Value =
            serde_json::from_str(&listen.take_status().unwrap_or_else(|| "{}".into())).unwrap();
        assert!(status.get("offer").is_none(), "{status}");
    }

    #[test]
    fn an_event_of_an_earlier_session_changes_nothing() {
        let (tx, _rx) = mpsc::channel();
        let mut listen = Listen::new(tx, None);
        let mut router = Router::new(banana_host::HostMode::Demo);
        // A server on this PC that isn't there: the join's own thread fails on its own, and says so on `_rx`.
        listen.place = Some(internet::Place::ThisPc(1));
        listen.page(PageRequest::Join("K7MQ4-XP2RT9".into()));
        let now = listen.session;
        listen.handle(
            ListenMsg::Guest(now.wrapping_sub(1), Event::Ended(End::Lost)),
            &mut router,
        );
        let status = listen.take_status().unwrap();
        assert!(
            status.contains(r#""state":"joining""#),
            "the old session's end was ignored: {status}"
        );
        listen.handle(ListenMsg::Guest(now, Event::Ended(End::Lost)), &mut router);
        assert!(listen.take_status().unwrap().contains(r#""reason":"lost""#));
    }

    #[test]
    fn a_code_that_cannot_be_one_ends_the_join_at_once() {
        let (tx, _rx) = mpsc::channel();
        let mut listen = Listen::new(tx, None);
        listen.page(PageRequest::Join("hello".into()));
        let status = listen.take_status().unwrap();
        assert!(status.contains(r#""reason":"wrongCode""#), "{status}");
    }
}
