use super::*;
use std::sync::atomic::AtomicU32;
use std::sync::mpsc::RecvTimeoutError;

/// How long a test waits for something that must arrive. It only keeps a broken test from hanging forever, so it is
/// far longer than a slow computer needs. A test that proves speed has its own limit.
const WAIT: Duration = Duration::from_secs(60);

fn free_udp_port() -> u16 {
    UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))
        .and_then(|socket| socket.local_addr())
        .map(|address| address.port())
        .expect("a free port")
}

fn events<M: Send + 'static>() -> (
    impl Fn(Event<M>) + Send + Sync + 'static,
    Receiver<Event<M>>,
) {
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    (
        move |event| {
            let _ = tx
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .send(event);
        },
        rx,
    )
}

fn next<M: std::fmt::Debug>(rx: &Receiver<Event<M>>) -> Event<M> {
    match rx.recv_timeout(WAIT) {
        Ok(event) => event,
        Err(RecvTimeoutError::Timeout) => panic!("no event within {WAIT:?}"),
        Err(RecvTimeoutError::Disconnected) => panic!("the sink is gone"),
    }
}

fn guest_of(port: u16, code: &str) -> (Guest, Receiver<Event<ToGuest>>) {
    let (sink, rx) = events();
    let guest = join_on(
        Code::parse(code).expect("a code"),
        vec![SocketAddrV4::new(Ipv4Addr::LOCALHOST, port)],
        sink,
    )
    .expect("joining starts");
    (guest, rx)
}

/// The sessions that answer on `port` of this computer.
fn hosts_at(port: u16) -> Vec<SocketAddr> {
    discover(&Lan::loopback(port), &AtomicBool::new(false), &|_| {}).expect("discovery")
}

#[test]
fn a_guest_with_the_code_joins_and_both_sides_talk() {
    let port = free_udp_port();
    let (sink, host_rx) = events();
    let host = host_on(port, sink).expect("a session");
    let (guest, guest_rx) = guest_of(port, &host.code);
    assert!(matches!(next(&host_rx), Event::Joined));
    assert!(matches!(next(&guest_rx), Event::Joined));

    assert!(host.link.send(&ToGuest::State {
        n: 1,
        playing: true,
        pos: 500,
        at: 7
    }));
    match next(&guest_rx) {
        Event::Message(ToGuest::State { pos, .. }) => assert_eq!(pos, 500),
        other => panic!("{other:?}"),
    }
    assert!(guest.link.send(&ToHost::Ping { id: 4 }));
    assert!(matches!(
        next(&host_rx),
        Event::Message(ToHost::Ping { id: 4 })
    ));

    // Once the guest is in, the discovery port and the TCP port are closed.
    thread::sleep(Duration::from_millis(300));
    assert!(UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port)).is_ok());
    let (second, second_rx) = guest_of(port, &host.code);
    assert!(matches!(next(&second_rx), Event::Ended(End::NotFound)));
    drop(second);

    guest.link.close(Some(&ToHost::Bye));
    assert!(matches!(next(&host_rx), Event::Ended(End::Left)));
    assert!(matches!(next(&guest_rx), Event::Ended(End::Closed)));
}

#[test]
fn wrong_codes_are_counted_and_end_the_session_at_the_limit() {
    let port = free_udp_port();
    let (sink, host_rx) = events();
    let host = host_on(port, sink).expect("a session");
    let wrong = if host.code == "ZZZ-ZZZ" {
        "YYY-YYY"
    } else {
        "ZZZ-ZZZ"
    };
    for left in (1..MAX_WRONG_TRIES).rev() {
        let (_guest, guest_rx) = guest_of(port, wrong);
        assert!(matches!(next(&guest_rx), Event::Ended(End::WrongCode)));
        match next(&host_rx) {
            Event::WrongTry { left: now } => assert_eq!(now, left),
            other => panic!("{other:?}"),
        }
    }
    let (_guest, guest_rx) = guest_of(port, wrong);
    assert!(matches!(next(&guest_rx), Event::Ended(End::WrongCode)));
    assert!(matches!(next(&host_rx), Event::Ended(End::TooManyTries)));
    // Not even the right code gets in now.
    thread::sleep(Duration::from_millis(300));
    let (_guest, guest_rx) = guest_of(port, &host.code);
    assert!(matches!(next(&guest_rx), Event::Ended(End::NotFound)));
}

#[test]
fn a_guest_that_goes_away_without_a_word_ends_the_host_session() {
    let port = free_udp_port();
    let (sink, host_rx) = events();
    let host = host_on(port, sink).expect("a session");
    let (guest, guest_rx) = guest_of(port, &host.code);
    assert!(matches!(next(&host_rx), Event::Joined));
    assert!(matches!(next(&guest_rx), Event::Joined));
    drop(guest);
    assert!(matches!(next(&host_rx), Event::Ended(End::Lost)));
}

#[test]
fn closing_a_waiting_session_closes_its_ports() {
    let port = free_udp_port();
    let (sink, host_rx) = events();
    let host = host_on(port, sink).expect("a session");
    // Two sessions on one PC cannot both wait.
    let (other, _) = events::<ToHost>();
    assert_eq!(host_on(port, other).unwrap_err(), End::PortBusy);
    host.link.close(None);
    assert!(matches!(next(&host_rx), Event::Ended(End::Closed)));
    thread::sleep(Duration::from_millis(300));
    assert!(UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port)).is_ok());
}

#[test]
fn nobody_answering_ends_the_join() {
    let (_guest, guest_rx) = guest_of(free_udp_port(), "ABC-DEF");
    assert!(matches!(next(&guest_rx), Event::Ended(End::NotFound)));
}

#[test]
fn garbage_on_the_tcp_port_is_not_a_guess() {
    let port = free_udp_port();
    let (sink, host_rx) = events();
    let host = host_on(port, sink).expect("a session");
    // Find the TCP port the way a guest does, then send it noise.
    let hosts = hosts_at(port);
    let mut noise = TcpStream::connect(hosts[0]).expect("connects");
    noise.write_all(&[0xff, 0xff, 1, 2, 3]).expect("writes");
    drop(noise);
    let (_guest, guest_rx) = guest_of(port, &host.code);
    assert!(matches!(next(&host_rx), Event::Joined));
    assert!(matches!(next(&guest_rx), Event::Joined));
}

#[test]
fn a_sender_that_drips_bytes_does_not_hold_the_pairing() {
    let port = free_udp_port();
    let (sink, host_rx) = events();
    let host = host_on(port, sink).expect("a session");
    let hosts = hosts_at(port);
    let mut drip = TcpStream::connect(hosts[0]).expect("connects");
    let started = Instant::now();
    // The length of a real pairing message, then one byte every 90 ms: the host gives up at its deadline.
    let _ = drip.write_all(&(PAIRING_LEN as u16).to_be_bytes());
    while drip.write_all(&[1]).is_ok() && started.elapsed() < PAIRING_DEADLINE * 3 {
        thread::sleep(Duration::from_millis(90));
    }
    let held = started.elapsed();
    assert!(
        held < PAIRING_DEADLINE + Duration::from_secs(2),
        "held for {held:?}"
    );
    let (_guest, guest_rx) = guest_of(port, &host.code);
    assert!(matches!(next(&host_rx), Event::Joined));
    assert!(matches!(next(&guest_rx), Event::Joined));
}

#[test]
fn a_pairing_frame_of_the_wrong_size_is_refused_at_once() {
    let port = free_udp_port();
    let (sink, _host_rx) = events();
    let _host = host_on(port, sink).expect("a session");
    let hosts = hosts_at(port);
    let mut wrong = TcpStream::connect(hosts[0]).expect("connects");
    wrong.write_all(&[0, 200]).expect("writes");
    wrong
        .set_read_timeout(Some(Duration::from_secs(4)))
        .expect("timeout");
    let started = Instant::now();
    let mut byte = [0u8; 1];
    // The host closes the connection instead of waiting for 200 bytes.
    assert!(matches!(wrong.read(&mut byte), Ok(0) | Err(_)));
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn a_flood_of_discovery_answers_gives_a_few_hosts_one_per_address() {
    let fake = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)).expect("a socket");
    let port = fake.local_addr().expect("address").port();
    let answering = thread::spawn(move || {
        let mut query = [0u8; 64];
        if let Ok((len, from)) = fake.recv_from(&mut query) {
            for tcp in 1..200u16 {
                let mut answer = ANSWER.to_vec();
                answer.extend_from_slice(&query[QUERY.len()..len]);
                answer.extend_from_slice(&tcp.to_be_bytes());
                let _ = fake.send_to(&answer, from);
            }
        }
    });
    let hosts = hosts_at(port);
    answering.join().expect("the fake ends");
    assert_eq!(hosts.len(), 1);
}

/// macOS as it answers an app that may not use the local network yet, and what went through once it may. Nothing goes to
/// the network: a question for another computer only lands on this one.
struct Macos {
    /// How a send fails now. EHOSTUNREACH is what the kernel gives until the listener allows it.
    fails: Mutex<Option<ErrorKind>>,
    sent: Mutex<Vec<(Vec<u8>, SocketAddrV4)>>,
}

impl Macos {
    fn asking() -> Arc<Self> {
        Arc::new(Self {
            fails: Mutex::new(Some(ErrorKind::HostUnreachable)),
            sent: Mutex::new(Vec::new()),
        })
    }

    fn lan(self: &Arc<Self>, port: u16) -> Lan {
        let macos = Arc::clone(self);
        Lan::loopback_on_a_mac(
            port,
            Arc::new(move |udp, bytes, to| {
                macos.sent.lock().unwrap().push((bytes.to_vec(), to));
                if let Some(kind) = *macos.fails.lock().unwrap() {
                    return Err(kind.into());
                }
                if to.ip().is_loopback() {
                    udp.send_to(bytes, to)
                } else {
                    Ok(bytes.len())
                }
            }),
        )
    }

    fn allow(&self, yes: bool) {
        self.fail((!yes).then_some(ErrorKind::HostUnreachable));
    }

    fn fail(&self, kind: Option<ErrorKind>) {
        *self.fails.lock().unwrap() = kind;
    }

    fn tries(&self) -> usize {
        self.sent.lock().unwrap().len()
    }

    /// Returns once `more` other sends were tried.
    fn tried(&self, more: usize) {
        let (from, started) = (self.tries(), Instant::now());
        while self.tries() < from + more {
            assert!(started.elapsed() < WAIT, "it stopped asking");
            thread::sleep(Duration::from_millis(10));
        }
    }
}

#[test]
fn a_waiting_host_hears_that_macos_keeps_it_off_the_network_and_that_it_stopped() {
    let macos = Macos::asking();
    let (sink, rx) = events();
    let port = free_udp_port();
    let session = host(&macos.lan(port), sink).expect("a session");
    // At once, and before any guest came: macOS drops what a guest sends without a word.
    assert!(matches!(next(&rx), Event::Blocked(true)));
    macos.tried(1);
    macos.allow(true);
    assert!(
        matches!(next(&rx), Event::Blocked(false)),
        "said once each time"
    );
    // The listener can change the answer while the code waits.
    macos.allow(false);
    assert!(matches!(next(&rx), Event::Blocked(true)));
    // An empty message that every computer throws away.
    for (bytes, to) in macos.sent.lock().unwrap().iter() {
        assert!(bytes.is_empty());
        assert_eq!(*to, "255.255.255.255:9".parse().unwrap());
    }
    macos.allow(true);
    let (_guest, guest_rx) = guest_of(port, &session.code);
    assert!(matches!(next(&guest_rx), Event::Joined));
    let mut heard = next(&rx);
    if matches!(heard, Event::Blocked(false)) {
        heard = next(&rx);
    }
    assert!(matches!(heard, Event::Joined), "{heard:?}");
}

#[test]
fn a_waiting_host_that_is_not_on_a_mac_sends_nothing_of_its_own() {
    let (mac, pc) = (Macos::asking(), Macos::asking());
    let port = free_udp_port();
    let lan = Lan {
        mac: false,
        ..pc.lan(port)
    };
    let (sink, rx) = events();
    let session = host(&lan, sink).expect("a session");
    // A host on a Mac that opens after it knocks and knocks again, so the other one had the time for both.
    let (mac_sink, _mac_rx) = events();
    let _on_a_mac = host(&mac.lan(free_udp_port()), mac_sink).expect("a session");
    mac.tried(2);
    // It was there all along: a guest finds it, and nobody heard a warning before.
    let (_guest, _guest_rx) = guest_of(port, &session.code);
    assert!(matches!(next(&rx), Event::Joined));
    assert_eq!(pc.tries(), 0);
}

#[test]
fn a_guest_goes_on_by_itself_after_the_listener_lets_banana_use_the_network() {
    let macos = Macos::asking();
    let port = free_udp_port();
    let (sink, _host_rx) = events();
    let session = host_on(port, sink).expect("a session");
    let (sink, rx) = events();
    let code = Code::parse(&session.code).expect("a code");
    let _guest = join(&macos.lan(port), code, sink).expect("joining starts");
    assert!(matches!(next(&rx), Event::Blocked(true)));
    // Longer than a search takes, so it is the refusal that keeps it going.
    let refused = Instant::now();
    while refused.elapsed() < DISCOVERY_WAIT + Duration::from_millis(500) {
        macos.tried(1);
    }
    assert!(rx.try_recv().is_err(), "told once, and not given up");
    macos.allow(true);
    assert!(matches!(next(&rx), Event::Blocked(false)));
    assert!(matches!(next(&rx), Event::Joined));
}

#[test]
fn a_guest_that_is_let_in_late_still_says_when_there_is_no_session() {
    let macos = Macos::asking();
    let (sink, rx) = events();
    let code = Code::parse("ABC-DEF").expect("a code");
    let _guest = join(&macos.lan(free_udp_port()), code, sink).expect("joining starts");
    assert!(matches!(next(&rx), Event::Blocked(true)));
    macos.allow(true);
    assert!(matches!(next(&rx), Event::Blocked(false)));
    assert!(matches!(next(&rx), Event::Ended(End::NotFound)));
}

#[test]
fn a_guest_that_is_never_let_in_ends_and_says_why() {
    let macos = Macos::asking();
    let (sink, rx) = events();
    let code = Code::parse("ABC-DEF").expect("a code");
    let lan = Lan {
        patience: Duration::from_millis(900),
        ..macos.lan(free_udp_port())
    };
    let _guest = join(&lan, code, sink).expect("joining starts");
    assert!(matches!(next(&rx), Event::Blocked(true)));
    assert!(matches!(next(&rx), Event::Ended(End::Blocked)));
}

#[test]
fn a_guest_that_stops_waiting_for_macos_is_gone_at_once() {
    let macos = Macos::asking();
    let (sink, rx) = events();
    let code = Code::parse("ABC-DEF").expect("a code");
    let guest = join(&macos.lan(free_udp_port()), code, sink).expect("joining starts");
    assert!(matches!(next(&rx), Event::Blocked(true)));
    guest.link.close(None);
    assert!(matches!(next(&rx), Event::Ended(End::Closed)));
}

/// A `send` that always fails like this.
fn failing(kind: ErrorKind) -> SendTo {
    Arc::new(move |_, _, _| Err(kind.into()))
}

#[test]
fn the_error_of_macos_warns_at_once_and_any_other_when_it_repeats() {
    let port = free_udp_port();
    let mac = Lan::loopback(port);
    let mac = Lan { mac: true, ..mac };
    let pc = Lan::loopback(port);
    let after = |reach: &mut Reach, kind: ErrorKind| reach.after(&Err(kind.into()));

    assert!(after(&mut Reach::new(&mac), ErrorKind::HostUnreachable));
    let mut reach = Reach::new(&mac);
    // One failure now and then is no news.
    for _ in 0..5 {
        assert!(!after(&mut reach, ErrorKind::NetworkUnreachable));
        assert!(!after(&mut reach, ErrorKind::NetworkDown));
        assert!(!reach.after(&Ok(0)));
    }
    assert!(!after(&mut reach, ErrorKind::NetworkUnreachable));
    assert!(!after(&mut reach, ErrorKind::NetworkDown));
    assert!(after(&mut reach, ErrorKind::NetworkUnreachable));
    assert!(!reach.after(&Ok(0)));

    // Elsewhere nothing warns, and a search that can't send ends as it did.
    let mut reach = Reach::new(&pc);
    for kind in [ErrorKind::HostUnreachable, ErrorKind::NetworkUnreachable] {
        for _ in 0..5 {
            assert!(!after(&mut reach, kind));
        }
        let lan = Lan {
            send: failing(kind),
            ..pc.clone()
        };
        let (sink, rx) = events();
        let code = Code::parse("ABC-DEF").expect("a code");
        let _guest = join(&lan, code, sink).expect("joining starts");
        assert!(matches!(next(&rx), Event::Ended(End::NotFound)));
    }
    // Elsewhere a waiting host sends nothing of its own.
    assert_eq!(Lan::here().mac, cfg!(target_os = "macos"));
    assert!(!pc.mac);
}

#[test]
fn without_a_network_who_waits_and_who_joins_hear_it_and_go_on_once_it_is_back() {
    let macos = Macos::asking();
    macos.fail(Some(ErrorKind::NetworkUnreachable));
    let port = free_udp_port();
    let (sink, host_rx) = events();
    let started = Instant::now();
    let session = host(&macos.lan(port), sink).expect("a session");
    assert!(matches!(next(&host_rx), Event::Blocked(true)));
    // It tries again soon, not at the pace of a host that gets through.
    assert!(started.elapsed() < KNOCK_OPEN * 2);
    assert!(macos.tries() >= 3, "not from one failure");

    let macos = Macos::asking();
    macos.fail(Some(ErrorKind::NetworkUnreachable));
    let (sink, rx) = events();
    let code = Code::parse(&session.code).expect("a code");
    let _guest = join(&macos.lan(port), code, sink).expect("joining starts");
    assert!(matches!(next(&rx), Event::Blocked(true)));
    assert!(macos.tries() >= 3, "not from one failure");
    macos.allow(true);
    assert!(matches!(next(&rx), Event::Blocked(false)));
    assert!(matches!(next(&rx), Event::Joined));
}

/// What the network and this computer itself answer to each round of a guest, the last ones again after that.
fn asking_both(rounds: Vec<[Option<ErrorKind>; 2]>) -> (Vec<bool>, Result<Vec<SocketAddr>, End>) {
    let port = free_udp_port();
    let sent = AtomicU32::new(0);
    // Nothing goes to the network here, nor anywhere else.
    let send: SendTo = Arc::new(move |_, bytes, to| {
        let round = sent.fetch_add(1, Ordering::AcqRel) as usize / 2;
        let answers = rounds[round.min(rounds.len() - 1)];
        match answers[usize::from(to.ip().is_loopback())] {
            Some(kind) => Err(kind.into()),
            None => Ok(bytes.len()),
        }
    });
    let lan = Lan {
        // The two that `Lan::here` asks.
        ask: vec![
            SocketAddrV4::new(Ipv4Addr::BROADCAST, port),
            SocketAddrV4::new(Ipv4Addr::LOCALHOST, port),
        ],
        patience: Duration::from_millis(900),
        ..Lan::loopback_on_a_mac(port, send)
    };
    let told = Mutex::new(Vec::new());
    let found = discover(&lan, &AtomicBool::new(false), &|blocked| {
        told.lock().unwrap().push(blocked);
    });
    (told.into_inner().unwrap(), found)
}

#[test]
fn only_the_network_counts_for_the_warning_of_a_guest() {
    let (host, network) = (
        Some(ErrorKind::HostUnreachable),
        Some(ErrorKind::NetworkUnreachable),
    );
    // What goes out to this Mac itself doesn't end it.
    let rounds = vec![[host, None], [network, None]];
    assert_eq!(asking_both(rounds), (vec![true], Err(End::Blocked)));
    // The network is back, and only the question to this Mac itself fails.
    for own in [host, network] {
        let rounds = vec![[host, None], [None, own]];
        assert_eq!(asking_both(rounds), (vec![true, false], Ok(Vec::new())));
        assert_eq!(asking_both(vec![[None, own]]), (Vec::new(), Ok(Vec::new())));
    }
}

#[test]
fn a_guest_asks_the_network_of_the_listener_before_this_computer() {
    let sent = Arc::new(Mutex::new(Vec::new()));
    let tried = Arc::clone(&sent);
    // macOS keeps Banana off the network, and what stays on this Mac goes through. Nothing goes out here.
    let send: SendTo = Arc::new(move |_, bytes, to| {
        tried.lock().unwrap().push(to);
        if to.ip().is_loopback() {
            Ok(bytes.len())
        } else {
            Err(ErrorKind::HostUnreachable.into())
        }
    });
    // The places are those of the app; only what the test must not do is changed.
    let lan = Lan {
        address: Ipv4Addr::LOCALHOST,
        send,
        mac: true,
        patience: Duration::ZERO,
        ..Lan::here()
    };
    let told = Mutex::new(Vec::new());
    let found = discover(&lan, &AtomicBool::new(false), &|blocked| {
        told.lock().unwrap().push(blocked);
    });
    // The first place decides the warning, so in the other order nobody would hear of it.
    assert_eq!(found, Err(End::Blocked));
    assert_eq!(told.into_inner().unwrap(), [true]);
    let network = SocketAddrV4::new(Ipv4Addr::BROADCAST, DISCOVERY_PORT);
    let itself = SocketAddrV4::new(Ipv4Addr::LOCALHOST, DISCOVERY_PORT);
    assert_eq!(*sent.lock().unwrap(), [network, itself]);
}

/// What an event says about the network; `None` for any other event.
fn warning<M>(event: Event<M>) -> Option<bool> {
    match event {
        Event::Blocked(blocked) => Some(blocked),
        _ => None,
    }
}

#[test]
fn only_a_send_that_goes_out_ends_the_warning() {
    for guest in [false, true] {
        let macos = Macos::asking();
        let lan = macos.lan(free_udp_port());
        let (told, rx) = mpsc::channel();
        let _open: Box<dyn std::any::Any> = if guest {
            let code = Code::parse("ABC-DEF").expect("a code");
            let sink = move |event| {
                let _ = told.send(warning(event));
            };
            Box::new(join(&lan, code, sink).expect("joining starts"))
        } else {
            let sink = move |event| {
                let _ = told.send(warning(event));
            };
            Box::new(host(&lan, sink).expect("a session"))
        };
        assert_eq!(rx.recv_timeout(WAIT), Ok(Some(true)), "guest: {guest}");
        // Wi-Fi goes away, or the send fails for a reason of its own.
        for kind in [ErrorKind::NetworkUnreachable, ErrorKind::PermissionDenied] {
            macos.fail(Some(kind));
            macos.tried(3);
            assert!(rx.try_recv().is_err(), "guest: {guest}, {kind:?}");
        }
        macos.allow(true);
        assert_eq!(rx.recv_timeout(WAIT), Ok(Some(false)), "guest: {guest}");
    }
}

#[test]
fn after_an_allow_a_guest_asks_three_times_again() {
    let port = free_udp_port();
    let (sink, _host_rx) = events();
    let session = host_on(port, sink).expect("a session");
    let allowed = Arc::new(AtomicBool::new(false));
    let went_out = Arc::new(Mutex::new(Vec::new()));
    let (may, times) = (Arc::clone(&allowed), Arc::clone(&went_out));
    let send: SendTo = Arc::new(move |udp, bytes, to| {
        if !may.load(Ordering::Acquire) {
            return Err(ErrorKind::HostUnreachable.into());
        }
        let mut times = times.lock().unwrap();
        times.push(Instant::now());
        // The network loses the first two.
        if times.len() < 3 {
            Ok(bytes.len())
        } else {
            udp.send_to(bytes, to)
        }
    });
    let (sink, rx) = events();
    let code = Code::parse(&session.code).expect("a code");
    let _guest = join(&Lan::loopback_on_a_mac(port, send), code, sink).expect("joining starts");
    assert!(matches!(next(&rx), Event::Blocked(true)));
    allowed.store(true, Ordering::Release);
    assert!(matches!(next(&rx), Event::Blocked(false)));
    let end = next(&rx);
    assert!(matches!(end, Event::Joined), "{end:?}");
    // As far apart as in a search that was never held up.
    let times = went_out.lock().unwrap();
    assert_eq!(times.len(), 3);
    assert!(times[2] - times[0] >= Duration::from_millis(790));
}

/// A `send` that closes the session with its send number `last`, and how many came.
fn closing_at(last: u32, fails: bool, stop: &Arc<AtomicBool>) -> (SendTo, Arc<AtomicU32>) {
    let sent = Arc::new(AtomicU32::new(0));
    let (count, stop) = (Arc::clone(&sent), Arc::clone(stop));
    let send: SendTo = Arc::new(move |_, bytes, _| {
        if count.fetch_add(1, Ordering::AcqRel) + 1 == last {
            stop.store(true, Ordering::Release);
        }
        if fails {
            Err(ErrorKind::HostUnreachable.into())
        } else {
            Ok(bytes.len())
        }
    });
    (send, sent)
}

#[test]
fn a_guest_on_a_mac_sends_nothing_after_cancel() {
    let port = free_udp_port();
    let to = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port);
    for fails in [false, true] {
        // In the middle of a round, and between two.
        for last in [1, 2, 3] {
            let stop = Arc::new(AtomicBool::new(false));
            let (send, sent) = closing_at(last, fails, &stop);
            let lan = Lan {
                ask: vec![to, to],
                patience: Duration::from_secs(3),
                ..Lan::loopback_on_a_mac(port, send)
            };
            assert_eq!(discover(&lan, &stop, &|_| {}), Err(End::Closed));
            assert_eq!(sent.load(Ordering::Acquire), last, "fails: {fails}");
        }
    }
    // Elsewhere the three rounds are as they were.
    let stop = Arc::new(AtomicBool::new(false));
    let (send, sent) = closing_at(1, false, &stop);
    let pc = Lan {
        ask: vec![to, to],
        mac: false,
        ..Lan::loopback_on_a_mac(port, send)
    };
    assert_eq!(discover(&pc, &stop, &|_| {}), Ok(Vec::new()));
    assert_eq!(sent.load(Ordering::Acquire), 6);
}

#[test]
fn a_host_on_a_mac_knocks_no_more_once_its_guest_is_in() {
    // A knock that fails comes again after a second instead of five. None of them goes out.
    let macos = Macos::asking();
    let port = free_udp_port();
    let (sink, host_rx) = events();
    let session = host(&macos.lan(port), sink).expect("a session");
    assert!(matches!(next(&host_rx), Event::Blocked(true)));
    macos.tried(1);
    let (_guest, guest_rx) = guest_of(port, &session.code);
    assert!(matches!(next(&guest_rx), Event::Joined));
    assert!(matches!(next(&host_rx), Event::Joined));
    // Only the knock that was on its way when the guest came may still follow.
    let knocks = macos.tries();
    thread::sleep(KNOCK_BLOCKED * 3);
    assert!(macos.tries() <= knocks + 1, "it goes on knocking");
    let sent = macos.sent.lock().unwrap();
    assert!(
        sent.iter()
            .all(|(bytes, to)| bytes.is_empty() && *to == KNOCK_AT)
    );
}

#[test]
fn a_waiting_host_on_a_mac_sends_nothing_after_it_is_closed() {
    for last in [1, 2] {
        let stop = Arc::new(AtomicBool::new(false));
        let (send, sent) = closing_at(last, true, &stop);
        let waiting = Arc::new(AtomicBool::new(true));
        let (over, count) = (Arc::clone(&waiting), Arc::clone(&sent));
        // One knock too many ends the loop as well, so that a mistake fails here and does not hang.
        let send: SendTo = Arc::new(move |udp, bytes, to| {
            let result = send(udp, bytes, to);
            if count.load(Ordering::Acquire) > last {
                over.store(false, Ordering::Release);
            }
            result
        });
        let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
        udp.set_read_timeout(Some(POLL)).unwrap();
        let lan = Lan::loopback_on_a_mac(0, send);
        let sink: Sink<ToHost> = Arc::new(|_| {});
        answer_discovery(udp, 1, &lan, &waiting, &stop, &sink);
        assert_eq!(sent.load(Ordering::Acquire), last);
    }

    // Nor does it answer a guest that asks while it closes.
    let macos = Macos::asking();
    macos.allow(true);
    let port = free_udp_port();
    let (sink, _rx) = events();
    let session = host(&macos.lan(port), sink).expect("a session");
    let guest = UdpSocket::bind("127.0.0.1:0").unwrap();
    guest
        .set_read_timeout(Some(Duration::from_millis(500)))
        .unwrap();
    let query = [&QUERY[..], &[7; NONCE_LEN]].concat();
    let mut answer = [0; 64];
    guest.send_to(&query, ("127.0.0.1", port)).unwrap();
    assert!(
        guest.recv_from(&mut answer).is_ok(),
        "it answers until then"
    );
    session.link.close(None);
    let _ = guest.send_to(&query, ("127.0.0.1", port));
    assert!(guest.recv_from(&mut answer).is_err());
}
