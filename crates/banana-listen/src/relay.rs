//! Listen together over the internet, through Banana's server only (LISTEN-TOGETHER-INTERNET.md, first version).
//!
//! Both Bananas open a WebSocket to the introducer. The host asks for a room, the guest joins it with the room id, and
//! from then on the server passes their frames on. The frames are the same as on one network: the plain pairing message
//! each way, then sealed frames only. The code is `ROOM-SECRET`: the server sees the room, never the secret, and the
//! room id is part of both sides' SPAKE2 names ([`Pairing::start_in`]). Nothing in a frame names an address, so neither
//! side learns where the other is.
//!
//! One thread per session reads with a short wait and sends between reads, because a TLS connection can't be split into
//! a reading and a writing half.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};

use crate::code::{ALPHABET, Code};
use crate::crypt::{Keys, PAIRING_LEN, Pairing, Role};
use crate::net::{CODE_LIFETIME, End, Event, Guest, HELLO_LIMIT, Host, Link, MAX_WRONG_TRIES};
use crate::wire::{self, ToGuest, ToHost};
use crate::ws::{self, Duplex, Message, Ws};

/// The introducer's address on the site.
pub const PATH: &str = "/api/v1/listen";
/// Characters in a room id.
pub const ROOM_LEN: usize = 5;
/// Both sides send a ping this often; the server ends a connection after 2 minutes without a message.
const PING_EVERY: Duration = Duration::from_secs(20);
/// No sealed frame for this long: the other side is gone. The host repeats its state every second, the guest pings
/// every 2 seconds, so this leaves room for a slow path through the server.
const SILENCE_LIMIT: Duration = Duration::from_secs(15);
/// The pairing through the server, each way. The server drops a guest that hasn't paired in 15 seconds.
const PAIRING_DEADLINE: Duration = Duration::from_secs(10);
/// The server's answer to `open` or `join`, and the upgrade.
const ANSWER_DEADLINE: Duration = Duration::from_secs(10);
/// A join answered `noRoom` is tried once more after this, past the server's 2 seconds between joins of one room.
const JOIN_AGAIN_AFTER: Duration = Duration::from_millis(2_300);
/// One read waits at most this long, so what waits to be sent goes out within it.
const READ_WAIT: Duration = Duration::from_millis(20);

/// Opens the connection to the server, by `deadline` in all (TCP, a proxy, TLS): TCP for a test server on this PC, TLS
/// over TCP for the site.
pub type Connect = Arc<dyn Fn(Instant) -> io::Result<Box<dyn Duplex>> + Send + Sync>;

/// Where the introducer is and how Banana introduces itself.
#[derive(Clone)]
pub struct Introducer {
    pub connect: Connect,
    /// The `Host` header: the site's name, with its port for a test server.
    pub host: String,
    /// `banana-desktop/<version>`, for `Banana-Client`.
    pub client: String,
}

impl std::fmt::Debug for Introducer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Introducer")
            .field("host", &self.host)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase", tag = "t")]
enum FromServer {
    Room { room: String },
    // Empty braces, not unit variants: only these refuse a message with any other field.
    Joined {},
    NoRoom {},
    Peer {},
    Frame { data: String },
    Pong {},
    Gone {},
    SlowDown {},
    Closed { why: String },
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase", tag = "t")]
enum ToServer<'a> {
    Open,
    Join { room: &'a str },
    Frame { data: String },
    Paired,
    Wrong,
    Reject,
    Ping,
    Bye,
}

/// A room id as the server makes them: five characters of the code alphabet.
pub fn room(text: &str) -> bool {
    text.len() == ROOM_LEN && text.bytes().all(|b| ALPHABET.contains(&b))
}

/// The internet code the listener typed or pasted, `ROOM-SECRET`: 11 characters of the code alphabet once dashes and
/// spaces are gone, in any case. A link's part after `#` is the same code.
pub fn parse_code(typed: &str) -> Option<(String, Code)> {
    if typed.len() > 64 {
        return None;
    }
    let typed = typed.rsplit_once('#').map_or(typed, |(_, code)| code);
    let plain: String = typed
        .chars()
        .filter(|c| *c != '-' && *c != ' ')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if plain.len() != ROOM_LEN + crate::code::LEN || !plain.is_ascii() {
        return None;
    }
    let (room_id, secret) = plain.split_at(ROOM_LEN);
    (room(room_id))
        .then(|| Code::parse(secret))
        .flatten()
        .map(|code| (room_id.to_owned(), code))
}

/// The scheme of Banana's links, which Windows and macOS hand to Banana. `tools/macos/package.sh` has it too, for macOS.
pub const LINK_SCHEME: &str = "banana-music";
/// Longer input is not looked at, also when it comes from another Banana start.
pub const MAX_LINK: usize = 64;

/// The code in a `banana-music://listen/ROOM-SECRET` link, as `ROOM-SECRET`. A link can come from any website, so it
/// only ever names a code: it fills the join field, and joining waits for a click. The scheme's case doesn't matter and
/// one trailing slash is allowed (browsers add it); everything else must be exact: no query, fragment, user, port,
/// escape or other path.
pub fn parse_link(text: &str) -> Option<String> {
    if text.len() > MAX_LINK || !text.is_ascii() {
        return None;
    }
    let (scheme, rest) = text.split_once("://")?;
    if !scheme.eq_ignore_ascii_case(LINK_SCHEME) {
        return None;
    }
    let code = rest.strip_prefix("listen/")?;
    let code = code.strip_suffix('/').unwrap_or(code);
    let (room_id, secret) = code.split_once('-')?;
    let room_id = room_id.to_ascii_uppercase();
    let secret = secret.to_ascii_uppercase();
    (room(&room_id)
        && secret.len() == crate::code::LEN
        && secret.bytes().all(|b| ALPHABET.contains(&b)))
    .then(|| format!("{room_id}-{secret}"))
}

/// Why the server closed a connection, as an end.
fn end_of(why: &str, waiting: bool) -> End {
    match why {
        "wrong" => End::TooManyTries,
        "timeout" if waiting => End::Expired,
        "bye" => End::Left,
        "abuse" => End::Refused,
        "full" | "off" => End::Failed,
        _ => End::Lost,
    }
}

struct Server {
    ws: Ws,
    last_sent: Instant,
}

impl Server {
    /// Connects and upgrades within one deadline. A session stopped meanwhile goes no further, so it opens no room.
    fn open(intro: &Introducer, stop: &AtomicBool) -> Result<Self, End> {
        let deadline = Instant::now() + ANSWER_DEADLINE;
        let stream = (intro.connect)(deadline).map_err(|_| End::Failed)?;
        if stop.load(Ordering::Acquire) {
            return Err(End::Closed);
        }
        stream
            .set_read_timeout(Some(READ_WAIT))
            .map_err(|_| End::Failed)?;
        let ws = ws::connect(stream, &intro.host, PATH, &intro.client, deadline)
            .map_err(|_| End::Failed)?;
        if stop.load(Ordering::Acquire) {
            return Err(End::Closed);
        }
        Ok(Self {
            ws,
            last_sent: Instant::now(),
        })
    }

    fn send(&mut self, message: &ToServer<'_>) -> Result<(), End> {
        let text = serde_json::to_string(message).map_err(|_| End::Failed)?;
        self.last_sent = Instant::now();
        self.ws.send_text(&text).map_err(|_| End::Lost)
    }

    fn frame(&mut self, bytes: &[u8]) -> Result<(), End> {
        if bytes.len() > wire::MAX_FRAME {
            return Err(End::Failed);
        }
        self.send(&ToServer::Frame {
            data: STANDARD.encode(bytes),
        })
    }

    /// Keeps the connection alive while nothing else goes.
    fn keep_alive(&mut self) -> Result<(), End> {
        if self.last_sent.elapsed() >= PING_EVERY {
            self.send(&ToServer::Ping)?;
        }
        Ok(())
    }

    /// The next message from the server, `None` when nothing whole came within one short read.
    fn poll(&mut self) -> Result<Option<FromServer>, End> {
        match self.ws.read_message() {
            Ok(Some(Message::Text(text))) => serde_json::from_str(&text)
                .map(Some)
                .map_err(|_| End::Refused),
            Ok(Some(Message::Close)) => Err(End::Lost),
            Ok(None) => Ok(None),
            Err(_) => Err(End::Lost),
        }
    }

    /// Waits for a message other than `pong` until `deadline`. `slowDown` counts only where `slow` says so: it is the
    /// answer to a join tried too often.
    fn wait_for(
        &mut self,
        deadline: Instant,
        stop: &AtomicBool,
        slow: bool,
    ) -> Result<Option<FromServer>, End> {
        while Instant::now() < deadline {
            if stop.load(Ordering::Acquire) {
                return Err(End::Closed);
            }
            self.keep_alive()?;
            match self.poll()? {
                Some(FromServer::SlowDown {}) if slow => return Ok(Some(FromServer::SlowDown {})),
                Some(FromServer::Pong {} | FromServer::SlowDown {}) | None => {}
                Some(message) => return Ok(Some(message)),
            }
        }
        Ok(None)
    }

    fn wait(&mut self, deadline: Instant, stop: &AtomicBool) -> Result<Option<FromServer>, End> {
        self.wait_for(deadline, stop, false)
    }

    /// The next frame's bytes, of at most `limit`, or that the other side left or came too late.
    fn wait_frame(
        &mut self,
        deadline: Instant,
        limit: usize,
        stop: &AtomicBool,
    ) -> Result<Got, End> {
        match self.wait(deadline, stop)? {
            Some(FromServer::Frame { data }) => decode(&data, limit).map(Got::Frame),
            Some(FromServer::Gone {}) => Ok(Got::Gone),
            None => Ok(Got::Late),
            Some(FromServer::Closed { why }) => Err(end_of(&why, false)),
            Some(_) => Err(End::Refused),
        }
    }

    fn bye(mut self) {
        let _ = self.send(&ToServer::Bye);
        self.ws.close();
    }
}

enum Got {
    Frame(Vec<u8>),
    /// The other side left.
    Gone,
    /// Nothing came in time.
    Late,
}

fn decode(data: &str, limit: usize) -> Result<Vec<u8>, End> {
    // Base64 of `limit` bytes is at most this long.
    if data.len() > limit.div_ceil(3) * 4 {
        return Err(End::Refused);
    }
    let bytes = STANDARD.decode(data).map_err(|_| End::Refused)?;
    if bytes.len() > limit {
        return Err(End::Refused);
    }
    Ok(bytes)
}

type Sink<M> = Arc<dyn Fn(Event<M>) + Send + Sync>;

/// Opens a room on the server and waits for one guest with the code. The code comes as [`Event::Code`] once the server
/// gave the room.
pub fn host(
    intro: Introducer,
    sink: impl Fn(Event<ToHost>) + Send + Sync + 'static,
) -> Result<Host, End> {
    let secret = Code::new().ok_or(End::Failed)?;
    let (link, outgoing) = Link::new();
    let stop = Arc::clone(&link.stop);
    let closing = Arc::clone(&link.closing);
    let sink: Sink<ToHost> = Arc::new(sink);
    thread::Builder::new()
        .name("banana-listen-relay-host".into())
        .spawn(move || {
            let end = match Server::open(&intro, &stop) {
                Ok(server) => run_host(server, &secret, &stop, &closing, outgoing, &sink),
                Err(end) => end,
            };
            drop(secret);
            sink(Event::Ended(end));
        })
        .map_err(|_| End::Failed)?;
    Ok(Host {
        link,
        code: String::new(),
    })
}

fn run_host(
    mut server: Server,
    secret: &Code,
    stop: &AtomicBool,
    closing: &AtomicBool,
    outgoing: Receiver<Vec<u8>>,
    sink: &Sink<ToHost>,
) -> End {
    if server.send(&ToServer::Open).is_err() {
        return End::Lost;
    }
    let room_id = match server.wait(Instant::now() + ANSWER_DEADLINE, stop) {
        Ok(Some(FromServer::Room { room: id })) if room(&id) => id,
        Ok(Some(FromServer::Closed { why })) => return end_of(&why, true),
        Ok(_) => return End::Refused,
        Err(end) => return end,
    };
    sink(Event::Code(format!("{room_id}-{}", secret.plain())));
    let opened = Instant::now();
    let mut wrong: u8 = 0;
    loop {
        // Waiting for a guest.
        match server.wait(opened + CODE_LIFETIME, stop) {
            Ok(Some(FromServer::Peer {})) => {}
            // A refused guest's frame may still be on its way; it is no guest's pairing.
            Ok(Some(FromServer::Gone {} | FromServer::Frame { .. })) => continue,
            Ok(None) => {
                server.bye();
                return End::Expired;
            }
            Ok(Some(FromServer::Closed { why })) => return end_of(&why, true),
            Ok(Some(_)) => return End::Refused,
            Err(End::Closed) => {
                server.bye();
                return End::Closed;
            }
            Err(end) => return end,
        }
        match pair_as_host(&mut server, secret, &room_id, stop) {
            Ok(Some(keys)) => {
                if server.send(&ToServer::Paired).is_err() {
                    return End::Lost;
                }
                sink(Event::Joined);
                return run_link(
                    server,
                    keys,
                    stop,
                    closing,
                    outgoing,
                    wire::decode_to_host,
                    |m| matches!(m, ToHost::Bye),
                    sink,
                );
            }
            Ok(None) => {
                wrong += 1;
                if server.send(&ToServer::Wrong).is_err() {
                    return End::Lost;
                }
                if wrong >= MAX_WRONG_TRIES {
                    server.bye();
                    return End::TooManyTries;
                }
                sink(Event::WrongTry {
                    left: MAX_WRONG_TRIES - wrong,
                });
            }
            // Gone, slow or not a Banana: not a guess at the code, but the server drops it and counts it.
            Err(Dropped::Guest) => {
                if server.send(&ToServer::Reject).is_err() {
                    return End::Lost;
                }
            }
            Err(Dropped::Left) => {}
            Err(Dropped::Session(end)) => return end,
        }
    }
}

enum Dropped {
    /// The guest is still there but didn't pair: the host refuses it.
    Guest,
    /// The guest left during the pairing.
    Left,
    /// The connection to the server ended.
    Session(End),
}

/// The pairing through the server. `Ok(None)` is a wrong code: the guest's first sealed frame didn't open.
fn pair_as_host(
    server: &mut Server,
    secret: &Code,
    room_id: &str,
    stop: &AtomicBool,
) -> Result<Option<Keys>, Dropped> {
    let deadline = Instant::now() + PAIRING_DEADLINE;
    let theirs = match server.wait_frame(deadline, PAIRING_LEN, stop) {
        Ok(Got::Frame(theirs)) => theirs,
        Ok(Got::Gone) => return Err(Dropped::Left),
        // Too slow is refused like anything else that isn't a pairing, so the server frees the room at once.
        Ok(Got::Late) | Err(End::Refused) => return Err(Dropped::Guest),
        Err(end) => return Err(Dropped::Session(end)),
    };
    let (pairing, ours) = Pairing::start_in(Role::Host, secret, Some(room_id));
    server.frame(&ours).map_err(Dropped::Session)?;
    let mut keys = pairing.finish(&theirs).map_err(|_| Dropped::Guest)?;
    let hello = match server.wait_frame(deadline, HELLO_LIMIT, stop) {
        Ok(Got::Frame(hello)) => hello,
        Ok(Got::Gone) => return Err(Dropped::Left),
        Ok(Got::Late) | Err(End::Refused) => return Err(Dropped::Guest),
        Err(end) => return Err(Dropped::Session(end)),
    };
    let Ok(plain) = keys.recv.open(&hello) else {
        return Ok(None);
    };
    if !matches!(
        wire::decode_to_host(&plain),
        Ok(ToHost::Hello { v: wire::VERSION })
    ) {
        return Err(Dropped::Guest);
    }
    let welcome =
        wire::encode(&ToGuest::Welcome { v: wire::VERSION }).map_err(|_| Dropped::Guest)?;
    let sealed = keys.send.seal(&welcome).map_err(|_| Dropped::Guest)?;
    server.frame(&sealed).map_err(Dropped::Session)?;
    Ok(Some(keys))
}

/// Joins room `room_id` on the server and pairs with its host on `secret`.
pub fn join(
    intro: Introducer,
    room_id: String,
    secret: Code,
    sink: impl Fn(Event<ToGuest>) + Send + Sync + 'static,
) -> Result<Guest, End> {
    if !room(&room_id) {
        return Err(End::WrongCode);
    }
    let (link, outgoing) = Link::new();
    let stop = Arc::clone(&link.stop);
    let closing = Arc::clone(&link.closing);
    let sink: Sink<ToGuest> = Arc::new(sink);
    thread::Builder::new()
        .name("banana-listen-relay-guest".into())
        .spawn(move || {
            let end = match Server::open(&intro, &stop) {
                Ok(server) => {
                    run_guest(server, &room_id, &secret, &stop, &closing, outgoing, &sink)
                }
                Err(end) => end,
            };
            drop(secret);
            sink(Event::Ended(end));
        })
        .map_err(|_| End::Failed)?;
    Ok(Guest { link })
}

fn run_guest(
    mut server: Server,
    room_id: &str,
    secret: &Code,
    stop: &AtomicBool,
    closing: &AtomicBool,
    outgoing: Receiver<Vec<u8>>,
    sink: &Sink<ToGuest>,
) -> End {
    // The server takes one join of a room every 2 seconds and answers `noRoom` to a faster one, as to a room that isn't
    // there. So a code typed again right after a wrong one gets one more try, a moment later, before it counts as no
    // session.
    let mut tries = 0;
    let (deadline, answer) = loop {
        if server.send(&ToServer::Join { room: room_id }).is_err() {
            return End::Lost;
        }
        tries += 1;
        let deadline = Instant::now() + ANSWER_DEADLINE;
        match server.wait_for(deadline, stop, true) {
            Ok(Some(FromServer::NoRoom {})) if tries == 1 => {
                let again = Instant::now() + JOIN_AGAIN_AFTER;
                while Instant::now() < again {
                    if stop.load(Ordering::Acquire) {
                        server.bye();
                        return End::Closed;
                    }
                    thread::sleep(READ_WAIT);
                }
            }
            other => break (deadline, other),
        }
    };
    match answer {
        Ok(Some(FromServer::Joined {})) => {}
        Ok(Some(FromServer::NoRoom {})) => {
            server.bye();
            return End::NotFound;
        }
        Ok(Some(FromServer::SlowDown {})) => {
            server.bye();
            return End::Failed;
        }
        Ok(Some(FromServer::Closed { why })) => return end_of(&why, false),
        Ok(None) => return End::Lost,
        Ok(Some(_)) => return End::Refused,
        Err(end) => return end,
    }
    // The host is told of the guest; both hear `peer`.
    match server.wait(deadline, stop) {
        Ok(Some(FromServer::Peer {})) => {}
        Ok(Some(FromServer::Closed { why })) => return end_of(&why, false),
        Ok(_) => return End::Lost,
        Err(end) => return end,
    }
    let pairing_until = Instant::now() + PAIRING_DEADLINE;
    let (pairing, ours) = Pairing::start_in(Role::Guest, secret, Some(room_id));
    if let Err(end) = server.frame(&ours) {
        return end;
    }
    let theirs = match server.wait_frame(pairing_until, PAIRING_LEN, stop) {
        Ok(Got::Frame(theirs)) => theirs,
        Ok(Got::Gone | Got::Late) => return End::Lost,
        Err(end) => return end,
    };
    let Ok(mut keys) = pairing.finish(&theirs) else {
        return End::Refused;
    };
    let hello = wire::encode(&ToHost::Hello { v: wire::VERSION });
    let Some(sealed) = hello.ok().and_then(|plain| keys.send.seal(&plain).ok()) else {
        return End::Failed;
    };
    if let Err(end) = server.frame(&sealed) {
        return end;
    }
    // A host that didn't take the code sends `wrong`, and the server drops this guest without a word from the host.
    let welcome = match server.wait_frame(pairing_until, HELLO_LIMIT, stop) {
        Ok(Got::Frame(welcome)) => welcome,
        Ok(Got::Gone | Got::Late) | Err(End::Lost | End::TooManyTries) => return End::WrongCode,
        Err(end) => return end,
    };
    let Ok(plain) = keys.recv.open(&welcome) else {
        return End::Refused;
    };
    if !matches!(
        wire::decode_to_guest(&plain),
        Ok(ToGuest::Welcome { v: wire::VERSION })
    ) {
        return End::Refused;
    }
    sink(Event::Joined);
    run_link(
        server,
        keys,
        stop,
        closing,
        outgoing,
        wire::decode_to_guest,
        |m| matches!(m, ToGuest::Bye),
        sink,
    )
}

/// The open session: what [`Link::send`] queues is sealed and sent, what comes is opened, all on this one thread.
#[expect(
    clippy::too_many_arguments,
    reason = "the parts of one link, used once each"
)]
fn run_link<In>(
    mut server: Server,
    keys: Keys,
    stop: &AtomicBool,
    closing: &AtomicBool,
    outgoing: Receiver<Vec<u8>>,
    decode: fn(&[u8]) -> Result<In, wire::WireError>,
    is_bye: fn(&In) -> bool,
    sink: &Sink<In>,
) -> End {
    let Keys {
        send: mut sealer,
        recv: mut opener,
    } = keys;
    let mut heard = Instant::now();
    let mut budget = Budget::default();
    loop {
        // What waits goes first, so a goodbye queued just before the stop still leaves. Within the server's limit of
        // messages a second: the rest waits for the next round, in order.
        while budget.take() {
            match outgoing.try_recv() {
                Ok(plain) => {
                    let Ok(sealed) = sealer.seal(&plain) else {
                        return End::Failed;
                    };
                    if server.frame(&sealed).is_err() {
                        return if closing.load(Ordering::Acquire) {
                            End::Closed
                        } else {
                            End::Lost
                        };
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    budget.give_back();
                    break;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    server.bye();
                    return End::Closed;
                }
            }
        }
        if stop.load(Ordering::Acquire) {
            server.bye();
            return End::Closed;
        }
        if server.keep_alive().is_err() {
            return End::Lost;
        }
        match server.poll() {
            Ok(Some(FromServer::Frame { data })) => {
                heard = Instant::now();
                let Ok(sealed) = decode_frame(&data) else {
                    return End::Refused;
                };
                let Ok(plain) = opener.open(&sealed) else {
                    return End::Refused;
                };
                let Ok(message) = decode(&plain) else {
                    return End::Refused;
                };
                if is_bye(&message) {
                    server.bye();
                    return End::Left;
                }
                sink(Event::Message(message));
            }
            Ok(Some(FromServer::Pong {} | FromServer::SlowDown {} | FromServer::Peer {})) => {}
            // The other side left without a goodbye: its connection dropped.
            Ok(Some(FromServer::Gone {})) => return End::Lost,
            Ok(Some(FromServer::Closed { why })) => return end_of(&why, false),
            Ok(Some(_)) => return End::Refused,
            Ok(None) => {
                if heard.elapsed() > SILENCE_LIMIT {
                    server.bye();
                    return End::Lost;
                }
            }
            Err(_) if stop.load(Ordering::Acquire) || closing.load(Ordering::Acquire) => {
                return End::Closed;
            }
            Err(end) => return end,
        }
    }
}

/// The introducer ends a connection past 20 messages a second, counted in its own windows, whose edges Banana can't
/// know. So no second of any kind holds more than [`FRAMES_PER_SECOND`] frames: each send looks back one second. Pings
/// and the rest still fit under 20.
const FRAMES_PER_SECOND: usize = 15;

#[derive(Debug, Default)]
struct Budget {
    sent: std::collections::VecDeque<Instant>,
}

impl Budget {
    fn take(&mut self) -> bool {
        self.take_at(Instant::now())
    }

    fn take_at(&mut self, now: Instant) -> bool {
        while self
            .sent
            .front()
            .is_some_and(|at| now.saturating_duration_since(*at) >= Duration::from_secs(1))
        {
            self.sent.pop_front();
        }
        if self.sent.len() >= FRAMES_PER_SECOND {
            return false;
        }
        self.sent.push_back(now);
        true
    }

    fn give_back(&mut self) {
        self.sent.pop_back();
    }
}

fn decode_frame(data: &str) -> Result<Vec<u8>, End> {
    decode(data, wire::MAX_FRAME)
}

#[cfg(test)]
mod tests;
