//! The network side: finding the host, pairing, and the sealed link.
//!
//! The host opens two ports only while its code waits for a guest: a UDP port that answers "is a session open here?"
//! with its TCP port, and that TCP port. Both close as soon as a guest is in, the code runs out, or too many wrong codes
//! came. After that only the one connection to the guest is left, and it closes when either side leaves.
//!
//! Frames on the TCP connection are a two-byte big-endian length and the body, at most [`wire::MAX_FRAME`] bytes. The
//! first frame each way is the plain pairing message ([`crypt::Pairing`]); every frame after it is sealed.

use std::io::{self, ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, SocketAddrV4, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::code::Code;
use crate::crypt::{Keys, Opener, PAIRING_LEN, Pairing, Role, Sealer, TAG_LEN};
use crate::wire::{self, ToGuest, ToHost};

/// The UDP port a host answers on while its code waits.
pub const DISCOVERY_PORT: u16 = 47_731;
/// Wrong codes a host takes before it closes the session. With 30-bit codes the chance that a stranger gets in is about
/// five in a billion.
pub const MAX_WRONG_TRIES: u8 = 5;
/// How long a code waits for its guest.
pub const CODE_LIFETIME: Duration = Duration::from_secs(10 * 60);
/// A pairing that has not finished in this time is dropped (not counted as a wrong code).
pub const PAIRING_DEADLINE: Duration = Duration::from_secs(5);
/// Nothing heard for this long: the other side is gone.
pub const SILENCE_LIMIT: Duration = Duration::from_secs(6);
/// The host waits this long after a wrong code before it takes the next try.
pub const WRONG_TRY_PAUSE: Duration = Duration::from_secs(1);
/// The sealed hello and welcome are a few bytes of JSON.
pub(crate) const HELLO_LIMIT: usize = 64 + TAG_LEN;
/// Hosts a guest tries, at most: an answer is easy to fake on a network, so a flood of them must not keep it busy.
const MAX_HOSTS: usize = 4;
/// A join gives up after this long, however many hosts answered.
const JOIN_LIMIT: Duration = Duration::from_secs(15);
const QUERY: &[u8; 5] = b"BLT1?";
const ANSWER: &[u8; 5] = b"BLT1!";
const NONCE_LEN: usize = 8;
const POLL: Duration = Duration::from_millis(100);
const DISCOVERY_WAIT: Duration = Duration::from_millis(1_500);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
/// Discovery answers per second, at most: a host is no use for flooding the network.
const ANSWERS_PER_SECOND: u32 = 20;
/// A guest on a Mac that can't reach the local network goes on asking this long: enough to answer macOS, or to find the
/// switch in System Settings.
const BLOCKED_LIMIT: Duration = Duration::from_secs(120);
/// A waiting host on a Mac knocks this often until a knock goes out, and then now and then, in case that changes.
const KNOCK_BLOCKED: Duration = Duration::from_secs(1);
const KNOCK_OPEN: Duration = Duration::from_secs(5);
/// Sends to the network that fail in a row, for any reason, before the listener hears it: one lost send is no news.
const FAILURES: u32 = 3;
/// Port 9 throws away what comes.
const KNOCK_AT: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::BROADCAST, 9);

/// Why a session or a try to join one ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// This side closed it.
    Closed,
    /// The other side said goodbye.
    Left,
    /// The other side went silent or the connection broke.
    Lost,
    /// The other side sent something that is not part of the protocol.
    Refused,
    TooManyTries,
    Expired,
    /// No host answered on this network.
    NotFound,
    /// A host answered, but the code did not open it.
    WrongCode,
    /// The discovery port is taken: another session is open on this PC.
    PortBusy,
    /// This Mac's Banana couldn't reach the local network until the guest gave up.
    Blocked,
    /// The system refused a socket, a thread or randomness.
    Failed,
}

#[derive(Debug)]
pub enum Event<M> {
    /// The host: a guest with the right code is in. The guest: it is in.
    Joined,
    /// The host on Banana's server: the code to show, `ROOM-SECRET`, once the server gave the room.
    Code(String),
    /// The host: a wrong code came; `left` more are allowed.
    WrongTry {
        left: u8,
    },
    /// Banana can't reach the local network. macOS may still wait for the listener's answer, the answer may have been
    /// no, or the connection may be the cause. `false` once a send goes out. Only a Mac says this, and only before
    /// anybody joined.
    Blocked(bool),
    Message(M),
    Ended(End),
}

type Sink<M> = Arc<dyn Fn(Event<M>) + Send + Sync>;

/// One side of an open session: send messages, or close it.
pub struct Link<Out> {
    out: Sender<Vec<u8>>,
    pub(crate) stop: Arc<AtomicBool>,
    /// Set before this side's goodbye goes out, so the other side closing in answer reads as [`End::Closed`].
    pub(crate) closing: Arc<AtomicBool>,
    stream: Arc<Mutex<Option<TcpStream>>>,
    _out: std::marker::PhantomData<fn(Out)>,
}

impl<Out> std::fmt::Debug for Link<Out> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Link").finish_non_exhaustive()
    }
}

impl<Out: Serialize> Link<Out> {
    pub(crate) fn new() -> (Self, Receiver<Vec<u8>>) {
        let (out, rx) = mpsc::channel();
        (
            Self {
                out,
                stop: Arc::new(AtomicBool::new(false)),
                closing: Arc::new(AtomicBool::new(false)),
                stream: Arc::new(Mutex::new(None)),
                _out: std::marker::PhantomData,
            },
            rx,
        )
    }

    /// Queues one message. False when it could not be encoded or the link is gone.
    pub fn send(&self, message: &Out) -> bool {
        wire::encode(message).is_ok_and(|bytes| self.out.send(bytes).is_ok())
    }

    /// Ends the session at once. `bye` goes first when given, so the other side hears it ended on purpose.
    pub fn close(&self, bye: Option<&Out>) {
        self.closing.store(true, Ordering::Release);
        if let Some(bye) = bye {
            let _ = self.send(bye);
            // The writer gets a moment to put it on the wire.
            thread::sleep(Duration::from_millis(50));
        }
        self.stop.store(true, Ordering::Release);
        if let Some(stream) = self
            .stream
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
        {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

impl<Out> Drop for Link<Out> {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(stream) = self
            .stream
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
        {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

/// Reads whole frames from a stream with a short read timeout, keeping partial ones between calls.
#[derive(Default)]
struct Frames {
    buf: Vec<u8>,
}

impl Frames {
    /// The next whole frame, `None` when the read timed out first or brought only part of one (so callers keep their
    /// deadlines even against a sender that drips one byte at a time). EOF and frames over `limit` bytes are errors.
    fn next(&mut self, stream: &mut TcpStream, limit: usize) -> io::Result<Option<Vec<u8>>> {
        let mut read_once = false;
        loop {
            if self.buf.len() >= 2 {
                let len = usize::from(u16::from_be_bytes([self.buf[0], self.buf[1]]));
                if len > limit.min(wire::MAX_FRAME) {
                    return Err(ErrorKind::InvalidData.into());
                }
                if self.buf.len() >= 2 + len {
                    let frame = self.buf[2..2 + len].to_vec();
                    self.buf.drain(..2 + len);
                    return Ok(Some(frame));
                }
            }
            if read_once {
                return Ok(None);
            }
            read_once = true;
            let mut chunk = [0u8; 4096];
            match stream.read(&mut chunk) {
                Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
                Ok(read) => self.buf.extend_from_slice(&chunk[..read]),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    return Ok(None);
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }

    /// The next frame within `deadline`, of at most `limit` bytes.
    fn within(
        &mut self,
        stream: &mut TcpStream,
        deadline: Instant,
        limit: usize,
    ) -> io::Result<Vec<u8>> {
        loop {
            if let Some(frame) = self.next(stream, limit)? {
                return Ok(frame);
            }
            if Instant::now() >= deadline {
                return Err(ErrorKind::TimedOut.into());
            }
        }
    }
}

fn write_frame(stream: &mut TcpStream, body: &[u8]) -> io::Result<()> {
    let len = u16::try_from(body.len())
        .ok()
        .filter(|len| usize::from(*len) <= wire::MAX_FRAME)
        .ok_or(ErrorKind::InvalidInput)?;
    let mut frame = Vec::with_capacity(2 + body.len());
    frame.extend_from_slice(&len.to_be_bytes());
    frame.extend_from_slice(body);
    stream.write_all(&frame)
}

/// Runs the open session on `stream`: a writer thread seals what [`Link::send`] queues, this thread opens what comes.
#[expect(
    clippy::too_many_arguments,
    reason = "the parts of one link, used once each"
)]
fn run_link<In>(
    mut stream: TcpStream,
    mut frames: Frames,
    keys: Keys,
    link_stop: Arc<AtomicBool>,
    closing: Arc<AtomicBool>,
    outgoing: Receiver<Vec<u8>>,
    decode: fn(&[u8]) -> Result<In, wire::WireError>,
    is_bye: fn(&In) -> bool,
    sink: Sink<In>,
) {
    let Keys { send, recv } = keys;
    let Ok(writer_stream) = stream.try_clone() else {
        sink(Event::Ended(End::Failed));
        return;
    };
    let writer_stop = Arc::clone(&link_stop);
    let writer = thread::Builder::new()
        .name("banana-listen-out".into())
        .spawn(move || write_sealed(writer_stream, send, outgoing, writer_stop));
    if writer.is_err() {
        sink(Event::Ended(End::Failed));
        return;
    }
    let end = read_sealed(
        &mut stream,
        &mut frames,
        recv,
        &link_stop,
        &closing,
        decode,
        is_bye,
        &sink,
    );
    link_stop.store(true, Ordering::Release);
    let _ = stream.shutdown(Shutdown::Both);
    sink(Event::Ended(end));
}

fn write_sealed(
    mut stream: TcpStream,
    mut sealer: Sealer,
    outgoing: Receiver<Vec<u8>>,
    stop: Arc<AtomicBool>,
) {
    while !stop.load(Ordering::Acquire) {
        match outgoing.recv_timeout(POLL) {
            Ok(plain) => {
                let Ok(sealed) = sealer.seal(&plain) else {
                    break;
                };
                if write_frame(&mut stream, &sealed).is_err() {
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    let _ = stream.shutdown(Shutdown::Both);
}

#[expect(
    clippy::too_many_arguments,
    reason = "the parts of one link, used once each"
)]
fn read_sealed<In>(
    stream: &mut TcpStream,
    frames: &mut Frames,
    mut opener: Opener,
    stop: &AtomicBool,
    closing: &AtomicBool,
    decode: fn(&[u8]) -> Result<In, wire::WireError>,
    is_bye: fn(&In) -> bool,
    sink: &Sink<In>,
) -> End {
    let mut heard = Instant::now();
    loop {
        if stop.load(Ordering::Acquire) {
            return End::Closed;
        }
        match frames.next(stream, wire::MAX_FRAME) {
            Ok(Some(sealed)) => {
                heard = Instant::now();
                let Ok(plain) = opener.open(&sealed) else {
                    return End::Refused;
                };
                let Ok(message) = decode(&plain) else {
                    return End::Refused;
                };
                if is_bye(&message) {
                    return End::Left;
                }
                sink(Event::Message(message));
            }
            Ok(None) => {
                if heard.elapsed() > SILENCE_LIMIT {
                    return End::Lost;
                }
            }
            Err(_) if stop.load(Ordering::Acquire) || closing.load(Ordering::Acquire) => {
                return End::Closed;
            }
            Err(_) => return End::Lost,
        }
    }
}

/// An open host session waiting for its guest, then talking to it.
#[derive(Debug)]
pub struct Host {
    pub link: Link<ToGuest>,
    /// The code to show.
    pub code: String,
}

/// Sends one datagram, as [`UdpSocket::send_to`] does. A test puts the refusal of macOS here.
pub type SendTo = Arc<dyn Fn(&UdpSocket, &[u8], SocketAddrV4) -> io::Result<usize> + Send + Sync>;

/// The network on which two Bananas find each other.
///
/// macOS asks the listener before an app may use the local network. Until the answer is yes, sending fails with "no route
/// to host", also while the question is on screen, and what others send to everybody never arrives, without an error. So a
/// guest hears it when it asks, and a waiting host has to send something of its own: an empty datagram that nobody reads.
/// A missing connection can give the same error, so it doesn't prove that macOS refused.
#[derive(Clone)]
pub struct Lan {
    address: Ipv4Addr,
    port: u16,
    /// Where a guest asks: the network first, and then this computer itself.
    ask: Vec<SocketAddrV4>,
    send: SendTo,
    mac: bool,
    /// How long a guest goes on asking while it can't reach the network.
    patience: Duration,
}

impl std::fmt::Debug for Lan {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Lan")
            .field("address", &self.address)
            .field("ask", &self.ask)
            .finish_non_exhaustive()
    }
}

impl Lan {
    /// The listener's own network.
    pub fn here() -> Self {
        Self {
            address: Ipv4Addr::UNSPECIFIED,
            port: DISCOVERY_PORT,
            ask: vec![
                SocketAddrV4::new(Ipv4Addr::BROADCAST, DISCOVERY_PORT),
                SocketAddrV4::new(Ipv4Addr::LOCALHOST, DISCOVERY_PORT),
            ],
            send: Arc::new(|udp, bytes, to| udp.send_to(bytes, to)),
            mac: cfg!(target_os = "macos"),
            patience: BLOCKED_LIMIT,
        }
    }

    /// This computer alone, for tests: nothing leaves it, so macOS has nothing to ask.
    pub fn loopback(port: u16) -> Self {
        Self {
            address: Ipv4Addr::LOCALHOST,
            port,
            ask: vec![SocketAddrV4::new(Ipv4Addr::LOCALHOST, port)],
            mac: false,
            ..Self::here()
        }
    }

    /// [`Self::loopback`] as on a Mac, for tests. All that would go out goes to `send`.
    pub fn loopback_on_a_mac(port: u16, send: SendTo) -> Self {
        Self {
            send,
            mac: true,
            ..Self::loopback(port)
        }
    }

    /// Whether the listener closed the session, so that nothing more may go out. Elsewhere the search runs to its end.
    fn silent(&self, stop: &AtomicBool) -> bool {
        self.mac && stop.load(Ordering::Acquire)
    }
}

/// What the sends to the network said so far. Only a Mac draws a conclusion from them.
struct Reach {
    mac: bool,
    failed: u32,
    blocked: bool,
}

impl Reach {
    fn new(lan: &Lan) -> Self {
        Self {
            mac: lan.mac,
            failed: 0,
            blocked: false,
        }
    }

    /// Whether Banana can't reach the local network, after one more send to it. The error of macOS counts at once, any
    /// other when it repeats, and only a send that goes out ends it.
    fn after(&mut self, sent: &io::Result<usize>) -> bool {
        match sent {
            Ok(_) => {
                self.failed = 0;
                self.blocked = false;
            }
            Err(error) => {
                self.failed += 1;
                self.blocked |= self.mac
                    && (error.kind() == ErrorKind::HostUnreachable || self.failed >= FAILURES);
            }
        }
        self.blocked
    }
}

/// [`host`] on this computer alone, for tests.
pub fn host_on(
    discovery_port: u16,
    sink: impl Fn(Event<ToHost>) + Send + Sync + 'static,
) -> Result<Host, End> {
    host(&Lan::loopback(discovery_port), sink)
}

/// Opens a session: binds the discovery port and a TCP port and waits for one guest with the code. `sink` hears every
/// event, from the threads of the session.
pub fn host(lan: &Lan, sink: impl Fn(Event<ToHost>) + Send + Sync + 'static) -> Result<Host, End> {
    let code = Code::new().ok_or(End::Failed)?;
    let udp = UdpSocket::bind(SocketAddrV4::new(lan.address, lan.port)).map_err(|e| {
        if e.kind() == ErrorKind::AddrInUse {
            End::PortBusy
        } else {
            End::Failed
        }
    })?;
    let listener = TcpListener::bind(SocketAddrV4::new(lan.address, 0)).map_err(|_| End::Failed)?;
    let tcp_port = listener.local_addr().map_err(|_| End::Failed)?.port();
    listener.set_nonblocking(true).map_err(|_| End::Failed)?;
    udp.set_read_timeout(Some(POLL)).map_err(|_| End::Failed)?;
    if lan.mac {
        udp.set_broadcast(true).map_err(|_| End::Failed)?;
    }
    let (link, outgoing) = Link::new();
    let shown = code.display();
    let waiting = Arc::new(AtomicBool::new(true));
    let sink: Sink<ToHost> = Arc::new(sink);

    let answer_waiting = Arc::clone(&waiting);
    let answer_stop = Arc::clone(&link.stop);
    let answer_sink = Arc::clone(&sink);
    let door = lan.clone();
    thread::Builder::new()
        .name("banana-listen-find".into())
        .spawn(move || {
            answer_discovery(
                udp,
                tcp_port,
                &door,
                &answer_waiting,
                &answer_stop,
                &answer_sink,
            );
        })
        .map_err(|_| End::Failed)?;

    let stop = Arc::clone(&link.stop);
    let closing = Arc::clone(&link.closing);
    let held = Arc::clone(&link.stream);
    thread::Builder::new()
        .name("banana-listen-host".into())
        .spawn(move || {
            let joined = accept_guest(listener, &code, &stop, &sink);
            waiting.store(false, Ordering::Release);
            drop(code);
            match joined {
                Ok((stream, frames, keys)) => {
                    if let Ok(clone) = stream.try_clone() {
                        *held.lock().unwrap_or_else(PoisonError::into_inner) = Some(clone);
                    }
                    sink(Event::Joined);
                    run_link(
                        stream,
                        frames,
                        keys,
                        stop,
                        closing,
                        outgoing,
                        wire::decode_to_host,
                        |m| matches!(m, ToHost::Bye),
                        sink,
                    );
                }
                Err(end) => sink(Event::Ended(end)),
            }
        })
        .map_err(|_| End::Failed)?;
    Ok(Host { link, code: shown })
}

fn answer_discovery(
    udp: UdpSocket,
    tcp_port: u16,
    lan: &Lan,
    waiting: &AtomicBool,
    stop: &AtomicBool,
    sink: &Sink<ToHost>,
) {
    let mut window = Instant::now();
    let mut answered = 0;
    let mut query = [0u8; 64];
    let mut knock_at = lan.mac.then(Instant::now);
    let mut blocked = false;
    let mut reach = Reach::new(lan);
    while waiting.load(Ordering::Acquire) && !stop.load(Ordering::Acquire) {
        if knock_at.is_some_and(|at| Instant::now() >= at) {
            let knocked = (lan.send)(&udp, &[], KNOCK_AT);
            let now_blocked = reach.after(&knocked);
            if now_blocked != blocked {
                blocked = now_blocked;
                sink(Event::Blocked(blocked));
            }
            let again = if knocked.is_err() {
                KNOCK_BLOCKED
            } else {
                KNOCK_OPEN
            };
            knock_at = Some(Instant::now() + again);
        }
        let Ok((len, from)) = udp.recv_from(&mut query) else {
            continue;
        };
        if lan.silent(stop) {
            break;
        }
        if len != QUERY.len() + NONCE_LEN || &query[..QUERY.len()] != QUERY {
            continue;
        }
        if window.elapsed() >= Duration::from_secs(1) {
            window = Instant::now();
            answered = 0;
        }
        if answered >= ANSWERS_PER_SECOND {
            continue;
        }
        answered += 1;
        let mut answer = Vec::with_capacity(ANSWER.len() + NONCE_LEN + 2);
        answer.extend_from_slice(ANSWER);
        answer.extend_from_slice(&query[QUERY.len()..len]);
        answer.extend_from_slice(&tcp_port.to_be_bytes());
        let _ = udp.send_to(&answer, from);
    }
    // Dropping the socket closes the port.
}

/// Takes connections one at a time until one pairs with the code.
fn accept_guest(
    listener: TcpListener,
    code: &Code,
    stop: &AtomicBool,
    sink: &Sink<ToHost>,
) -> Result<(TcpStream, Frames, Keys), End> {
    let opened = Instant::now();
    let mut wrong: u8 = 0;
    loop {
        if stop.load(Ordering::Acquire) {
            return Err(End::Closed);
        }
        if opened.elapsed() > CODE_LIFETIME {
            return Err(End::Expired);
        }
        let stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                thread::sleep(POLL);
                continue;
            }
            Err(_) => {
                thread::sleep(POLL);
                continue;
            }
        };
        match pair_as_host(stream, code) {
            Paired::Yes(stream, frames, keys) => return Ok((stream, frames, keys)),
            Paired::WrongCode => {
                wrong += 1;
                if wrong >= MAX_WRONG_TRIES {
                    return Err(End::TooManyTries);
                }
                sink(Event::WrongTry {
                    left: MAX_WRONG_TRIES - wrong,
                });
                thread::sleep(WRONG_TRY_PAUSE);
            }
            Paired::Dropped => {}
        }
    }
}

enum Paired {
    Yes(TcpStream, Frames, Keys),
    WrongCode,
    /// Not a Banana, too slow, or gone: not a guess at the code.
    Dropped,
}

fn pair_as_host(mut stream: TcpStream, code: &Code) -> Paired {
    let deadline = Instant::now() + PAIRING_DEADLINE;
    if stream.set_nonblocking(false).is_err()
        || stream.set_read_timeout(Some(POLL)).is_err()
        || stream.set_write_timeout(Some(PAIRING_DEADLINE)).is_err()
        || stream.set_nodelay(true).is_err()
    {
        return Paired::Dropped;
    }
    let mut frames = Frames::default();
    // The pairing message has one size; anything else is refused at once.
    let Ok(theirs) = frames.within(&mut stream, deadline, PAIRING_LEN) else {
        return Paired::Dropped;
    };
    let (pairing, ours) = Pairing::start(Role::Host, code);
    if write_frame(&mut stream, &ours).is_err() {
        return Paired::Dropped;
    }
    let Ok(mut keys) = pairing.finish(&theirs) else {
        return Paired::Dropped;
    };
    let Ok(hello) = frames.within(&mut stream, deadline, HELLO_LIMIT) else {
        return Paired::Dropped;
    };
    // The guest's first sealed frame opens only with the same code.
    let Ok(plain) = keys.recv.open(&hello) else {
        return Paired::WrongCode;
    };
    if !matches!(
        wire::decode_to_host(&plain),
        Ok(ToHost::Hello { v: wire::VERSION })
    ) {
        return Paired::Dropped;
    }
    let welcome = wire::encode(&ToGuest::Welcome { v: wire::VERSION });
    let sealed = welcome.ok().and_then(|plain| keys.send.seal(&plain).ok());
    match sealed {
        Some(sealed) if write_frame(&mut stream, &sealed).is_ok() => {
            Paired::Yes(stream, frames, keys)
        }
        _ => Paired::Dropped,
    }
}

/// A guest's session.
#[derive(Debug)]
pub struct Guest {
    pub link: Link<ToHost>,
}

/// [`join`] asking only `ask`, for tests.
pub fn join_on(
    code: Code,
    ask: Vec<SocketAddrV4>,
    sink: impl Fn(Event<ToGuest>) + Send + Sync + 'static,
) -> Result<Guest, End> {
    let lan = Lan {
        ask,
        ..Lan::loopback(0)
    };
    join(&lan, code, sink)
}

/// Looks for a host on this network and pairs with the first one the code opens. `sink` hears `Joined` and then the
/// host's messages, or `Ended` when no host took the code.
pub fn join(
    lan: &Lan,
    code: Code,
    sink: impl Fn(Event<ToGuest>) + Send + Sync + 'static,
) -> Result<Guest, End> {
    let lan = lan.clone();
    let (link, outgoing) = Link::new();
    let stop = Arc::clone(&link.stop);
    let closing = Arc::clone(&link.closing);
    let held = Arc::clone(&link.stream);
    let sink: Sink<ToGuest> = Arc::new(sink);
    thread::Builder::new()
        .name("banana-listen-guest".into())
        .spawn(move || {
            let hosts = match discover(&lan, &stop, &|blocked| sink(Event::Blocked(blocked))) {
                Ok(hosts) => hosts,
                Err(end) => {
                    sink(Event::Ended(end));
                    return;
                }
            };
            if hosts.is_empty() {
                sink(Event::Ended(End::NotFound));
                return;
            }
            let mut end = End::NotFound;
            let started = Instant::now();
            for host in hosts {
                if started.elapsed() > JOIN_LIMIT {
                    break;
                }
                if stop.load(Ordering::Acquire) {
                    sink(Event::Ended(End::Closed));
                    return;
                }
                match pair_as_guest(host, &code) {
                    Ok((stream, frames, keys)) => {
                        drop(code);
                        if let Ok(clone) = stream.try_clone() {
                            *held.lock().unwrap_or_else(PoisonError::into_inner) = Some(clone);
                        }
                        sink(Event::Joined);
                        run_link(
                            stream,
                            frames,
                            keys,
                            stop,
                            closing,
                            outgoing,
                            wire::decode_to_guest,
                            |m| matches!(m, ToGuest::Bye),
                            sink,
                        );
                        return;
                    }
                    Err(End::WrongCode) => end = End::WrongCode,
                    Err(_) => {}
                }
            }
            sink(Event::Ended(end));
        })
        .map_err(|_| End::Failed)?;
    Ok(Guest { link })
}

/// Asks for open sessions and collects the TCP addresses that answered, in the order they answered. While a Mac can't
/// reach the local network it goes on asking and `tell` hears it, so the search goes on by itself after an Allow.
fn discover(lan: &Lan, stop: &AtomicBool, tell: &dyn Fn(bool)) -> Result<Vec<SocketAddr>, End> {
    let udp = UdpSocket::bind(SocketAddrV4::new(lan.address, 0)).map_err(|_| End::Failed)?;
    udp.set_broadcast(true).map_err(|_| End::Failed)?;
    udp.set_read_timeout(Some(POLL)).map_err(|_| End::Failed)?;
    let mut nonce = [0u8; NONCE_LEN];
    aws_lc_rs::rand::fill(&mut nonce).map_err(|_| End::Failed)?;
    let mut query = Vec::with_capacity(QUERY.len() + NONCE_LEN);
    query.extend_from_slice(QUERY);
    query.extend_from_slice(&nonce);
    let mut started = Instant::now();
    let mut asked = 0u32;
    let mut reach = Reach::new(lan);
    let mut blocked_since: Option<Instant> = None;
    let mut found: Vec<SocketAddr> = Vec::new();
    let mut answer = [0u8; 64];
    while started.elapsed() < DISCOVERY_WAIT {
        // Three rounds, in case a datagram is lost.
        if asked < 3 && started.elapsed() >= Duration::from_millis(u64::from(asked) * 400) {
            for (place, to) in lan.ask.iter().enumerate() {
                if lan.silent(stop) {
                    return Err(End::Closed);
                }
                let sent = (lan.send)(&udp, &query, *to);
                // What becomes of the question to this computer itself says nothing about the network.
                if place == 0 {
                    reach.after(&sent);
                }
            }
            asked += 1;
            if reach.blocked {
                let since = *blocked_since.get_or_insert_with(|| {
                    tell(true);
                    Instant::now()
                });
                // A session on this Mac answers all the same.
                if found.is_empty() {
                    if since.elapsed() >= lan.patience {
                        return Err(End::Blocked);
                    }
                    // The search doesn't run out meanwhile.
                    started = Instant::now();
                    asked = 1;
                }
            } else if blocked_since.take().is_some() {
                tell(false);
                // This round is the first of three again: the ones before it never left.
                started = Instant::now();
                asked = 1;
            }
        }
        let Ok((len, from)) = udp.recv_from(&mut answer) else {
            continue;
        };
        let expected = ANSWER.len() + NONCE_LEN + 2;
        if len != expected
            || &answer[..ANSWER.len()] != ANSWER
            || answer[ANSWER.len()..ANSWER.len() + NONCE_LEN] != nonce
        {
            continue;
        }
        let port = u16::from_be_bytes([answer[expected - 2], answer[expected - 1]]);
        let host = SocketAddr::new(from.ip(), port);
        // One port per address, and only the first few addresses.
        if port != 0
            && found.len() < MAX_HOSTS
            && !found.iter().any(|known| known.ip() == host.ip())
        {
            found.push(host);
        }
    }
    Ok(found)
}

fn pair_as_guest(host: SocketAddr, code: &Code) -> Result<(TcpStream, Frames, Keys), End> {
    let deadline = Instant::now() + PAIRING_DEADLINE;
    let mut stream = TcpStream::connect_timeout(&host, CONNECT_TIMEOUT).map_err(|_| End::Lost)?;
    stream
        .set_read_timeout(Some(POLL))
        .map_err(|_| End::Failed)?;
    stream
        .set_write_timeout(Some(PAIRING_DEADLINE))
        .map_err(|_| End::Failed)?;
    stream.set_nodelay(true).map_err(|_| End::Failed)?;
    let (pairing, ours) = Pairing::start(Role::Guest, code);
    write_frame(&mut stream, &ours).map_err(|_| End::Lost)?;
    let mut frames = Frames::default();
    let theirs = frames
        .within(&mut stream, deadline, PAIRING_LEN)
        .map_err(|_| End::Lost)?;
    let mut keys = pairing.finish(&theirs).map_err(|_| End::Refused)?;
    let hello = wire::encode(&ToHost::Hello { v: wire::VERSION }).map_err(|_| End::Failed)?;
    let sealed = keys.send.seal(&hello).map_err(|_| End::Failed)?;
    write_frame(&mut stream, &sealed).map_err(|_| End::Lost)?;
    // A host that did not take the code closes without a word.
    let Ok(welcome) = frames.within(&mut stream, deadline, HELLO_LIMIT) else {
        return Err(End::WrongCode);
    };
    let plain = keys.recv.open(&welcome).map_err(|_| End::Refused)?;
    match wire::decode_to_guest(&plain) {
        Ok(ToGuest::Welcome { v: wire::VERSION }) => Ok((stream, frames, keys)),
        _ => Err(End::Refused),
    }
}

#[cfg(test)]
mod tests;
