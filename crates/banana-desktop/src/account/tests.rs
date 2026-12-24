use super::*;

fn frame(payload: &str) -> String {
    format!(r#"{{"v":1,"id":7,"sender":"ui","op":"account","payload":{payload}}}"#)
}

#[test]
fn the_page_can_ask_only_what_it_may() {
    assert_eq!(
        page_request(&frame(r#"{"do":"signIn"}"#)),
        Some(PageRequest::SignIn)
    );
    assert_eq!(
        page_request(&frame(r#"{"do":"sync","on":false}"#)),
        Some(PageRequest::Sync(false))
    );
    assert_eq!(
        page_request(&frame(r#"{"do":"tz","minutes":-180}"#)),
        Some(PageRequest::Tz(-180))
    );
    assert_eq!(
        page_request(&frame(r#"{"do":"old","on":false}"#)),
        Some(PageRequest::Old(false, Vec::new()))
    );
    let like = r#"{"title":"A","artist":"B","source":"pc","liked":true,"at":5}"#;
    assert!(
        matches!(page_request(&frame(&format!(r#"{{"do":"likes","changes":[{like}]}}"#))), Some(PageRequest::Likes(l)) if l.len() == 1)
    );
    for bad in [
        r#"{"do":"signIn","on":true}"#,
        r#"{"do":"sync"}"#,
        r#"{"do":"tz","minutes":5000}"#,
        r#"{"do":"likes"}"#,
        r#"{"do":"applied","ids":["UPPER"]}"#,
        r#"{"do":"likes","changes":[{"title":"A","artist":"B","source":"pc","liked":true,"path":"C:\\x"}]}"#,
        r#"{"do":"likes","changes":[{"title":"A","artist":"B","source":"web","liked":true}]}"#,
        r#"{"do":"token"}"#,
        r#"{"do":"signIn","extra":1}"#,
    ] {
        assert_eq!(page_request(&frame(bad)), None, "{bad}");
    }
    let many = vec![like; 51].join(",");
    assert_eq!(
        page_request(&frame(&format!(r#"{{"do":"likes","changes":[{many}]}}"#))),
        None
    );
    assert_eq!(
        page_request(r#"{"v":1,"id":0,"sender":"ui","op":"account","payload":{"do":"signIn"}}"#),
        None
    );
    assert_eq!(
        page_request(r#"{"v":1,"id":3,"sender":"ui","op":"other","payload":{"do":"signIn"}}"#),
        None
    );
}

#[test]
fn the_site_is_https_unless_a_test_build_points_at_this_pc() {
    assert_eq!(
        Site::public(SITE).map(|s| s.base).as_deref(),
        Some("https://bananatunes.com")
    );
    assert_eq!(
        Site::public("https://banana.example/")
            .map(|s| s.base)
            .as_deref(),
        Some("https://banana.example")
    );
    for bad in [
        "http://banana.example",
        "https://",
        "https://a.b/path",
        "https://user@a.b",
        "https://A.B",
        "https://a.b:8080",
    ] {
        assert_eq!(Site::public(bad), None, "{bad}");
    }
    assert_eq!(
        Site::local("http://localhost:8080").map(|s| (s.base, s.local)),
        Some(("http://localhost:8080".into(), true))
    );
    assert!(Site::local("http://127.0.0.1:8080/").is_some());
    for bad in [
        "http://example.com:8080",
        "http://localhost",
        "http://localhost:0",
        "https://localhost:8080",
        "http://localhost:8080/x",
    ] {
        assert_eq!(Site::local(bad), None, "{bad}");
    }
}

#[test]
fn times_go_out_and_come_back_the_same() {
    assert_eq!(iso(0), "1970-01-01T00:00:00.000Z");
    assert_eq!(iso(1_798_131_293_785), "2026-12-24T16:54:53.785Z");
    for ms in [0, 951_782_400_123, 1_798_131_293_785, 4_102_444_799_999] {
        assert_eq!(parse_iso_ms(&iso(ms)), Some(ms));
    }
    assert_eq!(
        parse_iso_ms("2026-12-24T17:08:13Z"),
        Some(1_798_132_093_000)
    );
    for bad in [
        "2026-13-01T00:00:00Z",
        "2026-12-24 17:08:13Z",
        "2026-12-24T17:08:13",
        "yesterday",
    ] {
        assert_eq!(parse_iso_ms(bad), None, "{bad}");
    }
}

#[test]
fn the_browser_answer_counts_only_with_the_state_banana_made() {
    let get = |q: &str| format!("GET /done?{q} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
    assert_eq!(
        net::code_from(&get("code=abc-1_2&state=s1"), "s1")
            .as_deref()
            .map(String::as_str),
        Some("abc-1_2")
    );
    assert_eq!(
        net::code_from(&get("state=s1&code=abc"), "s1")
            .as_deref()
            .map(String::as_str),
        Some("abc")
    );
    for (q, why) in [
        ("code=abc&state=s2", "another state"),
        ("code=abc", "no state"),
        ("code=a%20b&state=s1", "escapes"),
        ("code=abc&state=s1&code=def", "twice"),
        ("code=abc&state=s1&x=1", "something more"),
    ] {
        assert!(net::code_from(&get(q), "s1").is_none(), "{why}");
    }
    assert!(net::code_from("POST /done?code=a&state=s1 HTTP/1.1\r\n\r\n", "s1").is_none());
    assert!(net::code_from("GET /other?code=a&state=s1 HTTP/1.1\r\n\r\n", "s1").is_none());
}

fn listened(identity: TrackIdentity) -> ListenSong {
    ListenSong {
        identity,
        artist: "Artist".into(),
        title: "Title".into(),
        album: None,
        duration_ms: Some(200_000),
    }
}

#[test]
fn a_song_from_the_pc_goes_without_any_id_and_services_with_their_public_one() {
    use banana_core::ids::{AddonTrackRef, CatalogId, LocalId};
    let pc = song_of(&listened(TrackIdentity::Local(LocalId::from_bytes(
        [1; 16],
    ))))
    .expect("song");
    assert_eq!((pc.source, pc.reference), (Source::Pc, None));
    let apple = song_of(&listened(TrackIdentity::Catalog(
        CatalogId::new("1440857781").expect("id"),
    )))
    .expect("song");
    assert_eq!(apple.reference.as_deref(), Some("1440857781"));
    let spotify = song_of(&listened(TrackIdentity::Addon(
        AddonTrackRef::new("spotify", "spotify:track:4uLU6hMCjMI75M1A2tKUQC").expect("id"),
    )))
    .expect("song");
    assert_eq!(
        (spotify.source, spotify.reference.as_deref()),
        (Source::Spotify, Some("4uLU6hMCjMI75M1A2tKUQC"))
    );
    assert!(
        song_of(&listened(TrackIdentity::Addon(
            AddonTrackRef::new("other", "x:1").expect("id")
        )))
        .is_none()
    );
    // A song uploaded to the listener's own Apple Music library may carry its file name as its title.
    assert!(
        song_of(&listened(TrackIdentity::LibraryUpload(
            banana_core::ids::LibraryId::new("i.abcDEF123").expect("id")
        )))
        .is_none()
    );
}

#[test]
fn a_cursor_reaches_the_query_only_as_plain_characters() {
    assert_eq!(query_text("c_12"), "c_12");
    assert_eq!(query_text("a&b=c d/"), "a%26b%3Dc%20d%2F");
}

fn signed_in() -> (Account, mpsc::Receiver<net::Job>) {
    let (tx, rx) = mpsc::channel();
    let mut account = Account::blank(Site::local("http://localhost:8080"), Some(tx), None);
    account.phase = Phase::SignedIn;
    account.token = Some(Zeroizing::new("key".to_owned()));
    account.saved.sync = true;
    account.sync_told = true;
    (account, rx)
}

fn router() -> Router {
    Router::new(banana_host::HostMode::Demo)
}

#[test]
fn an_idle_signed_in_account_lets_the_core_thread_sleep() {
    let (mut account, _jobs) = signed_in();
    let now = Instant::now();
    // Due, but nothing waits to go: these must not wake anything.
    account.next_plays = Some(now);
    account.next_likes_up = Some(now);
    account.next_state = Some(now + STATE_EVERY);
    account.next_likes_down = Some(now + LIKES_EVERY);
    assert_eq!(account.wake(now), Some(now + LIKES_EVERY));

    // With Sync off nothing is due, also no state call.
    account.saved.sync = false;
    account.next_likes_down = Some(now);
    assert_eq!(account.wake(now), None);

    // While a call is out, its answer wakes the thread.
    account.saved.sync = true;
    account.busy = Some(Kind::State);
    assert_eq!(account.wake(now), None);

    // A wait after a failure comes first.
    account.busy = None;
    account.next_try = Some(now + Duration::from_secs(60));
    assert_eq!(account.wake(now), Some(now + Duration::from_secs(60)));
}

#[test]
fn a_signed_out_account_wakes_only_to_cancel_a_key() {
    let (mut account, _jobs) = signed_in();
    let now = Instant::now();
    account.phase = Phase::SignedOut;
    account.token = None;
    account.next_state = Some(now);
    assert_eq!(account.wake(now), None);
    account.revoke = Some(Zeroizing::new("old".to_owned()));
    assert_eq!(account.wake(now), Some(now));
}

#[test]
fn step_with_nothing_waiting_starts_no_call_and_wake_agrees() {
    let (mut account, jobs) = signed_in();
    let mut router = router();
    let now = Instant::now();
    account.next_plays = Some(now);
    account.next_likes_up = Some(now);
    account.next_state = Some(now + STATE_EVERY);
    account.next_likes_down = Some(now + LIKES_EVERY);
    account.step(&mut router, now);
    assert!(jobs.try_recv().is_err());
    assert!(account.wake(now).is_some_and(|at| at > now));
}

fn sign_in_attempt(
    account: &mut Account,
    router: &mut Router,
    jobs: &mpsc::Receiver<net::Job>,
) -> (u32, Arc<AtomicBool>) {
    account.page(PageRequest::SignIn, router);
    match jobs.try_recv() {
        Ok(net::Job::SignIn { attempt, cancel }) => (attempt, cancel),
        other => panic!("no sign-in job: {other:?}"),
    }
}

#[test]
fn a_cancelled_sign_in_cannot_end_the_next_one() {
    let (mut account, jobs) = signed_in();
    let mut router = router();
    account.phase = Phase::SignedOut;
    account.token = None;
    let (first, first_cancel) = sign_in_attempt(&mut account, &mut router, &jobs);
    account.page(PageRequest::Cancel, &mut router);
    assert!(first_cancel.load(Ordering::SeqCst));
    assert_eq!(account.phase, Phase::SignedOut);

    let (second, second_cancel) = sign_in_attempt(&mut account, &mut router, &jobs);
    assert_ne!(first, second);
    assert!(
        !second_cancel.load(Ordering::SeqCst),
        "a new attempt starts with its own switch"
    );
    account.done(Done::SignInFailed { attempt: first }, &mut router);
    assert_eq!(
        account.phase,
        Phase::Waiting,
        "the first attempt's end is old news"
    );
    account.done(
        Done::Connect {
            attempt: first,
            url: "http://localhost:8080/connect?old".to_owned(),
        },
        &mut router,
    );
    assert_eq!(account.connect_url, None);
}

#[test]
fn a_key_that_arrives_after_a_cancel_is_cancelled_on_the_site() {
    let (mut account, jobs) = signed_in();
    let mut router = router();
    account.phase = Phase::SignedOut;
    account.token = None;
    let (first, _) = sign_in_attempt(&mut account, &mut router, &jobs);
    account.page(PageRequest::Cancel, &mut router);
    account.done(
        Done::SignedIn {
            attempt: first,
            token: Zeroizing::new("late".to_owned()),
            handle: "h".to_owned(),
            name: "n".to_owned(),
        },
        &mut router,
    );
    assert_eq!(account.phase, Phase::SignedOut);
    assert!(account.token.is_none());
    let waiting: Vec<&str> = account
        .revoke
        .iter()
        .chain(account.discard.iter())
        .map(|t| t.as_str())
        .collect();
    assert!(waiting.contains(&"late"), "{waiting:?}");
    assert!(
        account.wake(Instant::now()).is_some(),
        "the key to cancel wakes the thread"
    );
}

#[test]
fn a_site_song_is_read_in_the_shape_the_site_sends() {
    let apple = serde_json::json!({"id": "k3v9x2m1qa", "title": "A", "artist": "B", "album": "C", "lengthMs": 200000, "refs": {"apple": "1440857781"}});
    let song = site_song(&apple).expect("a song");
    assert_eq!(song.source, Source::Apple);
    assert_eq!(song.reference.as_deref(), Some("1440857781"));
    let plain = serde_json::json!({"id": "k3v9x2m1qb", "title": "A", "artist": "B", "album": null, "lengthMs": 200000});
    let song = site_song(&plain).expect("a song");
    assert_eq!(song.source, Source::Pc);
    assert_eq!(song.reference, None);
}

fn change(n: usize) -> serde_json::Value {
    serde_json::json!({"songId": format!("s{n:09}"), "liked": true, "at": "2026-12-24T10:00:00.000Z",
        "song": {"id": format!("s{n:09}"), "title": format!("Song {n}"), "artist": "Band", "lengthMs": 200000}})
}

#[test]
fn site_likes_wait_for_the_page_and_none_is_dropped() {
    let (mut account, _jobs) = signed_in();
    let now = Instant::now();
    let page: Vec<serde_json::Value> = (0..SITE_PAGE).map(change).collect();
    account.likes_down(
        &serde_json::json!({"changes": page, "cursor": "c_1", "more": true}),
        now,
    );
    assert_eq!(account.saved.incoming.len(), SITE_PAGE);
    assert_eq!(account.saved.cursor.as_deref(), Some("c_1"));
    // No room for another whole page: it isn't asked for, and one that comes anyway changes nothing.
    assert!(!account.room_for_site_page());
    let next: Vec<serde_json::Value> = (SITE_PAGE..SITE_PAGE * 2).map(change).collect();
    account.likes_down(
        &serde_json::json!({"changes": next, "cursor": "c_2", "more": false}),
        now,
    );
    assert_eq!(account.saved.incoming.len(), SITE_PAGE);
    assert_eq!(account.saved.cursor.as_deref(), Some("c_1"));
    // The status hands over a part at a time, and the page's answers free the room.
    let status: serde_json::Value = serde_json::from_str(&account.take_status().unwrap()).unwrap();
    assert_eq!(
        status["likesIn"].as_array().unwrap().len(),
        INCOMING_PER_STATUS
    );
    let mut router = router();
    let ids: Vec<String> = account.saved.incoming[..INCOMING_PER_STATUS]
        .iter()
        .map(|i| i.song_id.clone())
        .collect();
    account.page(PageRequest::Applied(ids), &mut router);
    assert_eq!(
        account.saved.incoming.len(),
        SITE_PAGE - INCOMING_PER_STATUS
    );
}

#[test]
fn an_unlike_on_the_site_of_a_song_banana_sent_carries_banana_s_key() {
    let (mut account, _jobs) = signed_in();
    account.saved.merged = true;
    account.saved.site_keys.insert(
        "s000000001".to_owned(),
        "soundcloud:https://soundcloud.com/band/song".to_owned(),
    );
    account.saved.book.local(
        "op".to_owned(),
        Song::new(
            "Song 1",
            "Band",
            None,
            Some(200_000),
            Source::Soundcloud,
            Some("https://soundcloud.com/band/song"),
        )
        .unwrap(),
        true,
        1,
    );
    let mut unlike = change(1);
    unlike["liked"] = serde_json::json!(false);
    account.likes_down(
        &serde_json::json!({"changes": [unlike], "cursor": "c_3", "more": false}),
        Instant::now(),
    );
    let incoming = account.saved.incoming.last().expect("handed to the page");
    assert_eq!(
        incoming.key.as_deref(),
        Some("soundcloud:https://soundcloud.com/band/song")
    );
}

#[test]
fn a_song_named_after_its_file_is_never_sent() {
    let memo = Path::new(r"C:\Music\Voice memo - Dr Lee results 2026-03-02.m4a");
    assert!(!has_own_title(
        memo,
        "Voice memo - Dr Lee results 2026-03-02"
    ));
    assert!(!has_own_title(Path::new("a.mp3"), "Unknown Title"));
    assert!(has_own_title(
        Path::new(r"C:\Music\03 long way home.flac"),
        "Long Way Home"
    ));

    // A like of a PC song goes only when the host could check its title; without the library's paths, never.
    let (mut account, _jobs) = signed_in();
    let like = |source: Source, local: Option<&str>| PageLike {
        title: "Voice memo".to_owned(),
        artist: "Me".to_owned(),
        album: String::new(),
        length_ms: Some(60_000),
        source,
        reference: (source == Source::Apple).then(|| "1440857781".to_owned()),
        liked: true,
        at: None,
        local: local.map(str::to_owned),
    };
    account.likes(
        vec![
            like(Source::Pc, None),
            like(Source::Pc, Some("l.0123456789abcdef0123456789abcdef")),
        ],
        Instant::now(),
    );
    assert_eq!(account.saved.outbox.waiting_likes(), 0);
    account.likes(vec![like(Source::Apple, None)], Instant::now());
    assert_eq!(account.saved.outbox.waiting_likes(), 1);
}

#[test]
fn many_pages_of_site_likes_take_a_breath() {
    let (mut account, _jobs) = signed_in();
    let now = Instant::now();
    for n in 0..PAGES_IN_A_ROW {
        account.likes_down(
            &serde_json::json!({"changes": [change(n.into())], "cursor": "c", "more": true}),
            now,
        );
        account.saved.incoming.clear();
    }
    assert_eq!(account.next_likes_down, Some(now + SEND_AFTER));
}

#[test]
fn with_sync_off_the_site_hears_nothing_at_all() {
    let (mut account, jobs) = signed_in();
    let mut router = router();
    let now = Instant::now();
    account.saved.sync = false;
    account.next_state = Some(now);
    account.next_likes_down = Some(now);
    assert_eq!(account.wake(now), None);
    account.step(&mut router, now);
    assert!(jobs.try_recv().is_err());
}

#[test]
fn a_slow_browser_connection_lets_a_cancel_through() {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    // Connects and never sends a byte.
    let _quiet = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    let (stream, _) = listener.accept().unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let later = Arc::clone(&cancel);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        later.store(true, Ordering::SeqCst);
    });
    let started = Instant::now();
    let code = net::answer_browser(
        stream,
        "state",
        &cancel,
        Instant::now() + Duration::from_secs(600),
    );
    assert!(code.is_none());
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );

    // Without a cancel, one connection has five seconds in all.
    let _quiet = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    let (stream, _) = listener.accept().unwrap();
    let started = Instant::now();
    let code = net::answer_browser(
        stream,
        "state",
        &AtomicBool::new(false),
        Instant::now() + Duration::from_secs(600),
    );
    assert!(code.is_none());
    assert!(
        started.elapsed() < Duration::from_secs(7),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn the_like_book_stays_small() {
    let mut book = LikeBook::default();
    for n in 0..banana_account::MAX_MARKS + 10 {
        let song = Song::new(&format!("Song {n}"), "Band", None, None, Source::Pc, None).unwrap();
        book.local(format!("op{n}"), song, true, n as u64);
    }
    assert_eq!(book.len(), banana_account::MAX_MARKS);
    let first = Song::new("Song 0", "Band", None, None, Source::Pc, None).unwrap();
    assert!(book.mark(&first).is_none(), "the oldest went");
}

#[test]
fn a_long_file_name_is_held_back_too() {
    let stem = "a".repeat(240);
    let path = std::path::PathBuf::from(format!(r"C:\Music\{stem}.mp3"));
    assert!(!has_own_title(&path, &stem));
    // The like's song is cut to 200 characters; the host compares the page's whole title, so the cut one doesn't pass.
    let cut = Song::new(&stem, "Me", None, None, Source::Pc, None).unwrap();
    assert_eq!(cut.title.chars().count(), banana_account::MAX_TEXT_CHARS);
    assert!(
        has_own_title(&path, &cut.title),
        "the cut title alone would pass"
    );
}

#[test]
fn each_discarded_key_is_the_one_that_was_sent() {
    let (mut account, jobs) = signed_in();
    let mut router = router();
    let now = Instant::now();
    account.discard.push(Zeroizing::new("second".to_owned()));
    account.step(&mut router, now);
    assert!(
        matches!(jobs.try_recv(), Ok(net::Job::Call { kind: Kind::Discard, ref token, .. }) if token.as_str() == "second")
    );
    // Another key comes while that call is out: the answer takes out the one it was for.
    account.discard.push(Zeroizing::new("third".to_owned()));
    account.done(
        Done::Answer {
            kind: Kind::Discard,
            status: 200,
            body: String::new(),
            etag: None,
        },
        &mut router,
    );
    let left: Vec<&str> = account.discard.iter().map(|t| t.as_str()).collect();
    assert_eq!(left, ["third"]);
}

#[test]
fn account_calls_go_through_the_proxy_they_are_given() {
    // A stand-in proxy on this PC: it only reads what Banana asks it, and answers nothing.
    let proxy = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = proxy.local_addr().unwrap().port();
    let site = Site {
        base: "https://banana.invalid".to_owned(),
        local: false,
    };
    let caller = std::thread::spawn(move || {
        let agent = net::agent_with(
            &site,
            Duration::from_secs(3),
            Some(ureq::Proxy::new(&format!("http://127.0.0.1:{port}")).unwrap()),
        );
        net::call(
            &agent,
            &site,
            "GET",
            "/api/v1/device/state",
            None,
            Some("key"),
            None,
        )
        .0
    });
    let (mut stream, _) = proxy.accept().unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    // The request may come in pieces: read until its first line has ended.
    let mut got = Vec::new();
    let mut chunk = [0; 256];
    while !got.windows(2).any(|w| w == b"\r\n") && got.len() < 4096 {
        let n = std::io::Read::read(&mut stream, &mut chunk).unwrap();
        if n == 0 {
            break;
        }
        got.extend_from_slice(&chunk[..n]);
    }
    let line = String::from_utf8_lossy(&got).to_string();
    assert!(line.starts_with("CONNECT banana.invalid:443"), "{line}");
    assert!(
        !line.contains("key"),
        "the key never goes to the proxy in the clear: {line}"
    );
    drop(stream);
    assert_eq!(caller.join().unwrap(), 0);
}
