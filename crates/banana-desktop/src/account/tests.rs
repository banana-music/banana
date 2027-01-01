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
        page_request(&frame(r#"{"do":"keep"}"#)),
        Some(PageRequest::Keep)
    );
    assert_eq!(
        page_request(&frame(r#"{"do":"old","on":false}"#)),
        Some(PageRequest::Old(false, Vec::new()))
    );
    let like = r#"{"title":"A","artist":"B","source":"pc","liked":true,"at":5}"#;
    assert!(
        matches!(page_request(&frame(&format!(r#"{{"do":"likes","changes":[{like}]}}"#))), Some(PageRequest::Likes(l)) if l.len() == 1)
    );
    assert!(
        matches!(page_request(&frame(&format!(r#"{{"do":"oldPart","changes":[{like}]}}"#))), Some(PageRequest::OldPart(l)) if l.len() == 1)
    );
    for bad in [
        r#"{"do":"signIn","on":true}"#,
        r#"{"do":"keep","on":true}"#,
        r#"{"do":"keep","handle":"ana"}"#,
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

/// `account.js` alone does nothing: the page knows of accounts only because the script ends with this call.
#[test]
fn the_page_script_ends_with_its_call_for_this_system() {
    let script = page_script();
    let origin = banana_ipc::UI_ORIGIN;
    assert!(
        script.ends_with(&format!("}})(\"{origin}\");\n")),
        "{script}"
    );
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

const DEVICE_REVOKED: &str = r#"{"error":"deviceRevoked"}"#;
const REVOKED: &str = r#"{"revoked":true}"#;
const REVOKED_HTTP: &str = "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: 16\r\n\r\n{\"revoked\":true}";

fn key(text: &str) -> Zeroizing<String> {
    Zeroizing::new(text.to_owned())
}

/// The key in the next call, when that call cancels one.
fn key_to_cancel(jobs: &mpsc::Receiver<net::Job>) -> Option<String> {
    match jobs.try_recv() {
        Ok(net::Job::Call {
            kind: Kind::Revoke,
            token,
            ..
        }) => Some(token.to_string()),
        _ => None,
    }
}

fn router() -> Router {
    Router::new(banana_host::HostMode::Demo)
}

#[test]
fn unit_tests_have_no_site_so_the_saved_key_stays_unread() {
    assert_eq!(Site::from_build(), None);
}

#[test]
fn the_build_selects_the_expected_key_names() {
    // Exercise the feature switch without opening a key or changing the test process environment.
    let suffix = credential_suffix(false);
    #[cfg(not(feature = "cdp-test"))]
    assert_eq!(suffix, "");
    #[cfg(feature = "cdp-test")]
    assert_eq!(
        suffix,
        suffix_for(false, true, std::env::var_os("BANANA_DATA_DIR").as_deref())
    );
    assert_eq!(credential_suffix(true), ".Test.unit");
}

#[test]
fn only_a_normal_build_uses_bananas_own_key_names() {
    let dir = Some(std::ffi::OsStr::new(r"C:\test\Banana"));
    // The released app keeps these names, or its next update signs everybody out.
    assert_eq!(KEY_TARGET, "Banana.Account.v1");
    assert_eq!(REVOKE_TARGET, "Banana.Account.Revoke.v1");
    assert_eq!(suffix_for(false, false, None), "");
    assert_eq!(suffix_for(false, false, dir), "");

    assert_eq!(suffix_for(false, true, None), ".Test");
    assert_eq!(suffix_for(false, true, dir), ".Test.c3cde3bd");
    for cdp_test in [false, true] {
        assert_eq!(suffix_for(true, cdp_test, None), ".Test.unit");
        assert_eq!(suffix_for(true, cdp_test, dir), ".Test.unit");
    }
    let (account, _jobs) = signed_in();
    assert_eq!(account.key_target, "Banana.Account.v1.Test.unit");
    assert_eq!(account.leaving.target, "Banana.Account.Revoke.v1.Test.unit");
    assert_eq!(
        account.signed_out_target,
        "Banana.Account.SignedOut.v1.Test.unit"
    );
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
    account.leaving.add(key("old"));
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
    assert_eq!(account.leaving.all(), [key("late")]);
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
fn likes_from_the_site_reach_the_page_newest_first_after_the_unlikes() {
    let (mut account, _jobs) = signed_in();
    account.saved.merged = true;
    let at = |n: usize, day: u32, liked: bool| {
        let mut value = change(n);
        value["at"] = serde_json::json!(format!("2026-12-{day:02}T10:00:00.000Z"));
        value["liked"] = serde_json::json!(liked);
        value
    };
    let mut handed = |changes: Vec<serde_json::Value>| {
        account.likes_down(
            &serde_json::json!({"changes": changes, "cursor": "c", "more": false}),
            Instant::now(),
        );
        let status: serde_json::Value =
            serde_json::from_str(&account.take_status().unwrap()).unwrap();
        status["likesIn"]
            .as_array()
            .unwrap()
            .iter()
            .map(|like| {
                (
                    like["songId"].as_str().unwrap().to_owned(),
                    like["at"].as_u64(),
                )
            })
            .collect::<Vec<_>>()
    };
    handed(vec![at(1, 2, true), at(2, 20, true)]);
    // A later page can hold older and newer ones, and an unlike that makes room.
    let got = handed(vec![at(3, 9, true), at(4, 1, false)]);
    let ids: Vec<&str> = got.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(
        ids,
        ["s000000004", "s000000002", "s000000003", "s000000001"]
    );
    assert_eq!(got[1].1, parse_iso_ms("2026-12-20T10:00:00.000Z"));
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

/// `name` in a music folder, as this system writes a path.
fn in_music(name: &str) -> PathBuf {
    let folder = if cfg!(windows) {
        r"C:\Music\"
    } else {
        "/Users/ana/Music/"
    };
    PathBuf::from(format!("{folder}{name}"))
}

#[test]
fn a_song_named_after_its_file_is_never_sent() {
    let memo = &in_music("Voice memo - Dr Lee results 2026-03-02.m4a");
    assert!(!has_own_title(
        memo,
        "Voice memo - Dr Lee results 2026-03-02"
    ));
    assert!(!has_own_title(Path::new("a.mp3"), "Unknown Title"));
    assert!(has_own_title(
        &in_music("03 long way home.flac"),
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
    let path = in_music(&format!("{stem}.mp3"));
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
fn only_the_sites_revoke_receipt_ends_the_wait() {
    let site = Site::local("http://localhost:8080").unwrap();
    assert_eq!(
        net::agent(&site, Duration::from_secs(1))
            .config()
            .max_redirects(),
        0
    );
    assert!(net::key_is_over(200, REVOKED));
    assert!(net::key_is_over(200, r#"{ "revoked": true }"#));
    assert!(net::key_is_over(200, r#"{"revoked":true,"error":1}"#));
    for status in [0, 201, 204, 302, 307, 401, 500] {
        assert!(!net::key_is_over(status, REVOKED));
    }
    for body in [
        "",
        "<html>Sign in</html>",
        "{}",
        "[true]",
        r#"{"revoked":false}"#,
        r#"{"revoked":"true"}"#,
        r#"{"revoked":false,"revoked":true}"#,
        r#"{"revoked":true,"revoked":true}"#,
        r#"{"revoked":true}!"#,
    ] {
        assert!(!net::key_is_over(200, body), "{body}");
    }
}

fn sign_out_pending(account: &mut Account) -> bool {
    let status: serde_json::Value = serde_json::from_str(&account.take_status().unwrap()).unwrap();
    status["signOutPending"].as_bool().unwrap()
}

#[test]
fn a_filters_401_keeps_the_key_and_both_batches_for_the_next_try() {
    for body in [
        "<html>Sign in</html>",
        "",
        r#"{"error":"unauthorized"}"#,
        r#"{"error":"signedOut"}"#,
        r#"{"error":true}"#,
        r#"["deviceRevoked"]"#,
        r#"{"error":"other","error":"deviceRevoked"}"#,
        r#"{"error":"deviceExpired"}!"#,
    ] {
        let (mut account, jobs) = signed_in();
        let mut router = router();
        let now = Instant::now();
        account.saved.outbox.push_play(waiting_play("sent"));
        account.likes(vec![page_like(1)], now);
        account.next_plays = Some(now);
        account.step(&mut router, now);
        assert!(matches!(call_of(&jobs), Some((Kind::Plays, ..))));
        answer(&mut account, &mut router, Kind::Plays, 401, body);
        assert!(account.signed_in(), "{body}");
        assert!(account.leaving.is_empty());
        assert_eq!(account.problem, Some(Problem::Offline));
        let retry = account.next_try.unwrap();
        assert!(retry >= now + BACKOFF[0]);
        account.step(&mut router, now);
        assert!(jobs.try_recv().is_err());
        account.step(&mut router, retry);
        assert!(matches!(call_of(&jobs), Some((Kind::Plays, ..))));
        let saved: Saved =
            serde_json::from_str(&serde_json::to_string(&account.saved).unwrap()).unwrap();
        assert_eq!(saved.outbox.waiting_plays(), 1);
        assert_eq!(saved.outbox.waiting_likes(), 1);
    }
}

#[test]
fn only_a_device_error_signs_out_from_friends_and_mash() {
    for (kind, reason) in [
        (Kind::FriendsNow, r#"{"error":"deviceExpired","extra":1}"#),
        (Kind::FriendBlock, DEVICE_REVOKED),
        (Kind::MashOpen, r#"{"error":"accountDeleted"}"#),
    ] {
        let (mut account, _jobs) = signed_in();
        let mut router = router();
        account.saved.outbox.push_play(waiting_play("sent"));
        account.likes(vec![page_like(1)], Instant::now());
        answer(&mut account, &mut router, kind, 401, "{}");
        assert!(account.signed_in());
        assert_eq!(account.saved.outbox.waiting_plays(), 1);
        assert_eq!(account.saved.outbox.waiting_likes(), 1);
        answer(&mut account, &mut router, kind, 401, reason);
        assert_eq!(account.problem, Some(Problem::SignedOutOnSite));
        assert_eq!(account.saved.outbox.waiting_plays(), 0);
        assert_eq!(account.saved.outbox.waiting_likes(), 0);
    }
}

#[test]
fn a_rejected_key_signs_out_but_only_the_receipt_cancels_the_key() {
    for confirmed in [true, false] {
        let (mut account, jobs) = signed_in();
        let mut router = router();
        answer(&mut account, &mut router, Kind::State, 401, DEVICE_REVOKED);
        assert_eq!(account.phase, Phase::SignedOut);
        assert_eq!(account.problem, Some(Problem::SignedOutOnSite));
        assert!(!sign_out_pending(&mut account));
        account.step(&mut router, Instant::now());
        assert_eq!(key_to_cancel(&jobs).as_deref(), Some("key"));
        if confirmed {
            account.leaving.cancelled("key");
            answer(&mut account, &mut router, Kind::Revoke, 200, REVOKED);
            assert_eq!(account.problem, Some(Problem::SignedOutOnSite));
            assert!(!account.sign_out_pending);
            assert!(account.next_try.is_none());
        } else {
            answer(&mut account, &mut router, Kind::Revoke, 401, "");
            assert!(account.leaving.waits("key"));
            assert!(account.next_try.is_some());
            assert_eq!(account.problem, Some(Problem::Offline));
            assert!(sign_out_pending(&mut account));
        }
    }
}

#[test]
fn settings_warns_after_a_failed_sign_out_until_the_last_key_is_cancelled() {
    let (mut account, _jobs) = signed_in();
    let mut router = router();
    account.page(PageRequest::SignOut, &mut router);
    assert!(!sign_out_pending(&mut account));
    answer(
        &mut account,
        &mut router,
        Kind::Revoke,
        200,
        "<html>Sign in</html>",
    );
    assert!(account.next_try.is_some());
    assert!(sign_out_pending(&mut account));
    account.leaving.add(key("second"));
    account.leaving.cancelled("key");
    answer(&mut account, &mut router, Kind::Revoke, 200, REVOKED);
    assert!(account.next_try.is_none());
    assert!(account.sign_out_pending);
    account.leaving.cancelled("second");
    answer(&mut account, &mut router, Kind::Revoke, 200, REVOKED);
    assert!(!sign_out_pending(&mut account));
}

#[test]
fn keys_to_cancel_go_one_after_the_other_the_oldest_first() {
    let (mut account, jobs) = signed_in();
    let mut router = router();
    let now = Instant::now();
    account.leaving.add(key("first"));
    account.step(&mut router, now);
    assert_eq!(key_to_cancel(&jobs).as_deref(), Some("first"));
    // Another key comes while that call is out: the answer takes out the one it was for.
    account.leaving.add(key("second"));
    account.leaving.cancelled("first");
    answer(&mut account, &mut router, Kind::Revoke, 200, REVOKED);
    assert_eq!(account.leaving.all(), [key("second")]);
    account.step(&mut router, now);
    assert_eq!(key_to_cancel(&jobs).as_deref(), Some("second"));
}

#[test]
fn every_key_that_waits_is_there_after_a_restart() {
    let both = [key("first"), key("second")];
    let saved = leaving::text_of(&both);
    assert_eq!(leaving::keys_in(saved.as_bytes()), both);
    assert_eq!(saved.as_str(), "first\nsecond");
    // Up to 0.2.4 the text was one key and nothing else.
    assert_eq!(leaving::keys_in(b"first"), [key("first")]);
    for bad in ["", "\n", "a key", "clé", &"x".repeat(513)] {
        assert!(leaving::keys_in(bad.as_bytes()).is_empty(), "{bad}");
    }
}

#[test]
fn a_sign_out_and_the_next_sign_in_do_not_wait_out_an_earlier_failure() {
    let (mut account, jobs) = signed_in();
    // A successful sign-in on Mac needs a writable place for the new key.
    #[cfg(target_os = "macos")]
    let folder = on_a_mac::Folder::new();
    #[cfg(target_os = "macos")]
    {
        account.vault = folder.vault();
    }
    let mut router = router();
    // The site was away for a while: the next try is an hour off.
    let hour = |account: &mut Account| {
        account.failures = BACKOFF.len();
        account.failed(Instant::now());
    };
    hour(&mut account);
    let old = account.token.clone().unwrap();
    account.page(PageRequest::SignOut, &mut router);
    account.step(&mut router, Instant::now());
    assert_eq!(key_to_cancel(&jobs).as_deref(), Some(old.as_str()));

    // The site is still away. Then it's back, and somebody else signs in.
    answer(&mut account, &mut router, Kind::Revoke, 0, "");
    hour(&mut account);
    account.step(&mut router, Instant::now());
    assert!(jobs.try_recv().is_err(), "it waits");
    let (attempt, _) = sign_in_attempt(&mut account, &mut router, &jobs);
    account.done(
        Done::SignedIn {
            attempt,
            token: key("new"),
            handle: "mila".to_owned(),
            name: "Mila".to_owned(),
        },
        &mut router,
    );
    account.step(&mut router, Instant::now());
    assert_eq!(key_to_cancel(&jobs).as_deref(), Some(old.as_str()));
    account.leaving.cancelled(&old);
    answer(&mut account, &mut router, Kind::Revoke, 200, REVOKED);
    account.step(&mut router, Instant::now());
    assert_eq!(call_of(&jobs).map(|call| call.0), Some(Kind::SetSync));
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

#[test]
fn friends_frames_carry_only_a_checked_handle_or_request_id() {
    assert_eq!(
        page_request(&frame(r#"{"do":"friends","on":true}"#)),
        Some(PageRequest::Friends(true))
    );
    assert_eq!(
        page_request(&frame(r#"{"do":"friendAdd","handle":" @Ana "}"#)),
        Some(PageRequest::FriendAdd(" @Ana ".into()))
    );
    assert_eq!(
        page_request(&frame(r#"{"do":"friendRemove","handle":"test-ab12"}"#)),
        Some(PageRequest::FriendRemove("test-ab12".into()))
    );
    assert_eq!(
        page_request(&frame(r#"{"do":"friendBlock","handle":"test-ab12"}"#)),
        Some(PageRequest::FriendBlock("test-ab12".into()))
    );
    assert_eq!(
        page_request(&frame(r#"{"do":"friendHide","id":"fr_1"}"#)),
        Some(PageRequest::FriendHide("fr_1".into()))
    );
    assert_eq!(
        page_request(&frame(r#"{"do":"open"}"#)),
        Some(PageRequest::Open(None))
    );
    assert_eq!(
        page_request(&frame(r#"{"do":"open","handle":"ana"}"#)),
        Some(PageRequest::Open(Some("ana".into())))
    );
    for bad in [
        r#"{"do":"friends"}"#,
        r#"{"do":"friendRemove","handle":"../me"}"#,
        r#"{"do":"friendRemove","handle":"Ana"}"#,
        r#"{"do":"friendBlock"}"#,
        r#"{"do":"friendBlock","handle":"link/abc"}"#,
        r#"{"do":"friendBlock","handle":"ana","on":true}"#,
        r#"{"do":"friendHide","id":"a/b"}"#,
        r#"{"do":"open","handle":"https://x.example"}"#,
        r#"{"do":"open","id":"x"}"#,
        r#"{"do":"signIn","handle":"ana"}"#,
        r#"{"do":"tz","minutes":5,"handle":"ana"}"#,
    ] {
        assert_eq!(page_request(&frame(bad)), None, "{bad}");
    }
    let long = "a".repeat(65);
    assert_eq!(
        page_request(&frame(&format!(
            r#"{{"do":"friendAdd","handle":"{long}"}}"#
        ))),
        None
    );
    assert_eq!(friends::handle(" @Ana_1 ").as_deref(), Some("ana_1"));
    for bad in ["a", "ana smith", "ana/x", "ána", &"a".repeat(21)] {
        assert_eq!(friends::handle(bad), None, "{bad}");
    }
}

#[test]
fn what_the_site_says_of_friends_is_checked_before_the_page_sees_it() {
    let value = serde_json::json!({"friends": [
        {"handle": "ana", "name": "Ana\u{202e}\u{0007} Lima", "picture": "https://evil.example/p.png",
         "song": {"id": "k3v9x2m1qa", "title": "Song", "artist": "Band"}},
        {"handle": "bo", "name": "", "song": {"id": "NOT/AN/ID", "title": "Other", "artist": "X"}},
        {"handle": "../x", "name": "Bad", "song": {"title": "T", "artist": "A"}},
        {"handle": "cy", "name": "Cy", "song": {"title": "", "artist": "A"}},
        {"handle": "di", "name": "Di"},
    ]});
    let list = friends::parse_now(&value);
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].song.id.as_deref(), Some("k3v9x2m1qa"));
    assert!(!list[0].name.chars().any(char::is_control));
    assert_eq!(
        list[1].name, "bo",
        "a friend without a name shows the handle"
    );
    assert_eq!(list[1].song.id, None, "an id that isn't one is dropped");
    let json = serde_json::to_string(&list).unwrap();
    assert!(
        !json.contains("evil.example"),
        "no picture address reaches the page"
    );

    let many: Vec<serde_json::Value> = (0..300)
        .map(|n| serde_json::json!({"handle": format!("f{n}"), "name": "F", "song": {"title": "T", "artist": "A"}}))
        .collect();
    assert_eq!(
        friends::parse_now(&serde_json::json!({ "friends": many })).len(),
        friends::MAX_FRIENDS
    );
    let requests = friends::parse_requests(&serde_json::json!({"incoming": [
        {"id": "fr_1", "handle": "ana", "name": "Ana"},
        {"id": "x y", "handle": "bo", "name": "Bo"},
    ]}));
    assert_eq!(requests.len(), 1);
}

fn answer(account: &mut Account, router: &mut Router, kind: Kind, status: u16, body: &str) {
    account.done(
        Done::Answer {
            kind,
            status,
            body: body.to_owned(),
            etag: None,
        },
        router,
    );
}

fn playing(account: &mut Account, heard: u64) {
    let song = Song::new(
        "Title",
        "Artist",
        Some("Album"),
        Some(200_000),
        Source::Pc,
        None,
    )
    .unwrap();
    account.following = Some(Following {
        listen_play: 1,
        play: Play::new("p".into(), song.clone(), 1_000, 0),
        heard,
        song,
        playing: true,
    });
}

fn call_of(
    jobs: &mpsc::Receiver<net::Job>,
) -> Option<(Kind, &'static str, String, Option<String>)> {
    match jobs.try_recv().ok()? {
        net::Job::Call {
            kind,
            method,
            path,
            body,
            ..
        } => Some((kind, method, path, body)),
        net::Job::SignIn { .. } | net::Job::Last { .. } => None,
    }
}

#[test]
fn the_song_playing_now_goes_only_when_the_site_allows_it_and_after_ten_seconds() {
    let (mut account, jobs) = signed_in();
    let mut router = router();
    let now = Instant::now();
    playing(&mut account, 20_000);
    // The site's setting isn't known yet: nothing goes.
    account.step(&mut router, now);
    assert!(call_of(&jobs).is_none());

    account.share_now = true;
    playing(&mut account, 9_000);
    account.step(&mut router, now);
    assert!(call_of(&jobs).is_none(), "a quick skip sends nothing");

    playing(&mut account, 10_000);
    assert_eq!(account.wake(now), Some(now));
    account.step(&mut router, now);
    let (kind, method, path, body) = call_of(&jobs).expect("a call");
    assert_eq!(
        (kind, method, path.as_str()),
        (Kind::NowPut, "PUT", "/api/v1/me/now")
    );
    let body: serde_json::Value = serde_json::from_str(&body.unwrap()).unwrap();
    assert_eq!(body["song"]["title"], "Title");
    assert_eq!(
        body.get("startedAt"),
        None,
        "the site doesn't use it, so it isn't sent"
    );
    assert_eq!(body["song"].get("ref"), None);
    answer(
        &mut account,
        &mut router,
        Kind::NowPut,
        200,
        r#"{"ok":true}"#,
    );

    // Renewed after a minute, not before.
    account.step(&mut router, now + Duration::from_secs(30));
    assert!(call_of(&jobs).is_none());
    assert_eq!(account.wake(now), Some(now + NOW_EVERY));
    account.step(&mut router, now + NOW_EVERY);
    assert_eq!(call_of(&jobs).map(|c| c.0), Some(Kind::NowPut));
    answer(&mut account, &mut router, Kind::NowPut, 200, "{}");

    // A pause clears it at once.
    account.following.as_mut().unwrap().playing = false;
    assert_eq!(account.wake(now), Some(now));
    account.step(&mut router, now + NOW_EVERY);
    let (kind, method, ..) = call_of(&jobs).expect("a call");
    assert_eq!((kind, method), (Kind::NowClear, "DELETE"));
    answer(&mut account, &mut router, Kind::NowClear, 200, "{}");
    account.step(&mut router, now + NOW_EVERY);
    assert!(call_of(&jobs).is_none(), "cleared once");
}

#[test]
fn sync_off_or_no_one_clears_the_song_and_a_refusal_waits_for_the_state() {
    let (mut account, jobs) = signed_in();
    let mut router = router();
    let now = Instant::now();
    account.share_now = true;
    playing(&mut account, 15_000);
    account.step(&mut router, now);
    assert_eq!(call_of(&jobs).map(|c| c.0), Some(Kind::NowPut));
    answer(&mut account, &mut router, Kind::NowPut, 200, "{}");

    // Sync off: the song is cleared before the site hears of the switch, and nothing else goes.
    account.page(PageRequest::Sync(false), &mut router);
    account.step(&mut router, now);
    assert_eq!(call_of(&jobs).map(|c| c.0), Some(Kind::NowClear));
    answer(&mut account, &mut router, Kind::NowClear, 200, "{}");
    account.step(&mut router, now);
    assert_eq!(call_of(&jobs).map(|c| c.0), Some(Kind::SetSync));
    answer(
        &mut account,
        &mut router,
        Kind::SetSync,
        200,
        r#"{"sync":"off","listeningNow":"friends"}"#,
    );
    playing(&mut account, 15_000);
    account.step(&mut router, now);
    assert!(call_of(&jobs).is_none());

    // Sync on again, but the site says "No one".
    account.page(PageRequest::Sync(true), &mut router);
    account.step(&mut router, now);
    assert_eq!(call_of(&jobs).map(|c| c.0), Some(Kind::SetSync));
    answer(
        &mut account,
        &mut router,
        Kind::SetSync,
        200,
        r#"{"sync":"on","listeningNow":"no-one","historyPaused":false}"#,
    );
    playing(&mut account, 15_000);
    account.step(&mut router, now);
    assert!(call_of(&jobs).is_none());

    // Allowed, then refused by the site: nothing more until the next state answer.
    account.share_now = true;
    account.step(&mut router, now);
    assert_eq!(call_of(&jobs).map(|c| c.0), Some(Kind::NowPut));
    answer(
        &mut account,
        &mut router,
        Kind::NowPut,
        409,
        r#"{"error":"conflict","reason":"notShared"}"#,
    );
    assert!(account.failures == 0, "a refusal is not a failure");
    account.step(&mut router, now + NOW_EVERY);
    assert!(call_of(&jobs).is_none());
    answer(
        &mut account,
        &mut router,
        Kind::State,
        200,
        r#"{"sync":"on","listeningNow":"everyone","historyPaused":false}"#,
    );
    account.step(&mut router, now + NOW_EVERY);
    assert_eq!(call_of(&jobs).map(|c| c.0), Some(Kind::NowPut));
}

#[test]
fn the_friends_list_is_read_only_while_it_shows_and_at_most_every_30_seconds() {
    let (mut account, jobs) = signed_in();
    let mut router = router();
    let now = Instant::now();
    account.next_state = Some(now + STATE_EVERY);
    account.step(&mut router, now);
    assert!(call_of(&jobs).is_none(), "closed: no list");

    account.friends.set_open(true, now);
    account.step(&mut router, now);
    let (kind, method, path, _) = call_of(&jobs).expect("a call");
    assert_eq!(
        (kind, method, path.as_str()),
        (Kind::FriendsNow, "GET", "/api/v1/me/friends/now")
    );
    account.done(
        Done::Answer {
            kind: Kind::FriendsNow,
            status: 200,
            body: r#"{"friends":[{"handle":"ana","name":"Ana","song":{"id":null,"title":"T","artist":"A"}}]}"#.into(),
            etag: Some("\"v1\"".into()),
        },
        &mut router,
    );
    assert_eq!(account.friends.list.len(), 1);
    // Requests and the friends count follow, one call at a time.
    account.step(&mut router, now);
    assert_eq!(call_of(&jobs).map(|c| c.0), Some(Kind::FriendRequests));
    answer(
        &mut account,
        &mut router,
        Kind::FriendRequests,
        200,
        r#"{"incoming":[{"id":"fr_1","handle":"bo","name":"Bo"}],"outgoing":[]}"#,
    );
    account.step(&mut router, now);
    assert_eq!(call_of(&jobs).map(|c| c.0), Some(Kind::FriendsAll));
    answer(
        &mut account,
        &mut router,
        Kind::FriendsAll,
        200,
        r#"{"friends":[{"handle":"ana","name":"Ana"}]}"#,
    );

    // Closed and opened again at once: the list isn't asked for again within 30 seconds.
    account.friends.set_open(false, now);
    account.friends.set_open(true, now + Duration::from_secs(5));
    account.step(&mut router, now + Duration::from_secs(5));
    assert!(call_of(&jobs).is_none());
    account.step(&mut router, now + friends::LIST_EVERY);
    match jobs.try_recv() {
        Ok(net::Job::Call {
            kind: Kind::FriendsNow,
            etag,
            ..
        }) => {
            assert_eq!(etag.as_deref(), Some("\"v1\""));
        }
        other => panic!("{other:?}"),
    }
    // Unchanged: the list stays.
    answer(&mut account, &mut router, Kind::FriendsNow, 304, "");
    assert_eq!(account.friends.list.len(), 1);

    // "Not now" hides the request in the app; with Sync off the page gets no friends at all.
    account.page(PageRequest::FriendHide("fr_1".into()), &mut router);
    let status: serde_json::Value = serde_json::from_str(&account.take_status().unwrap()).unwrap();
    assert_eq!(
        status["friends"]["incoming"].as_array().map(Vec::len),
        Some(0)
    );
    assert_eq!(status["friends"]["count"], 1);
    account.saved.sync = false;
    let status: serde_json::Value = serde_json::from_str(&account.take_status().unwrap()).unwrap();
    assert!(status.get("friends").is_none());
}

#[test]
fn a_friend_request_goes_once_and_the_answer_is_told_without_saying_who_exists() {
    let (mut account, jobs) = signed_in();
    let mut router = router();
    let now = Instant::now();
    account.next_state = Some(now + STATE_EVERY);
    account.page(PageRequest::FriendAdd("not a name".into()), &mut router);
    assert_eq!(
        account.friends.note.as_ref().map(|n| n.1),
        Some(Note::NoOne)
    );
    account.step(&mut router, now);
    assert!(call_of(&jobs).is_none());

    account.page(PageRequest::FriendAdd("@Ana".into()), &mut router);
    account.step(&mut router, now);
    let (kind, method, path, body) = call_of(&jobs).expect("a call");
    assert_eq!(
        (kind, method, path.as_str()),
        (Kind::FriendAdd, "POST", "/api/v1/me/friends/requests")
    );
    assert_eq!(body.as_deref(), Some(r#"{"handle":"ana"}"#));
    answer(
        &mut account,
        &mut router,
        Kind::FriendAdd,
        200,
        r#"{"sent":true}"#,
    );
    assert_eq!(account.friends.note.as_ref().map(|n| n.1), Some(Note::Sent));
    assert!(account.friends.ops.is_empty());

    account.page(PageRequest::FriendAdd("bo".into()), &mut router);
    account.step(&mut router, now);
    assert_eq!(call_of(&jobs).map(|c| c.0), Some(Kind::FriendAdd));
    answer(
        &mut account,
        &mut router,
        Kind::FriendAdd,
        429,
        r#"{"error":"slowDown","reason":"newAccount"}"#,
    );
    assert_eq!(
        account.friends.note.as_ref().map(|n| n.1),
        Some(Note::SlowDown)
    );
    assert_eq!(account.failures, 0);

    account.friends.list = friends::parse_now(&serde_json::json!({"friends": [
        {"handle": "ana", "name": "Ana", "song": {"title": "T", "artist": "A"}}]}));
    account.page(PageRequest::FriendRemove("ana".into()), &mut router);
    account.step(&mut router, now);
    let (kind, method, path, _) = call_of(&jobs).expect("a call");
    assert_eq!(
        (kind, method, path.as_str()),
        (Kind::FriendRemove, "DELETE", "/api/v1/me/friends/ana")
    );
    answer(
        &mut account,
        &mut router,
        Kind::FriendRemove,
        200,
        r#"{"ok":true}"#,
    );
    assert!(account.friends.list.is_empty());
}

#[test]
fn a_blocked_friend_leaves_the_list_and_a_no_signs_nobody_out() {
    let (mut account, jobs) = signed_in();
    let mut router = router();
    let now = Instant::now();
    account.next_state = Some(now + STATE_EVERY);
    account.friends.take_all(&serde_json::json!({"friends": [
        {"handle": "ana", "name": "Ana"}, {"handle": "bo", "name": "Bo"}]}));

    // A site that doesn't let the app block yet answers 401. The friend stays, and so does the sign-in.
    const BOTH: &str =
        r#"{"friends": [{"handle": "ana", "name": "Ana"}, {"handle": "bo", "name": "Bo"}]}"#;
    // The friends are read first, then the block goes.
    account.page(PageRequest::FriendBlock("ana".into()), &mut router);
    account.step(&mut router, now);
    assert_eq!(call_of(&jobs).map(|c| c.0), Some(Kind::FriendsAll));
    answer(&mut account, &mut router, Kind::FriendsAll, 200, BOTH);
    account.step(&mut router, now);
    let (kind, method, path, body) = call_of(&jobs).expect("a call");
    assert_eq!(
        (kind, method, path.as_str(), body),
        (Kind::FriendBlock, "PUT", "/api/v1/me/blocks/ana", None)
    );
    answer(&mut account, &mut router, Kind::FriendBlock, 401, "{}");
    assert!(account.signed_in());
    assert_eq!(account.friends.all.len(), 2);
    assert_eq!(
        account.friends.note.as_ref().map(|n| n.1),
        Some(Note::Failed)
    );
    // The state call says whether the key still counts.
    account.step(&mut router, Instant::now());
    assert_eq!(call_of(&jobs).map(|c| c.0), Some(Kind::State));
    answer(&mut account, &mut router, Kind::State, 200, "{}");

    account.page(PageRequest::FriendBlock("ana".into()), &mut router);
    account.step(&mut router, now);
    assert_eq!(call_of(&jobs).map(|c| c.0), Some(Kind::FriendsAll));
    answer(&mut account, &mut router, Kind::FriendsAll, 200, BOTH);
    account.step(&mut router, now);
    assert_eq!(call_of(&jobs).map(|c| c.0), Some(Kind::FriendBlock));
    answer(
        &mut account,
        &mut router,
        Kind::FriendBlock,
        200,
        r#"{"ok":true}"#,
    );
    let left: Vec<&str> = account
        .friends
        .all
        .iter()
        .map(|f| f.handle.as_str())
        .collect();
    assert_eq!(left, ["bo"]);
    assert_eq!(account.friends.count, Some(1));
    assert_eq!(
        account.friends.note.as_ref().map(|n| (n.1, n.2.as_deref())),
        Some((Note::Blocked, Some("Ana")))
    );

    // Nothing goes with Sync off.
    account.saved.sync = false;
    account.page(PageRequest::FriendBlock("bo".into()), &mut router);
    assert!(account.friends.ops.is_empty());
}

#[test]
fn a_friend_renamed_since_the_last_read_is_not_called_blocked() {
    let (mut account, jobs) = signed_in();
    let mut router = router();
    let now = Instant::now();
    account.next_state = Some(now + STATE_EVERY);
    account
        .friends
        .take_all(&serde_json::json!({"friends": [{"handle": "ana", "name": "Ana"}]}));
    let note = |account: &Account| account.friends.note.clone().map(|n| (n.1, n.2));

    account.page(PageRequest::FriendBlock("ana".into()), &mut router);
    account.step(&mut router, now);
    assert_eq!(call_of(&jobs).map(|c| c.0), Some(Kind::FriendsAll));
    answer(
        &mut account,
        &mut router,
        Kind::FriendsAll,
        200,
        r#"{"friends": [{"handle": "ana-b", "name": "Ana"}]}"#,
    );
    assert_eq!(note(&account), Some((Note::NotBlocked, Some("Ana".into()))));
    assert!(account.friends.ops.is_empty());
    account.step(&mut router, now);
    assert!(call_of(&jobs).is_none(), "no block is sent");
    assert_eq!(
        account.friends.all[0].handle, "ana-b",
        "the page has the new name"
    );

    // When the friends can't be read, nothing is sent either.
    account.page(PageRequest::FriendBlock("ana-b".into()), &mut router);
    account.step(&mut router, now);
    assert_eq!(call_of(&jobs).map(|c| c.0), Some(Kind::FriendsAll));
    answer(&mut account, &mut router, Kind::FriendsAll, 0, "");
    assert_eq!(note(&account), Some((Note::Failed, None)));
    account.step(&mut router, now);
    assert!(call_of(&jobs).is_none());
}

#[test]
fn a_new_friend_is_told_once() {
    let mut friends = friends::Friends::default();
    friends.take_all(&serde_json::json!({"friends": [{"handle": "ana", "name": "Ana"}]}));
    assert!(friends.note.is_none(), "the first list is what there was");
    friends.take_all(&serde_json::json!({"friends": [{"handle": "ana", "name": "Ana"}, {"handle": "bo", "name": "Bo"}]}));
    assert_eq!(
        friends.note.as_ref().map(|n| (n.1, n.2.as_deref())),
        Some((Note::NewFriend, Some("Bo")))
    );
    let n = friends.note.as_ref().map(|n| n.0);
    friends.take_all(&serde_json::json!({"friends": [{"handle": "ana", "name": "Ana"}, {"handle": "bo", "name": "Bo"}]}));
    assert_eq!(friends.note.as_ref().map(|n| n.0), n);
}

#[test]
fn opening_the_site_goes_only_to_its_own_pages() {
    let (mut account, _jobs) = signed_in();
    let mut router = router();
    account.page(PageRequest::Open(Some("ana".into())), &mut router);
    assert_eq!(
        account.opened.as_deref(),
        Some("http://localhost:8080/u/ana")
    );
    account.page(PageRequest::Open(None), &mut router);
    assert_eq!(
        account.opened.as_deref(),
        Some("http://localhost:8080/friends")
    );
}

/// Takes the next call and gives its answer. Returns its method and path, or `None` when no call waits.
fn reply(
    account: &mut Account,
    jobs: &mpsc::Receiver<net::Job>,
    router: &mut Router,
    status: u16,
    body: &str,
) -> Option<String> {
    account.step(router, Instant::now());
    let Ok(net::Job::Call {
        kind, method, path, ..
    }) = jobs.try_recv()
    else {
        return None;
    };
    account.done(
        Done::Answer {
            kind,
            status,
            body: body.to_owned(),
            etag: None,
        },
        router,
    );
    Some(format!("{method} {path}"))
}

fn deletion(account: &mut Account) -> serde_json::Value {
    account.shown = None;
    let status: serde_json::Value = serde_json::from_str(&account.take_status().unwrap()).unwrap();
    status["deletion"].clone()
}

const LEAVING: &str = r#"{"historyPaused":false,"sync":"on","handle":"ana","name":"Ana","deletion":{"at":"2026-12-24T16:54:53.785Z","from":"2027-01-07T16:54:53.785Z"}}"#;
const STAYING: &str = r#"{"historyPaused":false,"sync":"on","handle":"ana","name":"Ana"}"#;

#[test]
fn a_waiting_deletion_is_shown_and_keep_my_account_stops_it() {
    let (mut account, jobs) = signed_in();
    let mut router = router();
    assert!(deletion(&mut account).is_null());
    // Nothing waits, so the button's request does nothing.
    account.page(PageRequest::Keep, &mut router);
    assert!(!account.saved.keep);

    account.next_state = Some(Instant::now());
    let state = reply(&mut account, &jobs, &mut router, 200, LEAVING);
    assert_eq!(state.as_deref(), Some("GET /api/v1/device/state"));
    let from = parse_iso_ms("2027-01-07T16:54:53.785Z").unwrap();
    assert_eq!(
        deletion(&mut account),
        serde_json::json!({"from": from, "keep": ""})
    );

    // Pressed: it goes before everything else, and a quit in between doesn't lose it.
    account.next_state = Some(Instant::now());
    account.page(PageRequest::Keep, &mut router);
    assert_eq!(deletion(&mut account)["keep"], "sending");
    let saved: Saved =
        serde_json::from_str(&serde_json::to_string(&account.saved).unwrap()).unwrap();
    assert!(saved.keep && saved.deletes_at == Some(from));
    let keep = reply(&mut account, &jobs, &mut router, 200, r#"{"ok":true}"#);
    assert_eq!(keep.as_deref(), Some("POST /api/v1/me/keep"));
    assert!(deletion(&mut account).is_null());
    assert!(!account.saved.keep);
}

#[test]
fn keep_my_account_is_tried_until_the_website_has_it_also_with_sync_off() {
    let (mut account, jobs) = signed_in();
    let mut router = router();
    account.saved.sync = false;
    account.saved.deletes_at = Some(5);
    account.page(PageRequest::Keep, &mut router);
    let now = Instant::now();
    assert!(account.wake(now).is_some());
    assert!(reply(&mut account, &jobs, &mut router, 0, "").is_some());
    assert_eq!(deletion(&mut account)["keep"], "waiting");
    // This Banana is too old for the website: the page names the way that still works, and the no is kept.
    account.page(PageRequest::Keep, &mut router);
    assert!(reply(&mut account, &jobs, &mut router, 426, "").is_some());
    assert_eq!(deletion(&mut account)["keep"], "tooOld");
    account.page(PageRequest::Keep, &mut router);
    assert!(reply(&mut account, &jobs, &mut router, 0, "").is_some());
    // It waits a minute, unless the button is pressed again.
    assert!(reply(&mut account, &jobs, &mut router, 200, "{}").is_none());
    assert!(account.wake(now).unwrap() >= now + Duration::from_secs(59));
    account.page(PageRequest::Keep, &mut router);
    assert!(reply(&mut account, &jobs, &mut router, 503, "").is_some());
    assert!(account.saved.keep);
    account.page(PageRequest::Keep, &mut router);
    assert!(reply(&mut account, &jobs, &mut router, 200, r#"{"ok":true}"#).is_some());
    assert!(deletion(&mut account).is_null());
    // With Sync off the website hears nothing more.
    assert!(reply(&mut account, &jobs, &mut router, 200, "{}").is_none());
}

#[test]
fn a_no_from_the_website_holds_nothing_back_and_the_page_says_so() {
    let (mut account, jobs) = signed_in();
    let mut router = router();
    account.saved.deletes_at = Some(5);
    account.page(PageRequest::Keep, &mut router);
    assert!(reply(&mut account, &jobs, &mut router, 404, "").is_some());
    assert_eq!(deletion(&mut account)["keep"], "refused");
    account.next_state = Some(Instant::now());
    let next = reply(&mut account, &jobs, &mut router, 200, STAYING);
    assert_eq!(next.as_deref(), Some("GET /api/v1/device/state"));
    assert!(
        deletion(&mut account).is_null(),
        "stopped on the website meanwhile"
    );
}

#[test]
fn a_deletion_whose_day_cannot_be_read_is_still_shown_and_signing_out_forgets_it() {
    let (mut account, jobs) = signed_in();
    let mut router = router();
    account.next_state = Some(Instant::now());
    reply(
        &mut account,
        &jobs,
        &mut router,
        200,
        r#"{"deletion":{"from":"next week"}}"#,
    );
    assert_eq!(deletion(&mut account)["from"], 0);
    // The key doesn't open the site any more: the account is gone, or this PC was disconnected.
    account.next_state = Some(Instant::now());
    reply(&mut account, &jobs, &mut router, 401, DEVICE_REVOKED);
    assert!(deletion(&mut account).is_null());
    assert_eq!(account.saved.deletes_at, None);
}

#[test]
fn a_list_that_can_t_be_read_says_so_and_goes_once_the_site_would_have_forgotten_it() {
    let mut friends = friends::Friends::default();
    let now = Instant::now();
    let body = || serde_json::json!({"friends": [{"handle": "ana", "name": "Ana", "song": {"title": "T", "artist": "A"}}]});
    friends.take_now(200, body, None, now);
    assert_eq!((friends.list.len(), friends.offline), (1, false));
    // A failure soon after: the list stays, and the view says the site can't be reached.
    friends.take_now(
        0,
        serde_json::Value::default,
        None,
        now + Duration::from_secs(60),
    );
    assert_eq!((friends.list.len(), friends.offline), (1, true));
    // Past the 3 minutes the site keeps a song: it goes.
    friends.take_now(
        503,
        serde_json::Value::default,
        None,
        now + friends::LIST_KEPT,
    );
    assert!(friends.list.is_empty());
    // Asked too often is no failure.
    let mut fresh = friends::Friends::default();
    fresh.take_now(429, serde_json::Value::default, None, now);
    assert!(!fresh.offline);
    friends.take_now(
        304,
        serde_json::Value::default,
        None,
        now + friends::LIST_KEPT,
    );
    assert!(!friends.offline && friends.loaded);
}

const NAME: &str = "/media/p/abcdefghijklmnopqrstuv.jpg";

/// A JPEG's parts without any picture data: 256 by 256 unless told otherwise.
fn jpeg(height: u8) -> Vec<u8> {
    let mut b = vec![0xff, 0xd8, 0xff, 0xdb, 0, 3, 0];
    b.extend([0xff, 0xc0, 0, 11, 8, height, 0, 1, 0, 1, 1, 0x11, 0]);
    b.extend([0xff, 0xda, 0, 2, 7, 7, 0xff, 0xd9]);
    b
}

#[test]
fn a_change_on_the_site_is_read_at_the_next_open_signal_and_only_then() {
    let (mut account, jobs) = signed_in();
    let mut router = router();
    let now = Instant::now();
    account.friends.set_open(true, now);
    account.friends.next_list = Some(now + friends::LIST_KEPT);
    let read = |account: &mut Account, router: &mut Router, body: &str| {
        for kind in [Kind::FriendRequests, Kind::FriendsAll] {
            account.step(router, Instant::now());
            assert_eq!(call_of(&jobs).map(|c| c.0), Some(kind));
            answer(account, router, kind, 200, body);
        }
        account.step(router, Instant::now());
        assert!(call_of(&jobs).is_none());
    };
    read(&mut account, &mut router, r#"{"friends":[],"incoming":[]}"#);

    let open = |rev: &str| format!(r#"{{"ok":true,"invites":[],"friends":"{rev}"}}"#);
    answer(&mut account, &mut router, Kind::MashOpen, 200, &open("a1"));
    read(&mut account, &mut router, r#"{"friends":[],"incoming":[]}"#);
    // Nothing changed: nothing is read, not in the next minutes either.
    answer(&mut account, &mut router, Kind::MashOpen, 200, &open("a1"));
    account.step(&mut router, Instant::now() + Duration::from_secs(120));
    assert!(call_of(&jobs).is_none());
    // Accepted on the website.
    answer(&mut account, &mut router, Kind::MashOpen, 200, &open("b2"));
    read(
        &mut account,
        &mut router,
        r#"{"friends":[{"handle":"ana","name":"Ana"}],"incoming":[]}"#,
    );
    assert_eq!(account.friends.all.len(), 1);

    // Closed: only the requests are read, for the mark on the button.
    account.friends.set_open(false, now);
    let hidden = r#"{"error":"conflict","reason":"notShared","friends":"c3"}"#;
    answer(&mut account, &mut router, Kind::MashOpen, 409, hidden);
    account.step(&mut router, Instant::now());
    assert_eq!(call_of(&jobs).map(|c| c.0), Some(Kind::FriendRequests));
    answer(&mut account, &mut router, Kind::FriendRequests, 200, "{}");
    account.step(&mut router, Instant::now());
    assert!(call_of(&jobs).is_none());
}

/// The device state with these settings, as the site answers it.
fn state_with(rev: &str, listening: &str) -> String {
    format!(
        r#"{{"historyPaused":false,"showOnline":"friends","listeningNow":"{listening}","settings":"{rev}","sync":"on"}}"#
    )
}

/// The answer to the "open" signal with this mark of the settings.
fn open_with(rev: &str) -> String {
    format!(r#"{{"ok":true,"invites":[],"friends":"a1","settings":"{rev}"}}"#)
}

/// Signed in with a song that friends see, and the settings read with the mark `on`.
fn sharing(router: &mut Router) -> (Account, mpsc::Receiver<net::Job>, Instant) {
    let (mut account, jobs) = signed_in();
    account.friends.rev = Some("a1".into());
    let state = state_with("on", "friends");
    answer(&mut account, router, Kind::State, 200, &state);
    playing(&mut account, 15_000);
    let now = Instant::now();
    account.step(router, now);
    assert_eq!(call_of(&jobs).map(|c| c.0), Some(Kind::NowPut));
    answer(&mut account, router, Kind::NowPut, 200, "{}");
    (account, jobs, now)
}

/// The call that follows one "open" answer, if there is one.
fn after_signal(
    account: &mut Account,
    router: &mut Router,
    jobs: &mpsc::Receiver<net::Job>,
    status: u16,
    body: &str,
) -> Option<Kind> {
    answer(account, router, Kind::MashOpen, status, body);
    account.step(router, Instant::now());
    call_of(jobs).map(|c| c.0)
}

#[test]
fn a_song_shows_again_as_soon_as_the_site_says_that_the_settings_changed() {
    let mut router = router();
    let (mut account, jobs, now) = sharing(&mut router);
    // The same mark as in the state read at the start: nothing is read.
    let on = open_with("on");
    let off = open_with("off");
    let read = after_signal(&mut account, &mut router, &jobs, 200, &on);
    assert_eq!(read, None);

    // "No one": one read, the song is cleared, and none goes while it stays so.
    let read = after_signal(&mut account, &mut router, &jobs, 200, &off);
    assert_eq!(read, Some(Kind::State));
    let state = state_with("off", "no-one");
    answer(&mut account, &mut router, Kind::State, 200, &state);
    account.step(&mut router, Instant::now());
    assert_eq!(call_of(&jobs).map(|c| c.0), Some(Kind::NowClear));
    answer(&mut account, &mut router, Kind::NowClear, 200, "{}");
    for _ in 0..3 {
        let read = after_signal(&mut account, &mut router, &jobs, 200, &off);
        assert_eq!(read, None);
        account.step(&mut router, now + 3 * NOW_EVERY);
        assert!(call_of(&jobs).is_none());
    }

    // Back to "Friends": one read, and the song goes at once.
    let read = after_signal(&mut account, &mut router, &jobs, 200, &on);
    assert_eq!(read, Some(Kind::State));
    let state = state_with("on", "friends");
    answer(&mut account, &mut router, Kind::State, 200, &state);
    account.step(&mut router, Instant::now());
    assert_eq!(call_of(&jobs).map(|c| c.0), Some(Kind::NowPut));
    answer(&mut account, &mut router, Kind::NowPut, 200, "{}");
    let read = after_signal(&mut account, &mut router, &jobs, 200, &on);
    assert_eq!(read, None, "one read for each change");
}

#[test]
fn the_no_to_someone_hidden_says_that_the_settings_changed_too() {
    let mut router = router();
    let (mut account, jobs, _) = sharing(&mut router);
    let hidden = r#"{"error":"conflict","reason":"notShared","friends":"a1","settings":"off"}"#;
    let read = after_signal(&mut account, &mut router, &jobs, 409, hidden);
    assert_eq!(read, Some(Kind::State));
    let state = state_with("off", "no-one");
    answer(&mut account, &mut router, Kind::State, 200, &state);
    account.step(&mut router, Instant::now());
    assert_eq!(call_of(&jobs).map(|c| c.0), Some(Kind::NowClear));
    answer(&mut account, &mut router, Kind::NowClear, 200, "{}");
    let read = after_signal(&mut account, &mut router, &jobs, 409, hidden);
    assert_eq!(read, None);
}

#[test]
fn settings_changed_and_back_between_two_signals_are_read_once_for_the_refused_song() {
    let mut router = router();
    let (mut account, jobs, now) = sharing(&mut router);
    let refused = r#"{"error":"conflict","reason":"notShared"}"#;
    for _ in 0..2 {
        // "No one" when the song is renewed, "Friends" again before the next signal: the mark is the old one.
        account.next_now = Some(now);
        account.step(&mut router, Instant::now());
        assert_eq!(call_of(&jobs).map(|c| c.0), Some(Kind::NowPut));
        answer(&mut account, &mut router, Kind::NowPut, 409, refused);
        let body = open_with("on");
        answer(&mut account, &mut router, Kind::MashOpen, 200, &body);
        account.step(&mut router, Instant::now());
        assert_eq!(call_of(&jobs).map(|c| c.0), Some(Kind::State));
        let state = state_with("on", "friends");
        answer(&mut account, &mut router, Kind::State, 200, &state);
        account.step(&mut router, Instant::now());
        assert_eq!(call_of(&jobs).map(|c| c.0), Some(Kind::NowPut));
        answer(&mut account, &mut router, Kind::NowPut, 200, "{}");
    }

    // A site that says "Friends" and refuses every song isn't asked again with each signal.
    account.next_now = Some(now);
    account.step(&mut router, Instant::now());
    let mut asked = Vec::new();
    while let Some((kind, ..)) = call_of(&jobs) {
        asked.push(kind);
        let state = state_with("on", "friends");
        match kind {
            Kind::NowPut => answer(&mut account, &mut router, kind, 409, refused),
            _ => answer(&mut account, &mut router, kind, 200, &state),
        }
        for _ in 0..3 {
            answer(
                &mut account,
                &mut router,
                Kind::MashOpen,
                200,
                &open_with("on"),
            );
        }
        account.step(&mut router, Instant::now());
    }
    assert_eq!(asked, [Kind::NowPut, Kind::State, Kind::NowPut]);
}

#[test]
fn a_site_that_sends_no_mark_of_the_settings_is_asked_every_15_minutes_as_before() {
    let (mut account, jobs) = signed_in();
    let mut router = router();
    let state = r#"{"historyPaused":false,"listeningNow":"friends","sync":"on"}"#;
    answer(&mut account, &mut router, Kind::State, 200, state);
    account.friends.rev = Some("a1".into());
    let next = account.next_state;
    for (status, body) in [
        (200, r#"{"ok":true,"invites":[],"friends":"a1"}"#),
        (
            409,
            r#"{"error":"conflict","reason":"notShared","friends":"a1"}"#,
        ),
        (
            200,
            r#"{"ok":true,"invites":[],"friends":"a1","settings":7}"#,
        ),
        (404, r#"{"error":"notFound"}"#),
        (0, ""),
    ] {
        answer(&mut account, &mut router, Kind::MashOpen, status, body);
        account.step(&mut router, Instant::now());
        assert!(call_of(&jobs).is_none(), "{status} {body}");
    }
    assert_eq!(account.next_state, next);
    // The missing site's answer took the mark of the friends too.
    account.friends.rev = Some("a1".into());
    // A mark that only the signal has doesn't ask again and again.
    let body = open_with("on");
    for times in 0..3 {
        answer(&mut account, &mut router, Kind::MashOpen, 200, &body);
        account.step(&mut router, Instant::now());
        let read = call_of(&jobs).map(|c| c.0);
        assert_eq!(read, (times == 0).then_some(Kind::State));
        if read.is_some() {
            answer(&mut account, &mut router, Kind::State, 200, state);
        }
    }
}

#[test]
fn a_site_that_does_not_say_what_changed_is_asked_every_minute_while_the_view_shows() {
    let mut friends = friends::Friends::default();
    let now = Instant::now();
    friends.changed(&serde_json::json!({"ok": true, "invites": []}), now);
    assert_eq!(friends.next_requests, None);
    assert_eq!(friends.next_read(200), friends::ASK_EVERY);
    friends.changed(&serde_json::json!({"friends": "a1"}), now);
    assert_eq!(friends.next_read(200), friends::OPEN_EVERY);
    // A read that failed is made up for soon, or the change it was for would be missed.
    assert!(friends.next_read(0) <= Duration::from_secs(30));
}

#[test]
fn bringing_the_window_to_the_front_reads_the_friends_again() {
    let mut friends = friends::Friends::default();
    let now = Instant::now();
    friends.set_open(true, now);
    friends.last_all = Some(now);
    friends.next_all = Some(now + friends::OPEN_EVERY);
    friends.set_open(true, now + Duration::from_secs(2));
    assert_eq!(friends.next_all, Some(now + friends::AGAIN_AFTER));
}

#[test]
fn only_a_picture_in_the_site_s_own_form_is_asked_for() {
    for good in ["face:1", "face:6", NAME] {
        assert_eq!(pictures::site_form(good), Some(good));
    }
    for bad in [
        "",
        "face:0",
        "face:7",
        "face:12",
        "face:",
        "https://evil.example/media/p/abcdefghijklmnopqrstuv.jpg",
        "/media/p/abcdefghijklmnopqrstu.jpg",
        "/media/p/abcdefghijklmnopqrs/uv.jpg",
        "/media/p/../../api/v1/me.jpg",
        "/media/p/abcdefghijklmnopqrstuv.png",
        "/media/p/abcdefghijklmnopqrstuv.jpg?x",
        "//evil.example/abcdefghijklmnopqrstuv.jpg",
    ] {
        assert_eq!(pictures::site_form(bad), None, "{bad}");
    }
    assert!(pictures::is_picture(&jpeg(1)));
    assert!(!pictures::is_picture(&jpeg(2)), "another size");
    assert!(!pictures::is_picture(&jpeg(1)[..20]), "cut off");
    assert!(!pictures::is_picture(b"<svg onload=x>"));
}

/// A site on this PC that answers `answers` requests on the first connection and closes each connection after that.
/// Gives the request lines it read, and how many connections came.
fn quit_site(
    answers: usize,
    reply: &'static str,
) -> (Site, std::thread::JoinHandle<(Vec<String>, usize)>) {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    // Not "localhost", which is tried as `::1` first.
    let site = Site {
        base: format!("http://127.0.0.1:{port}"),
        local: true,
    };
    let server = std::thread::spawn(move || {
        let (mut lines, mut connections) = (Vec::new(), 0);
        while let Ok((stream, _)) = listener.accept() {
            connections += 1;
            let mut reader = BufReader::new(stream);
            loop {
                let (mut first, mut length) = (String::new(), 0);
                if reader.read_line(&mut first).unwrap_or(0) == 0 {
                    break;
                }
                if first.starts_with("STOP") {
                    return (lines, connections - 1);
                }
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    let line = line.to_ascii_lowercase();
                    if let Some(n) = line.strip_prefix("content-length:") {
                        length = n.trim().parse().unwrap();
                    }
                }
                let _ = reader.read_exact(&mut vec![0; length]);
                lines.push(first.trim().trim_end_matches(" HTTP/1.1").to_owned());
                if lines.len() > answers {
                    break;
                }
                reader.get_mut().write_all(reply.as_bytes()).unwrap();
            }
        }
        (lines, connections)
    });
    (site, server)
}

/// A signed-in account with a file of its own. The second value is what that file holds now.
fn with_file(name: &str) -> (Account, mpsc::Receiver<net::Job>, impl Fn() -> Saved) {
    let file = std::env::temp_dir().join(format!("banana-{name}-{}.json", std::process::id()));
    let _ = fs::remove_file(&file);
    let (mut account, jobs) = signed_in();
    account.file = Some(file.clone());
    // Something was saved a moment ago, so the next save would wait.
    account.last_save = Some(Instant::now());
    let read = move || {
        let text = fs::read_to_string(&file).unwrap_or_default();
        let _ = fs::remove_file(&file);
        serde_json::from_str(&text).unwrap_or_default()
    };
    (account, jobs, read)
}

fn page_like(n: usize) -> PageLike {
    serde_json::from_value(serde_json::json!({
        "title": format!("Song {n}"), "artist": "Band", "album": "", "source": "apple",
        "ref": (1000 + n).to_string(), "liked": true, "at": 5
    }))
    .unwrap()
}

#[test]
fn a_like_is_on_disk_at_once() {
    let like = page_like;
    let (mut account, _jobs, on_disk) = with_file("like-at-once");
    let mut router = router();
    // Many likes at once: only the last batch is written, with all of them.
    account.page(
        PageRequest::Likes((0..MAX_PAGE_CHANGES).map(like).collect()),
        &mut router,
    );
    assert_eq!(on_disk().outbox.waiting_likes(), 0);
    account.page(PageRequest::Likes(vec![like(99)]), &mut router);
    assert_eq!(on_disk().outbox.waiting_likes(), MAX_PAGE_CHANGES + 1);
    // A part of the old likes writes nothing by itself (reading takes the file away). The last one brings the answer.
    account.page(PageRequest::OldPart(vec![like(100)]), &mut router);
    assert_eq!(on_disk().outbox.waiting_likes(), 0);
    account.page(PageRequest::Old(true, vec![like(101)]), &mut router);
    let saved = on_disk();
    assert_eq!(saved.outbox.waiting_likes(), MAX_PAGE_CHANGES + 3);
    assert!(saved.asked_old);
}

#[test]
fn turning_sync_off_discards_old_parts_and_allows_a_fresh_answer() {
    let (mut account, _jobs) = signed_in();
    let mut router = router();
    account.page(PageRequest::OldPart(vec![page_like(0)]), &mut router);
    assert_eq!(account.saved.outbox.waiting_likes(), 0);
    account.page(PageRequest::Sync(false), &mut router);
    account.page(PageRequest::OldPart(vec![page_like(1)]), &mut router);
    account.page(PageRequest::Old(true, vec![page_like(2)]), &mut router);
    assert!(!account.saved.asked_old);

    account.page(PageRequest::Sync(true), &mut router);
    account.page(PageRequest::OldPart(vec![page_like(3)]), &mut router);
    account.page(PageRequest::Old(true, vec![page_like(4)]), &mut router);
    assert!(account.saved.asked_old);
    assert_eq!(account.saved.outbox.waiting_likes(), 2);
}

#[test]
fn signing_out_discards_old_parts_before_another_account_signs_in() {
    let (mut account, _jobs) = signed_in();
    let mut router = router();
    account.page(PageRequest::OldPart(vec![page_like(0)]), &mut router);
    assert_eq!(account.saved.outbox.waiting_likes(), 0);
    account.page(PageRequest::SignOut, &mut router);
    account.page(PageRequest::OldPart(vec![page_like(1)]), &mut router);
    account.page(PageRequest::Old(true, vec![page_like(2)]), &mut router);
    assert!(!account.saved.asked_old);

    account.token = Some(Zeroizing::new("other key".to_owned()));
    account.phase = Phase::SignedIn;
    account.saved.sync = true;
    account.page(PageRequest::OldPart(vec![page_like(3)]), &mut router);
    account.page(PageRequest::Old(true, vec![page_like(4)]), &mut router);
    assert!(account.saved.asked_old);
    assert_eq!(account.saved.outbox.waiting_likes(), 2);
}

#[test]
fn declining_old_likes_discards_both_earlier_and_later_parts() {
    let (mut account, _jobs, on_disk) = with_file("old-likes-declined");
    let mut router = router();
    account.page(PageRequest::OldPart(vec![page_like(0)]), &mut router);
    account.page(PageRequest::Old(false, Vec::new()), &mut router);
    account.page(PageRequest::OldPart(vec![page_like(1)]), &mut router);
    account.page(PageRequest::Old(true, vec![page_like(2)]), &mut router);

    let saved = on_disk();
    assert!(saved.asked_old);
    assert_eq!(saved.outbox.waiting_likes(), 0);
    assert_eq!(account.saved.outbox.waiting_likes(), 0);
    assert!(account.old_parts.is_empty());
}

#[test]
fn the_last_old_likes_message_saves_all_twenty_thousand_with_the_answer() {
    let (mut account, _jobs, on_disk) = with_file("all-old-likes");
    let mut router = router();
    let total = banana_account::MAX_LIKES_WAITING;
    let last = total - MAX_PAGE_CHANGES;
    for start in (0..last).step_by(MAX_PAGE_CHANGES) {
        account.page(
            PageRequest::OldPart((start..start + MAX_PAGE_CHANGES).map(page_like).collect()),
            &mut router,
        );
    }
    assert!(!account.saved.asked_old);
    assert_eq!(account.saved.outbox.waiting_likes(), 0);
    assert!(account.saved.book.is_empty());
    assert!(account.next_likes_up.is_none());

    account.page(
        PageRequest::Old(true, (last..total).map(page_like).collect()),
        &mut router,
    );
    let saved = on_disk();
    assert!(saved.asked_old);
    assert_eq!(saved.outbox.waiting_likes(), total);
    assert_eq!(saved.book.len(), total);
    assert!(account.old_parts.is_empty());
}

#[test]
fn the_sync_switch_is_on_disk_at_once() {
    let (mut account, _jobs, on_disk) = with_file("sync-at-once");
    account.page(PageRequest::Sync(false), &mut router());
    assert!(!on_disk().sync);
}

#[test]
fn sync_switched_twice_leaves_the_site_with_the_newer_choice() {
    let (mut account, jobs) = signed_in();
    let mut router = router();
    let now = Instant::now();
    account.next_state = Some(now + STATE_EVERY);
    account.page(PageRequest::Sync(false), &mut router);
    account.step(&mut router, now);
    let body = |job: Option<(Kind, &'static str, String, Option<String>)>| job.and_then(|j| j.3);
    assert_eq!(body(call_of(&jobs)).as_deref(), Some(r#"{"sync":"off"}"#));
    account.page(PageRequest::Sync(true), &mut router);

    // Banana ends now: the newer choice goes after the call that is out.
    let calls = account.last_calls();
    assert_eq!(
        calls.iter().map(|c| c.path).collect::<Vec<_>>(),
        ["/api/v1/device/state"]
    );
    // It stays open: the same, once the first call is answered.
    answer(&mut account, &mut router, Kind::SetSync, 200, "{}");
    account.step(&mut router, now);
    assert_eq!(body(call_of(&jobs)).as_deref(), Some(r#"{"sync":"on"}"#));
    assert!(
        account.last_calls().is_empty(),
        "the call that is out has the last choice"
    );
    answer(&mut account, &mut router, Kind::SetSync, 200, "{}");
    account.step(&mut router, now);
    assert!(call_of(&jobs).is_none_or(|c| c.0 != Kind::SetSync));
}

#[test]
fn the_last_calls_say_first_that_nothing_plays_and_stop_once_the_site_is_gone() {
    use std::io::Write;
    let all = [
        "DELETE /api/v1/me/now",
        "PUT /api/v1/device/state",
        "POST /api/v1/me/keep",
        "POST /api/v1/me/plays",
    ];
    // How many calls the site answers, and which ones it then hears of: the one after the last answer gets none.
    for (answers, heard) in [(9, 4), (1, 2), (0, 1)] {
        let (mut account, _jobs) = signed_in();
        let mut router = router();
        account.saved.keep = true;
        account.sync_told = false;
        account.now_shared = Some(1);
        playing(&mut account, 0);
        let play = account.following.as_mut().unwrap().play.hear(200_000);
        account.saved.outbox.push_play(play.expect("a play"));
        account.following = None;
        let (site, server) = quit_site(answers, "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}");
        let port = site.base.rsplit(':').next().unwrap().to_owned();
        let (back, gone) = mpsc::channel();
        account.jobs = net::start(site.clone(), back, account.leaving.clone());
        account.site = Some(site);
        // Nobody reads the account thread's answers any more once Banana ends.
        drop(gone);
        account.save_last(&mut router);
        let (telling, told) = mpsc::channel();
        account.tell_last(telling);
        assert_eq!(
            told.recv_timeout(Duration::from_secs(10)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
        // The account's thread ends with it and closes its connection, so the site can take the next one.
        account.jobs = None;
        std::net::TcpStream::connect(format!("127.0.0.1:{port}"))
            .unwrap()
            .write_all(b"STOP\n")
            .unwrap();
        let (lines, connections) = server.join().unwrap();
        assert_eq!(lines, all[..heard], "{answers} answered");
        assert_eq!(connections, 1, "{answers} answered");
        // Nothing is taken as sent: what the site didn't hear goes out at the next start.
        assert!(account.saved.keep);
        assert_eq!(account.saved.outbox.waiting_plays(), 1);
    }
}

#[test]
fn banana_ends_at_once_unless_the_site_has_something_to_hear() {
    let last = |account: &mut Account, jobs: &mpsc::Receiver<net::Job>| {
        let (telling, told) = mpsc::channel();
        account.tell_last(telling);
        match jobs.try_recv() {
            Ok(net::Job::Last { calls, .. }) => Some(calls.iter().map(|c| c.path).collect()),
            Ok(job) => panic!("{job:?}"),
            Err(_) => {
                assert_eq!(told.try_recv(), Err(mpsc::TryRecvError::Disconnected));
                None::<Vec<_>>
            }
        }
    };
    // Signed out, signed in with nothing to say, and while Banana only reads something.
    let (mut account, jobs) = signed_in();
    account.token = None;
    account.phase = Phase::SignedOut;
    assert_eq!(last(&mut account, &jobs), None);
    let (mut account, jobs) = signed_in();
    assert_eq!(last(&mut account, &jobs), None);
    account.busy = Some(Kind::LikesDown);
    assert_eq!(last(&mut account, &jobs), None);
    // A song paused a moment ago: the call that says so is still out.
    account.busy = Some(Kind::NowClear);
    assert_eq!(last(&mut account, &jobs), Some(vec![]));
    // A song sent a moment ago: the word that it ended comes after it.
    account.busy = Some(Kind::NowPut);
    account.now_shared = Some(1);
    assert_eq!(last(&mut account, &jobs), Some(vec!["/api/v1/me/now"]));
    // Signed out a moment ago: the key goes, and the song with it.
    let (mut account, jobs) = signed_in();
    account.leaving.add(account.token.take().unwrap());
    account.phase = Phase::SignedOut;
    assert_eq!(
        last(&mut account, &jobs),
        Some(vec!["/api/v1/device/revoke"])
    );
}

#[test]
fn a_sign_out_the_site_confirms_while_banana_ends_leaves_no_key() {
    // Whether the call is out when Banana ends, how many calls the site answers, how many it hears, and what stays.
    let html = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 16\r\n\r\n{\"revoked\":true}";
    let redirect =
        "HTTP/1.1 307 Temporary Redirect\r\nLocation: /login\r\nContent-Length: 0\r\n\r\n";
    for (out, answers, heard, left, reply) in [
        (true, 9, 2, 0, REVOKED_HTTP),
        (false, 9, 2, 0, REVOKED_HTTP),
        (true, 0, 2, 2, REVOKED_HTTP),
        (false, 0, 1, 2, REVOKED_HTTP),
        (false, 1, 2, 1, REVOKED_HTTP),
        (false, 9, 2, 2, html),
        (false, 9, 2, 2, redirect),
    ] {
        let (mut account, _jobs) = signed_in();
        let mut router = router();
        let (site, server) = quit_site(answers, reply);
        let port = site.base.rsplit(':').next().unwrap().to_owned();
        let (back, gone) = mpsc::channel();
        account.jobs = net::start(site.clone(), back, account.leaving.clone());
        account.site = Some(site);
        drop(gone);
        account.page(PageRequest::SignOut, &mut router);
        account.leaving.add(key("another"));
        if out {
            account.step(&mut router, Instant::now());
        }
        account.save_last(&mut router);
        let (telling, told) = mpsc::channel();
        account.tell_last(telling);
        assert_eq!(
            told.recv_timeout(Duration::from_secs(10)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
        account.jobs = None;
        std::io::Write::write_all(
            &mut std::net::TcpStream::connect(format!("127.0.0.1:{port}")).unwrap(),
            b"STOP\n",
        )
        .unwrap();
        let (lines, _) = server.join().unwrap();
        let case = format!("out {out}, {answers} answered");
        assert_eq!(lines, vec!["POST /api/v1/device/revoke"; heard], "{case}");
        assert_eq!(account.leaving.all().len(), left, "{case}");
    }
}

#[test]
fn settings_shows_only_the_current_accounts_picture() {
    let (mut account, _jobs) = signed_in();
    let mut router = router();
    let (want, wanted) = mpsc::channel();
    let art = Arc::new(MemoryArt::default());
    account.pictures = Some(pictures::Pictures::new(Arc::clone(&art), want));
    let status = |a: &mut Account| -> serde_json::Value {
        serde_json::from_str(&a.take_status().unwrap()).unwrap()
    };
    account.picture = Some("face:2".into());
    assert_eq!(status(&mut account)["pic"], "face:2");
    assert!(wanted.try_recv().is_err());
    answer(
        &mut account,
        &mut router,
        Kind::State,
        200,
        r#"{"picture":null}"#,
    );
    assert!(status(&mut account).get("pic").is_none());
    account.picture = Some(NAME.into());
    assert!(account.take_status().is_none(), "still showing the initial");
    assert_eq!(wanted.try_recv().as_deref(), Ok(NAME));
    account.handle(AccountMsg::Picture(NAME.into(), Some(jpeg(1))), &mut router);
    let shown = status(&mut account);
    assert!(art.holds(shown["pic"].as_str().unwrap()));
    account.sign_out(&mut router, false);
    assert!(account.picture.is_none());
    assert!(status(&mut account).get("pic").is_none());
    account.phase = Phase::SignedIn;
    account.token = Some(Zeroizing::new("other".to_owned()));
    assert!(status(&mut account).get("pic").is_none());
}

#[test]
fn a_picture_reaches_the_page_as_a_local_path_and_a_failed_one_is_not_asked_for_at_once() {
    let (mut account, _jobs) = signed_in();
    let mut router = router();
    let (want, wanted) = mpsc::channel();
    let art = Arc::new(MemoryArt::default());
    account.pictures = Some(pictures::Pictures::new(Arc::clone(&art), want));
    let body = format!(
        r#"{{"friends":[{{"handle":"ana","name":"Ana","picture":"{NAME}"}},{{"handle":"bo","name":"Bo","picture":"face:3"}},
        {{"handle":"cy","name":"Cy","picture":"https://evil.example/x.jpg"}},{{"handle":"di","name":"Di","picture":null}}]}}"#
    );
    answer(&mut account, &mut router, Kind::FriendsAll, 200, &body);
    let pics = |account: &mut Account| -> Vec<Option<String>> {
        account.shown = None;
        let text = account.take_status().unwrap();
        assert!(!text.contains("/media/p/") && !text.contains("evil.example"));
        let status: serde_json::Value = serde_json::from_str(&text).unwrap();
        let all = status["friends"]["all"].as_array().unwrap();
        all.iter()
            .map(|f| f["pic"].as_str().map(str::to_owned))
            .collect()
    };
    assert_eq!(
        pics(&mut account),
        [None, Some("face:3".into()), None, None]
    );
    assert_eq!(wanted.try_recv().as_deref(), Ok(NAME));
    pics(&mut account);
    assert!(wanted.try_recv().is_err(), "asked for once");
    account.handle(AccountMsg::Picture(NAME.into(), None), &mut router);
    assert_eq!(pics(&mut account)[0], None);
    assert!(wanted.try_recv().is_err(), "not again at once");

    let now = Instant::now() + Duration::from_secs(61);
    let pictures = account.pictures.as_mut().unwrap();
    assert_eq!(pictures.for_page(NAME, now), None);
    assert_eq!(wanted.try_recv().as_deref(), Ok(NAME));
    account.handle(AccountMsg::Picture(NAME.into(), Some(jpeg(1))), &mut router);
    let path = pics(&mut account)[0].clone().expect("a path");
    assert!(art.holds(&path));
}

#[test]
fn without_random_bytes_from_the_system_nobody_signs_in() {
    let (back, news) = mpsc::channel();
    let site = Site::local("http://localhost:1").unwrap();
    let agent = net::agent_with(&site, Duration::from_secs(1), None);
    random::MISSING.set(true);
    // One that went on would wait ten minutes for the browser.
    let cancel = Arc::new(AtomicBool::new(false));
    let later = Arc::clone(&cancel);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(1));
        later.store(true, Ordering::SeqCst);
    });
    let done = net::sign_in(&agent, &site, &back, 3, &cancel);
    assert!(matches!(done, Done::SignInFailed { attempt: 3 }));
    assert!(news.try_recv().is_err(), "no address for the browser");
    assert_eq!(uuid(), None);
    random::MISSING.set(false);
}

#[test]
fn a_key_is_in_no_debug_text() {
    let key = || Zeroizing::new("bk_secret".to_owned());
    let job = net::Job::call(Kind::State, "GET", "/api/v1/me", None, key());
    let done = AccountMsg::Net(Done::SignedIn {
        attempt: 1,
        token: key(),
        handle: "ana".to_owned(),
        name: "Ana".to_owned(),
    });
    let (mut account, _jobs) = signed_in();
    account.token = Some(key());
    for text in [
        format!("{job:?}"),
        format!("{done:?}"),
        format!("{account:?}"),
    ] {
        assert!(!text.contains("bk_secret"), "{text}");
    }
}

/// On a Mac: the key as a file, the website in the browser, and the end of Banana.
#[cfg(target_os = "macos")]
mod on_a_mac {
    use super::*;
    use crate::account::own_folder::OwnFolder;
    use crate::mac_links::tests::FakeOpen;
    use banana_account::PlayRecord;
    use std::{
        fs::Permissions,
        io::{Read, Write},
        net::{TcpListener, TcpStream},
        os::unix::fs::{MetadataExt, PermissionsExt, symlink},
        process::Command,
        thread,
    };

    const KEY: &str = "bk_0123456789";

    /// The names in a unit test, never Banana's own ones ([`suffix_for`]).
    const KEY_TARGET: &str = "Banana.Account.v1.Test.unit";
    const REVOKE_TARGET: &str = "Banana.Account.Revoke.v1.Test.unit";
    const SIGNED_OUT_TARGET: &str = "Banana.Account.SignedOut.v1.Test.unit";

    /// Whether one of the system's own programs did what it was asked for `path`.
    fn run(program: &str, arguments: &[&str], path: &Path) -> bool {
        let _guard = banana_win32::spawn_guard();
        let done = Command::new(program).args(arguments).arg(path).status();
        done.is_ok_and(|status| status.success())
    }

    /// A data folder of its own, gone after the test.
    pub(super) struct Folder(PathBuf);

    impl Folder {
        pub(super) fn new() -> Self {
            let path = std::env::temp_dir().join(format!("banana-account-{}", uuid().unwrap()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn key(&self) -> PathBuf {
            self.keys().join(KEY_TARGET)
        }

        /// The folder of the account's files.
        fn keys(&self) -> PathBuf {
            self.0.join("account-key")
        }

        /// Locks the folder of the account's files: nothing in it can be added or deleted, and Banana can't change that.
        fn lock_keys(&self) {
            assert!(run("/usr/bin/chflags", &["uchg"], &self.keys()));
        }

        pub(super) fn vault(&self) -> Vault {
            Vault::new(Some(&self.0))
        }

        /// Locks the key's file, as "Locked" in the Finder does. It can be read, but not changed, replaced or deleted.
        fn lock(&self) {
            assert!(run("/usr/bin/chflags", &["uchg"], &self.key()));
        }

        fn unlock(&self) {
            assert!(run("/usr/bin/chflags", &["nouchg"], &self.key()));
        }

        /// Banana opened with this folder stays signed out, says that the key is still there and asks the site for nothing.
        fn opens_signed_out_with_the_notice(&self) {
            let (mut account, jobs) = self.open();
            assert_eq!(account.phase, Phase::SignedOut);
            assert!(account.token.is_none());
            let status = account.take_status().unwrap();
            assert!(status.contains(r#""state":"signedOut""#), "{status}");
            assert!(status.contains(r#""problem":"keyStays""#), "{status}");
            let now = Instant::now();
            assert_eq!(account.next_call(now), None);
            account.step(&mut router(), now);
            assert!(jobs.try_recv().is_err());
        }

        /// Banana opened with this folder is signed out as if there had never been an account, and leaves nothing behind.
        fn opens_signed_out_and_clean(&self) {
            let (account, _jobs) = self.open();
            assert_eq!(account.phase, Phase::SignedOut);
            assert_eq!(account.problem, None);
            assert!(self.names().is_empty(), "{:?}", self.names());
        }

        fn read(&self) -> Option<String> {
            let key = self.vault().read(KEY_TARGET);
            key.map(|key| key.as_str().to_owned())
        }

        /// The files in the data folder and in the account's own, which is not named itself.
        fn names(&self) -> Vec<String> {
            let mut names: Vec<String> = [self.0.clone(), self.keys()]
                .iter()
                .filter_map(|folder| fs::read_dir(folder).ok())
                .flatten()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .filter(|name| name != "account-key")
                .collect();
            names.sort();
            names
        }

        /// Banana opened with this folder, up to the point where it has read the key. It has no thread that makes calls.
        fn open(&self) -> (Account, mpsc::Receiver<net::Job>) {
            let (tx, rx) = mpsc::channel();
            let site = Site::local("http://localhost:1");
            let mut account = Account::blank(site, Some(tx), Some(&self.0));
            account.restore();
            (account, rx)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::set_permissions(&self.0, Permissions::from_mode(0o700));
            run("/usr/bin/chflags", &["-R", "nouchg"], &self.0);
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn sign_in(account: &mut Account) {
        sign_in_with(account, KEY);
    }

    fn sign_in_with(account: &mut Account, key: &str) {
        account.phase = Phase::Waiting;
        account.sign_in = Some((1, Arc::new(AtomicBool::new(false))));
        account.done(
            Done::SignedIn {
                attempt: 1,
                token: Zeroizing::new(key.to_owned()),
                handle: "ana".to_owned(),
                name: "Ana".to_owned(),
            },
            &mut router(),
        );
    }

    #[test]
    fn a_sign_in_lasts_in_a_file_that_only_this_user_can_open() {
        let folder = Folder::new();
        let (mut account, _jobs) = folder.open();
        assert_eq!(account.phase, Phase::SignedOut);
        sign_in(&mut account);
        account.save(Instant::now(), true);
        assert_eq!(folder.names(), [KEY_TARGET, STATE_FILE]);
        assert_eq!(fs::metadata(folder.key()).unwrap().mode() & 0o7777, 0o600);
        // The other file says which key it goes with, and does not hold it.
        let state = fs::read_to_string(folder.0.join(STATE_FILE)).unwrap();
        assert!(!state.contains(KEY), "{state}");
        assert!(!account.take_status().unwrap().contains(KEY));

        let (again, _jobs) = folder.open();
        assert_eq!(again.phase, Phase::SignedIn);
        assert_eq!(again.token.as_deref().map(String::as_str), Some(KEY));
        assert_eq!(again.saved.handle, "ana");
    }

    #[test]
    fn a_sign_in_is_whole_on_the_disk_at_once_and_a_sign_out_leaves_none_of_it() {
        let folder = Folder::new();
        let (mut account, _jobs) = folder.open();
        // The second one comes right after a sign-out, sooner than the next save would be due.
        for key in [KEY, "bk_second"] {
            sign_in_with(&mut account, key);
            assert_eq!(folder.names(), [KEY_TARGET, STATE_FILE]);
            let state = folder.0.join(STATE_FILE);
            assert_eq!(fs::metadata(&state).unwrap().mode() & 0o7777, 0o600);
            assert!(!fs::read_to_string(state).unwrap().contains(key));
            // As when Banana is ended by force now.
            let (again, _jobs) = folder.open();
            assert_eq!(again.phase, Phase::SignedIn);
            assert_eq!(again.token.as_deref().map(String::as_str), Some(key));
            assert_eq!(again.saved.handle, "ana");
            assert!(again.saved.sync);
            account.sign_out(&mut router(), false);
            folder.opens_signed_out_and_clean();
        }
    }

    #[test]
    fn a_test_never_touches_the_keys_of_the_real_banana() {
        let folder = Folder::new();
        let own = [
            super::super::REVOKE_TARGET,
            super::super::SIGNED_OUT_TARGET,
            super::super::KEY_TARGET,
        ];
        for name in own {
            folder.vault().write(name, "", "bk_own").unwrap();
        }
        // Even with the folder of the real one it reads, replaces and deletes only what is its own.
        let (mut account, _jobs) = folder.open();
        assert_eq!(account.phase, Phase::SignedOut);
        assert!(account.token.is_none() && account.leaving.is_empty());
        sign_in(&mut account);
        assert_eq!(account.phase, Phase::SignedIn);
        let mut router = router();
        account.sign_out(&mut router, true);
        account.leaving.cancelled(&account.leaving.first().unwrap());
        answer(&mut account, &mut router, Kind::Revoke, 200, REVOKED);
        assert_eq!(folder.names(), own);
        for name in own {
            let kept = folder.vault().read(name);
            assert_eq!(kept.as_deref().map(String::as_str), Some("bk_own"));
        }
    }

    #[test]
    fn nobody_signs_in_when_the_key_cannot_be_kept() {
        let folder = Folder::new();
        let (mut account, _jobs) = folder.open();
        fs::set_permissions(&folder.0, Permissions::from_mode(0o500)).unwrap();
        sign_in(&mut account);
        assert_eq!(account.phase, Phase::SignedOut);
        assert_eq!(account.problem, Some(Problem::SignInFailed));
        // The site gave a key that Banana does not keep, so it is cancelled there.
        assert!(account.leaving.waits(KEY));
        assert!(folder.names().is_empty(), "{:?}", folder.names());
    }

    /// The site's key is cancelled there and is nowhere on this Mac.
    fn signs_nobody_in(folder: &Folder) {
        let (mut account, _jobs) = folder.open();
        sign_in(&mut account);
        assert_eq!(account.phase, Phase::SignedOut);
        assert!(account.token.is_none());
        assert_eq!(account.problem, Some(Problem::SignInFailed));
        assert!(account.leaving.waits(KEY));
    }

    #[test]
    fn no_key_goes_into_a_folder_that_stays_open_to_others() {
        let folder = Folder::new();
        fs::create_dir(folder.keys()).unwrap();
        fs::set_permissions(folder.keys(), Permissions::from_mode(0o755)).unwrap();
        folder.lock_keys();
        signs_nobody_in(&folder);
        assert!(folder.names().is_empty(), "{:?}", folder.names());
        // Once it can be closed, the sign-in works and the folder is.
        assert!(run("/usr/bin/chflags", &["nouchg"], &folder.keys()));
        let (mut account, _jobs) = folder.open();
        sign_in(&mut account);
        assert_eq!(account.phase, Phase::SignedIn);
        assert_eq!(fs::metadata(folder.keys()).unwrap().mode() & 0o7777, 0o700);
    }

    /// A `chmod` that fails and one that never ends, each in `place`.
    fn broken_chmods(place: &Folder) -> [PathBuf; 2] {
        // The second one ends by itself when nobody ends it.
        [("fails", "exit 1"), ("hangs", "exec /bin/sleep 20")].map(|(name, script)| {
            let program = place.0.join(name);
            fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
            fs::set_permissions(&program, Permissions::from_mode(0o700)).unwrap();
            program
        })
    }

    /// Has the account use `chmod` from here on.
    fn use_chmod(account: &mut Account, folder: &Folder, chmod: PathBuf) {
        use_folder(account, OwnFolder::new(&folder.0).with_chmod(chmod));
    }

    fn use_folder(account: &mut Account, own: OwnFolder) {
        account.vault = Vault::with(own);
        account.leaving = Leaving::new(REVOKE_TARGET.to_owned(), account.vault.clone());
    }

    /// Lets everybody read a folder and each file that is made in it.
    const INHERITED: [&str; 2] = ["+a", "everyone allow list,search,read,file_inherit"];

    /// Whether `path` has an access list, as `ls` shows it.
    fn has_list(path: &Path) -> bool {
        let _guard = banana_win32::spawn_guard();
        let shown = Command::new("/bin/ls").arg("-lde").arg(path).output();
        let shown = String::from_utf8(shown.unwrap().stdout).unwrap();
        assert!(!shown.is_empty(), "nothing at {path:?}");
        shown.lines().count() > 1
    }

    /// Signs in and out with an access list on the folder that stays there. `with` changes how Banana sees the folder. Gives
    /// whether the file with the key that waits has the list too.
    fn waits_with_list(folder: &Folder, with: impl FnOnce(OwnFolder) -> OwnFolder) -> bool {
        let elsewhere = Folder::new();
        let [fails, _] = broken_chmods(&elsewhere);
        let (mut account, _jobs) = folder.open();
        sign_in(&mut account);
        assert!(run("/bin/chmod", &INHERITED, &folder.keys()));
        let own = OwnFolder::new(&folder.0).with_chmod(fails);
        use_folder(&mut account, with(own));
        account.sign_out(&mut router(), true);
        assert!(has_list(&folder.keys()));
        // However it got there, the key waits in a file of the user's own and is the only thing there.
        assert_eq!(folder.names(), [REVOKE_TARGET]);
        let kept = folder.keys().join(REVOKE_TARGET);
        assert_eq!(fs::read(&kept).unwrap(), KEY.as_bytes());
        let about = fs::metadata(&kept).unwrap();
        assert_eq!((about.mode() & 0o7777, about.nlink()), (0o600, 1));
        let list = has_list(&kept);
        assert!(folder.open().0.leaving.waits(KEY));
        list
    }

    /// Nothing is in `temp`.
    fn is_empty(temp: &Folder) -> bool {
        fs::read_dir(&temp.0).unwrap().next().is_none()
    }

    /// A folder for temporary files as macOS makes it.
    fn temp_folder() -> Folder {
        let temp = Folder::new();
        fs::set_permissions(&temp.0, Permissions::from_mode(0o700)).unwrap();
        temp
    }

    #[test]
    fn a_waiting_key_does_not_inherit_the_access_list_of_its_folder() {
        let (folder, temp) = (Folder::new(), temp_folder());
        let list = waits_with_list(&folder, |own| own.with_temp(temp.0.clone()));
        assert!(!list, "others can read the key");
        assert!(is_empty(&temp));

        // The note about a key that can't be deleted goes the same way. Opening Banana took the list off the folder.
        assert!(run("/bin/chmod", &INHERITED, &folder.keys()));
        let own = OwnFolder::new(&folder.0)
            .with_chmod("/no/chmod".into())
            .with_temp(temp.0.clone());
        Vault::with(own)
            .write_for_sign_out(SIGNED_OUT_TARGET, "", "note")
            .unwrap();
        assert!(has_list(&folder.keys()));
        assert!(!has_list(&folder.keys().join(SIGNED_OUT_TARGET)));

        // The folder that macOS has for this user will do.
        let _guard = banana_win32::spawn_guard();
        let named = Command::new("/usr/bin/getconf")
            .arg("DARWIN_USER_TEMP_DIR")
            .output();
        let named = String::from_utf8(named.unwrap().stdout).unwrap();
        let own = OwnFolder::new(&folder.0).with_temp(named.trim_end().into());
        assert!(own.temp().is_ok(), "{named}");
    }

    /// Signs in with an access list on the folder, which `with` can keep there. Gives whether the key's file has it too.
    fn signs_in_with_list(folder: &Folder, with: impl FnOnce(OwnFolder) -> OwnFolder) -> bool {
        let (mut account, _jobs) = folder.open();
        fs::create_dir(folder.keys()).unwrap();
        assert!(run("/bin/chmod", &INHERITED, &folder.keys()));
        use_folder(&mut account, with(OwnFolder::new(&folder.0)));
        sign_in(&mut account);
        assert_eq!(account.phase, Phase::SignedIn);
        assert_eq!(folder.names(), [KEY_TARGET, STATE_FILE]);
        assert_eq!(fs::read(folder.key()).unwrap(), KEY.as_bytes());
        let about = fs::metadata(folder.key()).unwrap();
        assert_eq!((about.mode() & 0o7777, about.nlink()), (0o600, 1));
        let list = has_list(&folder.key());
        assert_eq!(folder.open().0.phase, Phase::SignedIn);
        list
    }

    #[test]
    fn a_key_that_signs_in_does_not_inherit_the_access_list_of_its_folder() {
        let (folder, temp) = (Folder::new(), temp_folder());
        // This `chmod` only says that the list is gone, which is as if the folder got one right after the real one.
        let list = signs_in_with_list(&folder, |own| {
            own.with_chmod("/usr/bin/true".into())
                .with_temp(temp.0.clone())
                .with_rename(|made, part| {
                    assert!(has_list(part.parent().unwrap()));
                    assert_eq!(fs::metadata(made).unwrap().len(), 0);
                    fs::rename(made, part)
                })
        });
        assert!(!list, "others can read the key");
        assert!(is_empty(&temp));
    }

    #[test]
    fn a_key_that_signs_in_is_kept_when_its_file_cannot_be_moved() {
        let (folder, temp) = (Folder::new(), temp_folder());
        let list = signs_in_with_list(&folder, |own| {
            own.with_temp(temp.0.clone()).with_rename(|made, part| {
                assert_eq!(fs::metadata(made).unwrap().len(), 0);
                // It is made in the folder itself then, which has no list any more.
                assert!(!has_list(part.parent().unwrap()));
                Err(std::io::ErrorKind::CrossesDevices.into())
            })
        });
        assert!(!list, "others can read the key");
        assert!(is_empty(&temp));
    }

    #[test]
    fn no_key_signs_in_when_another_folder_took_the_place_of_its_own() {
        let (folder, temp, programs) = (Folder::new(), temp_folder(), Folder::new());
        let (mut account, _jobs) = folder.open();
        // The other folder is this user's too, and lets everybody read what is made in it.
        let [change, rule] = INHERITED;
        let chmod = programs.0.join("swaps");
        let script = format!(
            "#!/bin/sh\n/bin/mv \"$3\" \"$0.$$\" && /bin/mkdir \"$3\" && /bin/chmod {change} \"{rule}\" \"$3\"\n"
        );
        fs::write(&chmod, script).unwrap();
        fs::set_permissions(&chmod, Permissions::from_mode(0o700)).unwrap();
        let own = OwnFolder::new(&folder.0)
            .with_chmod(chmod)
            .with_temp(temp.0.clone());
        use_folder(&mut account, own);
        sign_in(&mut account);
        assert_eq!(account.phase, Phase::SignedOut);
        assert_eq!(account.problem, Some(Problem::SignInFailed));
        // The key that the site gave waits there to be cancelled, and the list doesn't open it.
        assert_eq!(folder.names(), [REVOKE_TARGET]);
        assert!(has_list(&folder.keys()));
        assert!(!has_list(&folder.keys().join(REVOKE_TARGET)));
        assert!(is_empty(&temp));
        assert!(folder.open().0.leaving.waits(KEY));
    }

    /// Puts another folder of this user's in the place of the one that `part` is in. It lets everybody read what is made there.
    fn swap_folder(part: &Path) {
        let own = part.parent().unwrap();
        fs::rename(own, own.with_extension("before")).unwrap();
        fs::create_dir(own).unwrap();
        assert!(run("/bin/chmod", &INHERITED, own));
    }

    /// Signs in with a `rename` that swaps the folder, so after the last look before the key's file is made. Gives whether the
    /// file with the key that waits has the other folder's access list.
    fn refuses_swapped_folder(rename: fn(&Path, &Path) -> std::io::Result<()>) -> bool {
        let (folder, temp) = (Folder::new(), temp_folder());
        let (mut account, _jobs) = folder.open();
        let own = OwnFolder::new(&folder.0)
            .with_temp(temp.0.clone())
            .with_rename(rename);
        let in_folder = || {
            let files = fs::read_dir(folder.keys()).unwrap();
            let names = files.map(|file| file.unwrap().file_name().into_string().unwrap());
            names.collect::<Vec<_>>()
        };
        let kept = Vault::with(own.clone()).write(KEY_TARGET, "", KEY);
        assert!(kept.is_err(), "the key went into another folder");
        assert!(has_list(&folder.keys()), "the folder was not swapped");
        assert!(in_folder().is_empty(), "{:?}", in_folder());
        assert!(is_empty(&temp));

        use_folder(&mut account, own);
        sign_in(&mut account);
        assert_eq!(account.phase, Phase::SignedOut);
        assert_eq!(account.problem, Some(Problem::SignInFailed));
        // The key that the site gave is not lost, although the folder was swapped for its file too.
        assert_eq!(in_folder(), [REVOKE_TARGET]);
        assert!(is_empty(&temp));
        let list = has_list(&folder.keys().join(REVOKE_TARGET));
        assert!(folder.open().0.leaving.waits(KEY));
        list
    }

    #[test]
    fn no_key_goes_into_a_folder_that_was_swapped_before_its_file_was_moved() {
        let list = refuses_swapped_folder(|made, part| {
            swap_folder(part);
            fs::rename(made, part)
        });
        assert!(!list, "others can read the key");
    }

    #[test]
    fn no_key_goes_into_a_folder_that_was_swapped_when_its_file_cannot_be_moved() {
        let list = refuses_swapped_folder(|_, part| {
            swap_folder(part);
            Err(std::io::ErrorKind::CrossesDevices.into())
        });
        assert!(list, "made in the folder itself");
    }

    #[test]
    fn a_waiting_key_is_kept_when_the_temporary_folder_is_on_another_disk() {
        let (folder, temp) = (Folder::new(), temp_folder());
        let list = waits_with_list(&folder, |own| {
            own.with_temp(temp.0.clone()).with_rename(|made, _| {
                // It has no key in it, also when it can't be moved.
                assert_eq!(fs::metadata(made).unwrap().len(), 0);
                Err(std::io::ErrorKind::CrossesDevices.into())
            })
        });
        assert!(list, "made in the folder itself");
        assert!(is_empty(&temp));
    }

    /// With a real second disk. It takes a folder there in `BANANA_TEST_OTHER_DISK`.
    #[test]
    #[ignore = "needs a second disk"]
    fn a_waiting_key_is_kept_with_a_real_second_disk() {
        let temp = PathBuf::from(std::env::var_os("BANANA_TEST_OTHER_DISK").unwrap());
        let folder = Folder::new();
        let disk = |path: &Path| fs::metadata(path).unwrap().dev();
        assert_ne!(disk(&temp), disk(&folder.0));
        assert!(
            OwnFolder::new(&folder.0)
                .with_temp(temp.clone())
                .temp()
                .is_ok()
        );
        assert!(waits_with_list(&folder, |own| own.with_temp(temp.clone())));
        assert!(fs::read_dir(&temp).unwrap().next().is_none());
    }

    #[test]
    fn a_waiting_key_is_kept_without_a_temporary_folder_that_is_the_users_own() {
        let place = Folder::new();
        let elsewhere = temp_folder();
        let link = place.0.join("link");
        symlink(&elsewhere.0, &link).unwrap();
        // With the slash at the end that macOS puts there.
        let mut slashed = link.clone().into_os_string();
        slashed.push("/");
        let file = place.0.join("file");
        fs::write(&file, "a file").unwrap();
        let shared = place.0.join("shared");
        fs::create_dir(&shared).unwrap();
        fs::set_permissions(&shared, Permissions::from_mode(0o777)).unwrap();
        for temp in [
            link,
            slashed.into(),
            file,
            shared.clone(),
            place.0.join("missing"),
            // It belongs to the system.
            "/usr".into(),
        ] {
            let folder = Folder::new();
            let own = OwnFolder::new(&folder.0).with_temp(temp.clone());
            assert!(own.temp().is_err(), "{temp:?}");
            let list = waits_with_list(&folder, |own| {
                own.with_temp(temp.clone())
                    .with_rename(|made, _| panic!("{made:?} was made"))
            });
            assert!(list, "{temp:?}");
        }
        assert!(is_empty(&elsewhere));
        assert!(fs::read_dir(shared).unwrap().next().is_none());
    }

    #[test]
    fn what_a_banana_that_ended_too_soon_left_in_the_temporary_folder_goes_at_the_next_start() {
        let (folder, temp) = (Folder::new(), temp_folder());
        // Banana ends right before the file is moved.
        let ends = OwnFolder::new(&folder.0)
            .with_temp(temp.0.clone())
            .with_rename(|_, _| panic!("Banana ends here"));
        let ended = std::panic::catch_unwind(|| {
            Vault::with(ends).write_for_sign_out(REVOKE_TARGET, "", KEY)
        });
        assert!(ended.is_err());
        let left: Vec<_> = fs::read_dir(&temp.0)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert_eq!(left.len(), 1);
        let about = fs::metadata(&left[0]).unwrap();
        assert_eq!((about.mode() & 0o7777, about.len()), (0o600, 0));

        // What only looks like it stays.
        let named = |end: &str| temp.0.join(format!("banana-account-key-{end}"));
        fs::write(named("full"), "something").unwrap();
        fs::set_permissions(named("full"), Permissions::from_mode(0o600)).unwrap();
        symlink(&folder.0, named("link")).unwrap();
        fs::create_dir(named("folder")).unwrap();
        for (path, mode) in [
            (temp.0.join("another"), 0o600),
            (named("twice"), 0o600),
            (named("open"), 0o644),
        ] {
            fs::write(&path, "").unwrap();
            fs::set_permissions(&path, Permissions::from_mode(mode)).unwrap();
        }
        fs::hard_link(named("twice"), temp.0.join("second name")).unwrap();
        Vault::with(OwnFolder::new(&folder.0).with_temp(temp.0.clone())).check();
        assert!(!left[0].exists());
        for end in ["full", "link", "folder", "twice", "open"] {
            assert!(fs::symlink_metadata(named(end)).is_ok(), "{end}");
        }
        assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 7);
    }

    #[test]
    fn what_a_sign_out_leaves_does_not_go_where_a_link_took_the_folders_place() {
        // The key that waits to be cancelled, then the note about one that can't be deleted.
        for cancels in [true, false] {
            let (folder, elsewhere, programs) = (Folder::new(), Folder::new(), Folder::new());
            let (mut account, _jobs) = folder.open();
            sign_in(&mut account);
            if !cancels {
                folder.lock();
            }
            let chmod = programs.0.join("swaps");
            let script = format!(
                "#!/bin/sh\n/bin/mv \"$3\" \"$3.old\"\n/bin/ln -s \"{}\" \"$3\"\nexit 1\n",
                elsewhere.0.display()
            );
            fs::write(&chmod, script).unwrap();
            fs::set_permissions(&chmod, Permissions::from_mode(0o700)).unwrap();
            use_chmod(&mut account, &folder, chmod);
            account.sign_out(&mut router(), cancels);
            assert!(fs::symlink_metadata(folder.keys()).unwrap().is_symlink());
            assert!(elsewhere.names().is_empty(), "{:?}", elsewhere.names());
            // This Banana still knows what it could not write down, and that the key's file is not deleted.
            assert_eq!(account.phase, Phase::SignedOut);
            assert_eq!(account.leaving.waits(KEY), cancels);
            assert_eq!(account.problem, Some(Problem::KeyStays));
        }
    }

    #[test]
    fn a_key_that_waits_to_be_cancelled_is_kept_in_a_folder_that_cannot_be_closed() {
        let elsewhere = Folder::new();
        for chmod in broken_chmods(&elsewhere) {
            let folder = Folder::new();
            let (mut account, _jobs) = folder.open();
            sign_in(&mut account);
            use_chmod(&mut account, &folder, chmod.clone());
            account.sign_out(&mut router(), true);
            // The site can't be reached, and Settings says so.
            answer(&mut account, &mut router(), Kind::Revoke, 0, "");
            assert!(sign_out_pending(&mut account));
            assert_eq!(folder.names(), [REVOKE_TARGET], "{chmod:?}");
            let kept = folder.keys().join(REVOKE_TARGET);
            assert_eq!(fs::metadata(kept).unwrap().mode() & 0o7777, 0o600);
            drop(account);

            // Opened again while the site is down, still with that `chmod`. The key goes on waiting.
            let down = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let site = Site {
                base: format!("http://{}", down.local_addr().unwrap()),
                local: true,
            };
            drop(down);
            let (back, answers) = mpsc::channel();
            let mut account = Account::blank(Some(site.clone()), None, Some(&folder.0));
            use_chmod(&mut account, &folder, chmod);
            account.jobs = net::start(site, back, account.leaving.clone());
            account.restore();
            assert_eq!(account.phase, Phase::SignedOut);
            assert!(sign_out_pending(&mut account));
            one_call(&mut account, &answers);
            assert!(account.sign_out_pending);
            assert!(account.leaving.waits(KEY));
            assert_eq!(folder.names(), [REVOKE_TARGET]);
            drop(account);

            // And once more when the site is back.
            let (site, server) = cancelling_site(1, folder.keys().join(REVOKE_TARGET));
            let (mut account, answers) = open_online(&folder, site);
            one_call(&mut account, &answers);
            assert_eq!(server.join().unwrap(), [(KEY.to_owned(), true)]);
            assert!(account.leaving.is_empty() && folder.names().is_empty());
            assert!(!sign_out_pending(&mut account));
        }
    }

    /// The site turns the key down with a 401, and it waits there too.
    #[test]
    fn a_key_that_the_site_turned_down_waits_in_a_folder_that_cannot_be_closed() {
        let elsewhere = Folder::new();
        for chmod in broken_chmods(&elsewhere) {
            let folder = Folder::new();
            let (mut account, _jobs) = folder.open();
            sign_in(&mut account);
            use_chmod(&mut account, &folder, chmod.clone());
            answer(
                &mut account,
                &mut router(),
                Kind::State,
                401,
                DEVICE_REVOKED,
            );
            assert_eq!(account.phase, Phase::SignedOut);
            assert_eq!(folder.names(), [REVOKE_TARGET], "{chmod:?}");
            let kept = folder.keys().join(REVOKE_TARGET);
            assert_eq!(fs::metadata(kept).unwrap().mode() & 0o7777, 0o600);
            // Another 401 is no receipt.
            answer(&mut account, &mut router(), Kind::Revoke, 401, "");
            assert!(sign_out_pending(&mut account));
            drop(account);

            let (mut again, _jobs) = folder.open();
            assert_eq!(again.phase, Phase::SignedOut);
            assert!(again.leaving.waits(KEY));
            assert!(sign_out_pending(&mut again));
            again.leaving.cancelled(KEY);
            answer(&mut again, &mut router(), Kind::Revoke, 200, REVOKED);
            assert!(!sign_out_pending(&mut again));
            assert!(folder.names().is_empty());
        }
    }

    #[test]
    fn a_sign_out_is_noted_and_a_new_key_only_waits_in_a_folder_that_cannot_be_closed() {
        let elsewhere = Folder::new();
        for chmod in broken_chmods(&elsewhere) {
            // The key can't be deleted, so the note has to say that it is signed out.
            let folder = Folder::new();
            let (mut account, _jobs) = folder.open();
            sign_in(&mut account);
            use_chmod(&mut account, &folder, chmod.clone());
            folder.lock();
            account.sign_out(&mut router(), false);
            assert_eq!(folder.names(), [SIGNED_OUT_TARGET, KEY_TARGET], "{chmod:?}");
            folder.opens_signed_out_with_the_notice();

            // Nobody signs in. The key that the site gave is kept only to be cancelled.
            let folder = Folder::new();
            let (mut account, _jobs) = folder.open();
            use_chmod(&mut account, &folder, chmod);
            sign_in(&mut account);
            assert_eq!(account.phase, Phase::SignedOut);
            assert_eq!(account.problem, Some(Problem::SignInFailed));
            assert_eq!(folder.names(), [REVOKE_TARGET]);
            let (again, _jobs) = folder.open();
            assert_eq!(again.phase, Phase::SignedOut);
            assert!(again.leaving.waits(KEY));
        }
    }

    /// The list opens the file whatever its permissions say. The next Banana still reads it, and closes the folder.
    #[test]
    fn a_waiting_key_with_an_inherited_access_list_is_still_read_to_be_cancelled() {
        let elsewhere = Folder::new();
        let [fails, _] = broken_chmods(&elsewhere);
        let folder = Folder::new();
        let (mut account, _jobs) = folder.open();
        sign_in(&mut account);
        assert!(run("/bin/chmod", &INHERITED, &folder.keys()));
        // There is no folder for temporary files, so the file is made in the folder with the list.
        let own = OwnFolder::new(&folder.0).with_chmod(fails);
        use_folder(&mut account, own.with_temp("/nowhere".into()));
        account.sign_out(&mut router(), true);
        let kept = folder.keys().join(REVOKE_TARGET);
        assert!(has_list(&kept));
        // Without any permission its user can read it only because of the list.
        fs::set_permissions(&kept, Permissions::from_mode(0o000)).unwrap();
        assert_eq!(fs::read(&kept).unwrap(), KEY.as_bytes());
        fs::set_permissions(&kept, Permissions::from_mode(0o600)).unwrap();
        let (again, _jobs) = folder.open();
        assert!(again.leaving.waits(KEY));
    }

    #[test]
    fn a_link_in_place_of_the_folder_is_not_followed() {
        let folder = Folder::new();
        let elsewhere = Folder::new();
        elsewhere.vault().write(KEY_TARGET, "", "planted").unwrap();
        fs::set_permissions(elsewhere.keys(), Permissions::from_mode(0o755)).unwrap();
        symlink(elsewhere.keys(), folder.keys()).unwrap();
        assert_eq!(folder.read(), None);
        signs_nobody_in(&folder);
        assert!(folder.vault().delete(KEY_TARGET).is_err());
        assert!(fs::symlink_metadata(folder.keys()).unwrap().is_symlink());
        assert_eq!(fs::read(elsewhere.key()).unwrap(), b"planted");
        assert_eq!(elsewhere.names(), [KEY_TARGET]);
        let mode = fs::metadata(elsewhere.keys()).unwrap().mode();
        assert_eq!(mode & 0o7777, 0o755);
    }

    #[test]
    fn the_folder_is_there_and_closed_before_the_browser_opens_and_not_without_a_sign_in() {
        let folder = Folder::new();
        let (mut account, jobs) = folder.open();
        assert!(!folder.keys().exists());
        account.page(PageRequest::SignIn, &mut router());
        assert!(matches!(jobs.try_recv(), Ok(net::Job::SignIn { .. })));
        assert_eq!(fs::metadata(folder.keys()).unwrap().mode() & 0o7777, 0o700);
        // A start puts right what somebody changed in between.
        fs::set_permissions(folder.keys(), Permissions::from_mode(0o755)).unwrap();
        drop(folder.open());
        assert_eq!(fs::metadata(folder.keys()).unwrap().mode() & 0o7777, 0o700);
    }

    /// A whole sign-in, with a website of its own and `tmutil` as a program that takes a second to leave the folder out, or to
    /// refuse it. Gives what `tmutil` had done when the key came to the core.
    fn sign_in_with_time_machine(folder: &Folder, refuses: bool) -> (Account, String) {
        let elsewhere = Folder::new();
        let tmutil = elsewhere.0.join("tmutil");
        let end = if refuses { "exit 1" } else { "exit 0" };
        let script = format!(
            r#"#!/bin/sh
case "$1" in
addexclusion) /bin/sleep 1; echo "tried $2" >> "$0.done"; {end} ;;
esac
if [ -e "$0.done" ] && [ {refuses} = false ]; then echo "[Excluded]  $2"; else echo "[Included]  $2"; fi
"#
        );
        fs::write(&tmutil, script).unwrap();
        fs::set_permissions(&tmutil, Permissions::from_mode(0o700)).unwrap();

        let website = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = website.local_addr().unwrap().port();
        thread::spawn(move || {
            let (mut stream, _) = website.accept().unwrap();
            let (mut asked, mut chunk) = (Vec::new(), [0; 1024]);
            while !asked.ends_with(b"}") {
                match stream.read(&mut chunk).unwrap() {
                    0 => break,
                    n => asked.extend_from_slice(&chunk[..n]),
                }
            }
            let answer = format!(r#"{{"token":"{KEY}","handle":"ana","name":"Ana"}}"#);
            let head = "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length:";
            let _ = write!(stream, "{head} {}\r\n\r\n{answer}", answer.len());
        });
        let site = Site {
            base: format!("http://127.0.0.1:{port}"),
            local: true,
        };
        let (back, news) = mpsc::channel();
        let mut account = Account::blank(Some(site.clone()), None, Some(&folder.0));
        account.vault = Vault::with(OwnFolder::new(&folder.0).with_tmutil(tmutil.clone()));
        account.leaving = Leaving::new(REVOKE_TARGET.to_owned(), account.vault.clone());
        account.jobs = net::start(site, back, account.leaving.clone());
        let mut router = router();
        let pressed = Instant::now();
        account.page(PageRequest::SignIn, &mut router);
        assert!(
            pressed.elapsed() < Duration::from_secs(1),
            "the core waited"
        );
        let next = || match news.recv_timeout(Duration::from_secs(30)).unwrap() {
            CoreMsg::Account(AccountMsg::Net(done)) => done,
            _ => panic!("not from the account"),
        };
        let Done::Connect { url, .. } = next() else {
            panic!("no address");
        };
        let part = |name: &str| {
            let (_, rest) = url.split_once(name).unwrap();
            rest.split('&').next().unwrap().to_owned()
        };
        let mut browser = TcpStream::connect(format!("127.0.0.1:{}", part("&port="))).unwrap();
        let state = part("&state=");
        write!(browser, "GET /done?code=abc&state={state} HTTP/1.1\r\n\r\n").unwrap();
        let done = next();
        assert!(matches!(done, Done::SignedIn { .. }));
        assert!(!folder.key().exists());
        let tried = fs::read_to_string(tmutil.with_added_extension("done")).unwrap_or_default();
        account.done(done, &mut router);
        // The core has asked again, and the program goes away with its folder.
        account.vault.prepare_and_wait();
        (account, tried)
    }

    #[test]
    fn the_first_key_is_saved_only_after_time_machine_was_told() {
        for refuses in [false, true] {
            let folder = Folder::new();
            let (account, tried) = sign_in_with_time_machine(&folder, refuses);
            let place = fs::canonicalize(folder.keys()).unwrap();
            let line = format!("tried {}", place.display());
            assert!(tried.lines().any(|tried| tried == line), "{tried:?}");
            // A Time Machine that refuses keeps nobody out.
            assert_eq!(account.phase, Phase::SignedIn, "{refuses}");
            assert_eq!(folder.read().as_deref(), Some(KEY));
        }
    }

    #[test]
    fn a_key_beside_the_folder_signs_nobody_in_and_stays() {
        let folder = Folder::new();
        for name in [KEY_TARGET, REVOKE_TARGET] {
            let file = folder.0.join(name);
            fs::write(&file, "bk_old").unwrap();
            fs::set_permissions(&file, Permissions::from_mode(0o600)).unwrap();
        }
        let (account, _jobs) = folder.open();
        assert_eq!(account.phase, Phase::SignedOut);
        assert!(account.leaving.is_empty());
        assert_eq!(folder.names(), [REVOKE_TARGET, KEY_TARGET]);
    }

    #[test]
    fn a_new_key_takes_the_place_of_the_old_one_in_one_step() {
        let folder = Folder::new();
        let vault = folder.vault();
        vault.write(KEY_TARGET, "", "old").unwrap();
        let old = fs::File::open(folder.key()).unwrap();
        // Left by a Banana that ended while it wrote, and open to all.
        let part = folder.keys().join(format!("{KEY_TARGET}.part"));
        fs::write(&part, "half").unwrap();
        fs::set_permissions(&part, Permissions::from_mode(0o644)).unwrap();
        vault.write(KEY_TARGET, "", KEY).unwrap();
        assert_eq!(folder.read().as_deref(), Some(KEY));
        assert_eq!(fs::metadata(folder.key()).unwrap().mode() & 0o7777, 0o600);
        assert_eq!(folder.names(), [KEY_TARGET]);
        // The old file was not written over: a crash in the middle leaves a whole key, the old one or the new one.
        assert_ne!(
            old.metadata().unwrap().ino(),
            fs::metadata(folder.key()).unwrap().ino()
        );
        assert_eq!(std::io::read_to_string(old).unwrap(), "old");

        // What a Banana that ended while it wrote has left goes at the next start too.
        fs::write(&part, "half").unwrap();
        assert_eq!(folder.read().as_deref(), Some(KEY));
        assert_eq!(folder.names(), [KEY_TARGET]);
    }

    fn save_with_link(name: &str) {
        let folder = Folder::new();
        let elsewhere = Folder::new();
        let theirs = elsewhere.0.join("theirs");
        fs::write(&theirs, "theirs").unwrap();
        fs::set_permissions(&theirs, Permissions::from_mode(0o755)).unwrap();
        let (mut account, _jobs) = folder.open();
        sign_in(&mut account);
        let file = folder.0.join(STATE_FILE);
        let _ = fs::remove_file(&file);
        symlink(&theirs, folder.0.join(name)).unwrap();
        account.dirty = true;
        account.save(Instant::now(), true);

        assert_eq!(fs::read(&theirs).unwrap(), b"theirs");
        assert_eq!(fs::metadata(&theirs).unwrap().mode() & 0o7777, 0o755);
        let saved = fs::symlink_metadata(&file).unwrap();
        assert!(saved.is_file());
        assert_eq!(saved.mode() & 0o7777, 0o600);
        assert_eq!(folder.names(), [KEY_TARGET, STATE_FILE]);
        assert_eq!(folder.open().0.saved.handle, "ana");
    }

    #[test]
    fn saving_account_state_replaces_a_link_at_the_final_name() {
        save_with_link("account.json");
    }

    #[test]
    fn saving_account_state_replaces_a_link_at_the_temporary_name() {
        save_with_link("account.json.part");
    }

    #[test]
    fn a_link_in_place_of_the_key_is_not_followed() {
        let folder = Folder::new();
        let elsewhere = Folder::new();
        elsewhere.vault().write(KEY_TARGET, "", "planted").unwrap();
        fs::create_dir(folder.keys()).unwrap();
        symlink(elsewhere.key(), folder.key()).unwrap();
        assert_eq!(folder.read(), None);
        assert_eq!(folder.open().0.phase, Phase::SignedOut);
        // A new sign-in replaces the link, and a sign-out deletes one. What it led to stays as it was.
        folder.vault().write(KEY_TARGET, "", KEY).unwrap();
        assert_eq!(folder.read().as_deref(), Some(KEY));
        fs::remove_file(folder.key()).unwrap();
        symlink(elsewhere.key(), folder.key()).unwrap();
        folder.vault().delete(KEY_TARGET).unwrap();
        assert!(folder.names().is_empty());
        assert_eq!(elsewhere.read().as_deref(), Some("planted"));
    }

    #[test]
    fn a_key_that_others_can_reach_is_not_used() {
        let folder = Folder::new();
        folder.vault().write(KEY_TARGET, "", KEY).unwrap();
        for mode in [0o640, 0o604, 0o620, 0o602, 0o610, 0o601, 0o644] {
            fs::set_permissions(folder.key(), Permissions::from_mode(mode)).unwrap();
            assert_eq!(folder.read(), None, "{mode:o}");
            assert_eq!(folder.open().0.phase, Phase::SignedOut);
        }
        fs::set_permissions(folder.key(), Permissions::from_mode(0o600)).unwrap();
        assert_eq!(folder.read().as_deref(), Some(KEY));
        // A second name for the file is a second way to it.
        fs::hard_link(folder.key(), folder.0.join("other")).unwrap();
        assert_eq!(folder.read(), None);
        fs::remove_file(folder.0.join("other")).unwrap();

        // Nobody can make a file of another user in a test, so the owner is asked about on its own.
        let file = fs::metadata(folder.key()).unwrap();
        let me = vault::user().unwrap();
        assert_eq!(file.uid(), me);
        assert!(vault::is_private(&file, me));
        assert!(!vault::is_private(&file, me + 1));
    }

    /// A site on this PC that says yes to `calls` calls, each to cancel a key. Gives each call's key, and whether `file` was
    /// still there when the call came.
    fn cancelling_site(
        calls: usize,
        file: PathBuf,
    ) -> (Site, thread::JoinHandle<Vec<(String, bool)>>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let site = Site {
            base: format!("http://127.0.0.1:{port}"),
            local: true,
        };
        let server = thread::spawn(move || {
            (0..calls)
                .map(|_| {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut request = Vec::new();
                    let mut byte = [0];
                    while !request.ends_with(b"\r\n\r\n") {
                        stream.read_exact(&mut byte).unwrap();
                        request.push(byte[0]);
                    }
                    let request = String::from_utf8(request).unwrap();
                    assert!(
                        request.starts_with("POST /api/v1/device/revoke "),
                        "{request}"
                    );
                    let key = request
                        .lines()
                        .find_map(|line| line.split_once("Bearer ").map(|(_, key)| key.to_owned()))
                        .unwrap();
                    let there = file.exists();
                    let mut body = [0; 2];
                    stream.read_exact(&mut body).unwrap();
                    let reply =
                        REVOKED_HTTP.replace("200 OK\r\n", "200 OK\r\nConnection: close\r\n");
                    stream.write_all(reply.as_bytes()).unwrap();
                    (key, there)
                })
                .collect()
        });
        (site, server)
    }

    /// Banana opened with this folder and a thread that makes its calls to `site`.
    fn open_online(folder: &Folder, site: Site) -> (Account, mpsc::Receiver<CoreMsg>) {
        let (back, answers) = mpsc::channel();
        let mut account = Account::blank(Some(site), None, Some(&folder.0));
        account.jobs = net::start(account.site.clone().unwrap(), back, account.leaving.clone());
        account.restore();
        (account, answers)
    }

    /// Makes the next call that is due and takes in its answer.
    fn one_call(account: &mut Account, answers: &mpsc::Receiver<CoreMsg>) {
        account.step(&mut router(), Instant::now());
        let answer = answers.recv_timeout(Duration::from_secs(30)).unwrap();
        let CoreMsg::Account(AccountMsg::Net(done)) = answer else {
            panic!("not an answer");
        };
        account.done(done, &mut router());
    }

    fn open_to_all(path: &Path) {
        fs::set_permissions(path, Permissions::from_mode(0o644)).unwrap();
    }

    #[test]
    fn a_key_in_a_file_that_others_can_open_is_cancelled_and_only_then_deleted() {
        let folder = Folder::new();
        folder.vault().write(KEY_TARGET, "", KEY).unwrap();
        open_to_all(&folder.key());
        let (site, server) = cancelling_site(1, folder.key());
        let (mut account, answers) = open_online(&folder, site);
        assert_eq!(account.phase, Phase::SignedOut);
        assert!(account.token.is_none());
        assert!(
            folder.key().exists(),
            "not before the site has cancelled it"
        );
        one_call(&mut account, &answers);
        assert_eq!(server.join().unwrap(), [(KEY.to_owned(), true)]);
        assert!(folder.names().is_empty(), "{:?}", folder.names());
        assert_eq!(account.phase, Phase::SignedOut);
        assert!(account.token.is_none());
        assert_eq!(account.problem, None);
    }

    #[test]
    fn while_the_site_cannot_be_reached_an_open_key_file_stays_and_signs_nobody_in() {
        let folder = Folder::new();
        folder.vault().write(KEY_TARGET, "", KEY).unwrap();
        open_to_all(&folder.key());
        // Nothing listens there any more.
        let gone = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = gone.local_addr().unwrap().port();
        drop(gone);
        let site = Site {
            base: format!("http://127.0.0.1:{port}"),
            local: true,
        };
        let (mut account, answers) = open_online(&folder, site);
        one_call(&mut account, &answers);
        assert!(folder.key().exists());
        assert_eq!(account.phase, Phase::SignedOut);
        assert!(account.token.is_none());
        let status = account.take_status().unwrap();
        assert!(status.contains(r#""problem":"keyOpen""#), "{status}");
        assert!(!status.contains(KEY));
        // Even when the file is private again, the key stays signed out: it waits to be cancelled.
        fs::set_permissions(folder.key(), Permissions::from_mode(0o600)).unwrap();
        let (again, _jobs) = folder.open();
        assert_eq!(again.phase, Phase::SignedOut);
        assert!(again.leaving.waits(KEY));
    }

    #[test]
    fn an_open_key_file_is_tried_again_at_the_next_start() {
        let folder = Folder::new();
        folder.vault().write(KEY_TARGET, "", KEY).unwrap();
        open_to_all(&folder.key());
        // A start that reaches nobody, then one that reaches the site.
        drop(folder.open());
        let (site, server) = cancelling_site(1, folder.key());
        let (mut account, answers) = open_online(&folder, site);
        assert_eq!(account.phase, Phase::SignedOut);
        one_call(&mut account, &answers);
        assert_eq!(server.join().unwrap(), [(KEY.to_owned(), true)]);
        assert!(folder.names().is_empty(), "{:?}", folder.names());
    }

    #[test]
    fn every_key_in_an_open_file_of_waiting_keys_is_cancelled() {
        let folder = Folder::new();
        folder
            .vault()
            .write(REVOKE_TARGET, "", "bk_one\nbk_two\nbk_three")
            .unwrap();
        let file = folder.keys().join(REVOKE_TARGET);
        open_to_all(&file);
        let (site, server) = cancelling_site(3, file.clone());
        let (mut account, answers) = open_online(&folder, site);
        assert!(account.token.is_none());
        for _ in 0..3 {
            one_call(&mut account, &answers);
        }
        let calls = server.join().unwrap();
        let keys: Vec<&str> = calls.iter().map(|(key, _)| key.as_str()).collect();
        assert_eq!(keys, ["bk_one", "bk_two", "bk_three"]);
        assert!(calls[0].1, "not before the site has cancelled one");
        assert!(folder.names().is_empty(), "{:?}", folder.names());
        assert_eq!(account.problem, None);
    }

    #[test]
    fn an_open_key_file_that_cannot_be_deleted_is_told_after_the_key_is_cancelled() {
        let folder = Folder::new();
        folder.vault().write(KEY_TARGET, "", KEY).unwrap();
        open_to_all(&folder.key());
        folder.lock_keys();
        let (site, server) = cancelling_site(1, folder.key());
        let (mut account, answers) = open_online(&folder, site);
        one_call(&mut account, &answers);
        assert_eq!(server.join().unwrap(), [(KEY.to_owned(), true)]);
        assert!(folder.key().exists());
        assert!(account.token.is_none());
        let status = account.take_status().unwrap();
        assert!(status.contains(r#""problem":"keyOpen""#), "{status}");
    }

    #[test]
    fn a_link_to_an_open_file_is_neither_used_nor_touched() {
        let folder = Folder::new();
        let elsewhere = Folder::new();
        elsewhere.vault().write(KEY_TARGET, "", "planted").unwrap();
        open_to_all(&elsewhere.key());
        fs::create_dir(folder.keys()).unwrap();
        symlink(elsewhere.key(), folder.key()).unwrap();
        let (mut account, jobs) = folder.open();
        assert!(account.token.is_none() && account.leaving.is_empty());
        account.step(&mut router(), Instant::now());
        assert!(jobs.try_recv().is_err());
        assert!(fs::symlink_metadata(folder.key()).unwrap().is_symlink());
        assert_eq!(fs::read(elsewhere.key()).unwrap(), b"planted");
    }

    #[test]
    fn something_else_in_place_of_the_key_neither_counts_nor_holds_banana_up() {
        let folder = Folder::new();
        fs::create_dir(folder.keys()).unwrap();
        assert!(run("/usr/bin/mkfifo", &["-m", "600"], &folder.key()));
        assert_eq!(folder.read(), None);
        fs::remove_file(folder.key()).unwrap();
        fs::create_dir(folder.key()).unwrap();
        assert_eq!(folder.read(), None);
        assert!(folder.vault().write(KEY_TARGET, "", KEY).is_err());
        assert_eq!(folder.names(), [KEY_TARGET]);
        fs::remove_dir(folder.key()).unwrap();
        for text in [
            String::new(),
            "two words".to_owned(),
            "k".repeat(513),
            "k".repeat(5000),
        ] {
            folder.vault().write(KEY_TARGET, "", &text).unwrap();
            assert_eq!(folder.read(), None);
        }
    }

    #[test]
    fn a_sign_out_deletes_the_key() {
        let folder = Folder::new();
        let (mut account, _jobs) = folder.open();
        sign_in(&mut account);
        account.sign_out(&mut router(), true);
        assert!(!folder.key().exists());
        assert_eq!(account.problem, None);
        // Kept until the site has cancelled it, so a quit does not lose it.
        assert_eq!(folder.names(), [REVOKE_TARGET]);
        let (mut again, _jobs) = folder.open();
        assert_eq!(again.phase, Phase::SignedOut);
        assert!(again.leaving.waits(KEY));
        assert!(sign_out_pending(&mut again));
        let now = Instant::now();
        again.leaving.cancelled(KEY);
        again.answer(Kind::Revoke, 200, REVOKED, None, &mut router(), now);
        assert!(!sign_out_pending(&mut again));
        assert!(folder.names().is_empty());
    }

    #[test]
    fn a_sign_out_deletes_the_key_also_when_the_folder_was_made_read_only() {
        let folder = Folder::new();
        let (mut account, _jobs) = folder.open();
        sign_in(&mut account);
        fs::set_permissions(folder.keys(), Permissions::from_mode(0o500)).unwrap();
        // The site made it, so no key is saved that would put the folder right first.
        account.sign_out(&mut router(), false);
        assert!(!folder.key().exists(), "not only emptied");
        assert_eq!(account.problem, None);
        folder.opens_signed_out_and_clean();
    }

    #[test]
    fn a_key_that_cannot_be_deleted_is_told_and_does_not_sign_in_again() {
        let folder = Folder::new();
        let (mut account, _jobs) = folder.open();
        sign_in(&mut account);
        folder.lock();
        account.sign_out(&mut router(), true);
        assert!(folder.key().exists());
        assert!(
            account
                .take_status()
                .unwrap()
                .contains(r#""problem":"keyStays""#)
        );
        // A site that does not answer is not the bigger news.
        account.failed(Instant::now());
        assert_eq!(account.problem, Some(Problem::KeyStays));

        let (mut again, _jobs) = folder.open();
        assert_eq!(again.phase, Phase::SignedOut);
        assert_eq!(again.problem, Some(Problem::KeyStays));
        assert!(again.token.is_none());
        folder.unlock();
        sign_in(&mut again);
        assert_eq!(again.problem, None);

        // In a folder that lets nothing be deleted the file is emptied.
        folder.lock_keys();
        folder.vault().delete(KEY_TARGET).unwrap();
        assert_eq!(fs::metadata(folder.key()).unwrap().len(), 0);
        assert_eq!(folder.read(), None);
    }

    #[test]
    fn a_sign_out_is_remembered_as_long_as_the_key_stays_also_once_the_site_cancelled_it() {
        let folder = Folder::new();
        let (mut account, _jobs) = folder.open();
        sign_in(&mut account);
        folder.lock();
        let mut router = router();
        account.sign_out(&mut router, true);
        assert_eq!(
            folder.names(),
            [REVOKE_TARGET, SIGNED_OUT_TARGET, KEY_TARGET]
        );
        account.leaving.cancelled(&account.leaving.first().unwrap());
        answer(&mut account, &mut router, Kind::Revoke, 200, REVOKED);
        assert_eq!(folder.names(), [SIGNED_OUT_TARGET, KEY_TARGET]);
        assert_eq!(account.problem, Some(Problem::KeyStays));
        let note = folder.keys().join(SIGNED_OUT_TARGET);
        assert!(!fs::read_to_string(&note).unwrap().contains(KEY));
        assert_eq!(fs::metadata(&note).unwrap().mode() & 0o7777, 0o600);

        // The site has said yes, so no start asks it again, however many there are.
        for _ in 0..3 {
            folder.opens_signed_out_with_the_notice();
        }
        folder.unlock();
        folder.opens_signed_out_and_clean();
        folder.opens_signed_out_and_clean();
    }

    #[test]
    fn a_sign_out_that_the_site_made_is_remembered_and_does_not_hide_the_key_that_stays() {
        let folder = Folder::new();
        let (mut account, _jobs) = folder.open();
        let mut router = router();
        sign_in(&mut account);
        folder.lock();
        answer(&mut account, &mut router, Kind::State, 401, DEVICE_REVOKED);
        assert_eq!(account.phase, Phase::SignedOut);
        assert_eq!(account.problem, Some(Problem::KeyStays));
        assert!(account.leaving.waits(KEY));
        let (mut again, _jobs) = folder.open();
        assert_eq!(again.problem, Some(Problem::KeyStays));
        assert!(again.leaving.waits(KEY));
        again.leaving.cancelled(KEY);
        answer(&mut again, &mut router, Kind::Revoke, 200, REVOKED);
        folder.opens_signed_out_with_the_notice();
        folder.unlock();
        folder.opens_signed_out_and_clean();

        // Without a lock the key goes, and who signed out is the news.
        let (mut account, _jobs) = folder.open();
        sign_in(&mut account);
        answer(&mut account, &mut router, Kind::State, 401, DEVICE_REVOKED);
        assert_eq!(account.problem, Some(Problem::SignedOutOnSite));
        assert!(account.leaving.waits(KEY));
        account.leaving.cancelled(KEY);
        answer(&mut account, &mut router, Kind::Revoke, 200, REVOKED);
        assert_eq!(account.problem, Some(Problem::SignedOutOnSite));
        folder.opens_signed_out_and_clean();
    }

    #[test]
    fn all_nine_pending_cancellations_fit_in_the_vault_after_a_restart() {
        let folder = Folder::new();
        let (account, _jobs) = folder.open();
        for n in 0..9 {
            account.leaving.add(key(&n.to_string().repeat(512)));
        }
        let (again, _jobs) = folder.open();
        assert_eq!(again.leaving.all().len(), 9);
        assert_eq!(again.leaving.all(), account.leaving.all());
        assert_eq!(
            fs::metadata(folder.keys().join(REVOKE_TARGET))
                .unwrap()
                .mode()
                & 0o7777,
            0o600
        );
    }

    #[test]
    fn a_second_sign_out_is_remembered_while_the_first_still_waits_for_the_site() {
        let folder = Folder::new();
        let (mut account, _jobs) = folder.open();
        let mut router = router();
        sign_in(&mut account);
        account.sign_out(&mut router, true);
        sign_in_with(&mut account, "bk_second");
        folder.lock();
        account.sign_out(&mut router, true);

        // Both cancellations survived the restart, in order.
        let (mut again, _jobs) = folder.open();
        assert_eq!(again.leaving.all(), [key(KEY), key("bk_second")]);
        assert_eq!(again.phase, Phase::SignedOut);
        assert_eq!(again.problem, Some(Problem::KeyStays));
        again.leaving.cancelled(KEY);
        assert_eq!(folder.open().0.leaving.all(), [key("bk_second")]);
        again.leaving.cancelled("bk_second");
        answer(&mut again, &mut router, Kind::Revoke, 200, REVOKED);
        folder.opens_signed_out_with_the_notice();
        folder.unlock();
        folder.opens_signed_out_and_clean();
    }

    #[test]
    fn a_new_sign_in_clears_the_old_sign_out_and_an_old_one_never_ends_a_new_account() {
        let folder = Folder::new();
        let (mut account, _jobs) = folder.open();
        let mut router = router();
        sign_in(&mut account);
        folder.lock();
        account.sign_out(&mut router, true);
        account.leaving.cancelled(&account.leaving.first().unwrap());
        answer(&mut account, &mut router, Kind::Revoke, 200, REVOKED);
        let old = folder.vault().read(SIGNED_OUT_TARGET).unwrap();

        // The locked file is in the way of a new key. Its notice says what to do; "try again" would not help.
        sign_in_with(&mut account, "bk_second");
        assert_eq!(account.phase, Phase::SignedOut);
        assert_eq!(account.problem, Some(Problem::KeyStays));
        account.leaving.cancelled(&account.leaving.first().unwrap());
        answer(&mut account, &mut router, Kind::Revoke, 200, REVOKED);
        folder.opens_signed_out_with_the_notice();

        folder.unlock();
        sign_in_with(&mut account, "bk_third");
        assert_eq!(account.phase, Phase::SignedIn);
        assert_eq!(account.problem, None);
        assert_eq!(folder.names(), [KEY_TARGET, STATE_FILE]);
        // As when Banana ended before it could delete the old note.
        folder.vault().write(SIGNED_OUT_TARGET, "", &old).unwrap();
        let (again, _jobs) = folder.open();
        assert_eq!(again.phase, Phase::SignedIn);
        assert_eq!(again.problem, None);
        assert_eq!(folder.read().as_deref(), Some("bk_third"));
        assert_eq!(folder.names(), [KEY_TARGET, STATE_FILE]);
    }

    #[test]
    fn a_cancelled_sign_in_brings_the_notice_back_unless_the_key_can_go_now() {
        let folder = Folder::new();
        let (mut account, _jobs) = folder.open();
        let mut router = router();
        sign_in(&mut account);
        folder.lock();
        account.sign_out(&mut router, false);
        account.page(PageRequest::SignIn, &mut router);
        account.page(PageRequest::Cancel, &mut router);
        assert_eq!(account.problem, Some(Problem::KeyStays));
        folder.opens_signed_out_with_the_notice();

        folder.unlock();
        account.page(PageRequest::SignIn, &mut router);
        account.page(PageRequest::Cancel, &mut router);
        assert_eq!(account.problem, None);
        folder.opens_signed_out_and_clean();
    }

    #[test]
    fn a_signed_out_key_that_cannot_be_read_now_does_not_come_back_later() {
        let folder = Folder::new();
        let (mut account, _jobs) = folder.open();
        sign_in(&mut account);
        fs::set_permissions(folder.key(), Permissions::from_mode(0o644)).unwrap();
        folder.lock();
        account.sign_out(&mut router(), false);
        folder.opens_signed_out_with_the_notice();
        folder.unlock();
        fs::set_permissions(folder.key(), Permissions::from_mode(0o600)).unwrap();
        folder.opens_signed_out_and_clean();
    }

    fn sign_out_with_hard_link(part: bool) {
        let folder = Folder::new();
        let elsewhere = Folder::new();
        let (mut account, _jobs) = folder.open();
        sign_in(&mut account);
        let theirs = elsewhere.0.join("theirs");
        fs::write(&theirs, "theirs").unwrap();
        fs::set_permissions(&theirs, Permissions::from_mode(0o600)).unwrap();
        let path = if part {
            folder.key().with_added_extension("part")
        } else {
            fs::remove_file(folder.key()).unwrap();
            folder.key()
        };
        fs::hard_link(&theirs, path).unwrap();
        folder.lock_keys();
        account.sign_out(&mut router(), true);
        assert_eq!(fs::read(&theirs).unwrap(), b"theirs");
        assert_eq!(fs::metadata(&theirs).unwrap().mode() & 0o7777, 0o600);
        assert_eq!(account.problem, Some(Problem::KeyStays));
    }

    #[test]
    fn sign_out_does_not_empty_a_hard_link_at_the_key() {
        sign_out_with_hard_link(false);
    }

    #[test]
    fn sign_out_does_not_empty_a_hard_link_at_the_partial_key() {
        sign_out_with_hard_link(true);
    }

    #[test]
    fn sign_out_does_not_empty_a_file_open_to_others() {
        let folder = Folder::new();
        fs::create_dir(folder.keys()).unwrap();
        fs::write(folder.key(), "theirs").unwrap();
        fs::set_permissions(folder.key(), Permissions::from_mode(0o644)).unwrap();
        folder.lock_keys();
        assert!(folder.vault().delete(KEY_TARGET).is_err());
        assert_eq!(fs::read(folder.key()).unwrap(), b"theirs");
    }

    #[test]
    fn sign_out_warns_when_neither_the_key_nor_the_folder_is_writable() {
        let folder = Folder::new();
        let (mut account, _jobs) = folder.open();
        sign_in(&mut account);
        fs::set_permissions(folder.key(), Permissions::from_mode(0o400)).unwrap();
        folder.lock_keys();
        account.sign_out(&mut router(), true);
        account.failed(Instant::now());
        assert_eq!(account.phase, Phase::SignedOut);
        let status = account.take_status().unwrap();
        let (again, _jobs) = folder.open();
        assert!(again.phase == Phase::SignedOut || status.contains(r#""problem":"keyStays""#));
    }

    /// The one way out that is not remembered: with the folder closed too, nothing can be written down anywhere in it.
    #[test]
    fn with_no_place_to_note_a_sign_out_the_next_start_learns_it_from_the_site() {
        let folder = Folder::new();
        let (mut account, _jobs) = folder.open();
        let mut router = router();
        sign_in(&mut account);
        folder.lock();
        fs::set_permissions(&folder.0, Permissions::from_mode(0o500)).unwrap();
        folder.lock_keys();
        account.sign_out(&mut router, true);
        assert_eq!(account.problem, Some(Problem::KeyStays));
        assert_eq!(folder.names(), [KEY_TARGET, STATE_FILE]);

        let (mut again, _jobs) = folder.open();
        assert_eq!(again.phase, Phase::SignedIn);
        answer(&mut again, &mut router, Kind::State, 401, DEVICE_REVOKED);
        assert_eq!(again.phase, Phase::SignedOut);
        assert_eq!(again.problem, Some(Problem::KeyStays));
    }

    /// A website like the real one, and calls for it that would end at a port where nobody listens.
    fn website() -> (Site, ureq::Agent) {
        let site = Site::public("https://banana.example").unwrap();
        let nobody = ureq::Proxy::new("http://127.0.0.1:1").unwrap();
        let agent = net::agent_with(&site, Duration::from_secs(1), Some(nobody));
        (site, agent)
    }

    #[test]
    fn a_sign_in_opens_the_website_and_calls_this_computer_a_mac() {
        let fake = FakeOpen::new("account-sign-in");
        fake.takes_the_place();
        let (site, agent) = website();
        let (back, news) = mpsc::channel();
        let cancel = AtomicBool::new(false);
        let (asked, done) = thread::scope(|scope| {
            // Nobody answers the sign-in. It ends once the browser was asked, or was not for ten seconds.
            let asked = scope.spawn(|| {
                let asked = fake.asked();
                cancel.store(true, Ordering::SeqCst);
                asked
            });
            let done = net::sign_in(&agent, &site, &back, 3, &cancel);
            (asked.join().unwrap(), done)
        });
        assert!(matches!(done, Done::SignInFailed { attempt: 3 }));
        let Ok(CoreMsg::Account(AccountMsg::Net(Done::Connect { url, .. }))) = news.try_recv()
        else {
            panic!("no address");
        };
        assert_eq!(asked, format!("1\n{url}\n"));
        let start = "https://banana.example/connect?client=banana-desktop&challenge=";
        assert!(
            url.starts_with(start) && url.ends_with("&device=Mac"),
            "{url}"
        );
    }

    #[test]
    fn a_sign_in_that_opens_no_browser_ends_at_once() {
        let (site, agent) = website();
        let (back, _news) = mpsc::channel();
        // One that went on would wait ten minutes for the browser.
        let cancel = Arc::new(AtomicBool::new(false));
        let later = Arc::clone(&cancel);
        thread::spawn(move || {
            thread::sleep(Duration::from_secs(10));
            later.store(true, Ordering::SeqCst);
        });
        let done = net::sign_in(&agent, &site, &back, 3, &cancel);
        assert!(matches!(done, Done::SignInFailed { attempt: 3 }));
        assert!(!cancel.load(Ordering::SeqCst), "it waited");
    }

    #[test]
    fn a_person_and_the_friends_open_on_the_website() {
        for (person, page) in [(Some("ana"), "u/ana"), (None, "friends")] {
            let fake = FakeOpen::new("account-pages");
            fake.takes_the_place();
            let (mut account, _jobs) = signed_in();
            account.site = Some(website().0);
            let open = PageRequest::Open(person.map(str::to_owned));
            account.page(open, &mut router());
            assert_eq!(fake.asked(), format!("1\nhttps://banana.example/{page}\n"));
            // Only a test build tells the page.
            assert_eq!(account.opened, None);
        }
    }

    /// Someone signed in, with a like and a play that wait, and `site` on this Mac.
    fn with_news_for(site: &TcpListener, folder: &Folder) -> Account {
        let (mut account, _jobs) = folder.open();
        let port = site.local_addr().unwrap().port();
        account.site = Site::local(&format!("http://localhost:{port}"));
        sign_in(&mut account);
        let song = Song::new("Title", "Artist", None, Some(200_000), Source::Pc, None).unwrap();
        let like = account
            .saved
            .book
            .local("op1".into(), song.clone(), true, 1);
        account.saved.outbox.push_like(like);
        account.saved.outbox.push_play(PlayRecord {
            id: "play1".into(),
            at_ms: 1,
            tz_minutes: 0,
            heard_ms: 100_000,
            song,
        });
        // As the app does after a like or a play: the sign-in was saved before them.
        account.dirty = true;
        // Nothing else has to be said first.
        account.sync_told = true;
        account
    }

    /// Banana ends, with the thread that makes the calls. What this gives back is done once the site heard everything.
    fn ends(account: &mut Account) -> mpsc::Receiver<()> {
        let (back, _) = mpsc::channel();
        account.jobs = net::start(account.site.clone().unwrap(), back, account.leaving.clone());
        account.save_last(&mut router());
        let (telling, told) = mpsc::channel();
        account.tell_last(telling);
        told
    }

    /// The website counts a play by its id, so one that was sent and is still kept counts once.
    #[test]
    fn what_waits_when_banana_ends_is_kept_and_the_plays_are_sent() {
        let folder = Folder::new();
        let site = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = site.local_addr().unwrap();
        let mut account = with_news_for(&site, &folder);
        let asked = thread::spawn(move || {
            let (mut stream, _) = site.accept().unwrap();
            let (mut asked, mut chunk) = (Vec::new(), [0; 1024]);
            // The list of plays comes last.
            while !asked.ends_with(b"]") {
                match stream.read(&mut chunk).unwrap() {
                    0 => break,
                    n => asked.extend_from_slice(&chunk[..n]),
                }
            }
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}");
            String::from_utf8(asked).unwrap()
        });
        let told = ends(&mut account).recv_timeout(Duration::from_secs(10));
        assert_eq!(told, Err(mpsc::RecvTimeoutError::Disconnected));
        // If nobody has asked by now, this ends the wait.
        drop(TcpStream::connect(address));
        let asked = asked.join().unwrap();
        assert!(asked.starts_with("POST /api/v1/me/plays "), "{asked}");
        assert!(asked.contains(r#""id":"play1""#), "{asked}");

        let (next, _jobs) = folder.open();
        assert_eq!(next.phase, Phase::SignedIn);
        let waits = &next.saved.outbox;
        assert_eq!((waits.waiting_plays(), waits.waiting_likes()), (1, 1));
    }

    /// The window waits 3 seconds for the core, and the add-ons close in that time.
    #[test]
    fn a_website_that_never_answers_does_not_hold_up_the_core() {
        let folder = Folder::new();
        // It lets everybody in and says nothing.
        let site = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let mut account = with_news_for(&site, &folder);
        account.saved.keep = true;
        account.now_shared = Some(1);
        let start = Instant::now();
        let told = ends(&mut account);
        let took = start.elapsed();
        assert!(took < Duration::from_secs(1), "{took:?}");
        // Only who waits for the site sees that it has not heard yet.
        let told = told.recv_timeout(Duration::from_millis(200));
        assert_eq!(told, Err(mpsc::RecvTimeoutError::Timeout));
        assert_eq!(folder.open().0.saved.outbox.waiting_plays(), 1);
    }

    /// New code for an account comes with a lock that only Windows opens, as the pictures and the Mash invites did. One
    /// that stays leaves that code out here and nothing says so, so this reads the source.
    #[test]
    fn the_core_leaves_out_nothing_of_an_account_here() {
        for source in [
            include_str!("../core_thread.rs"),
            include_str!("../bridge.rs"),
            include_str!("../lib.rs"),
        ] {
            let source = source.split_whitespace().collect::<Vec<_>>().join(" ");
            for rule in source.split("#[cfg(").skip(1) {
                let rule = rule.split(")]").next().unwrap();
                let locked = rule.contains(r#"feature = "accounts""#) && rule.contains("windows");
                assert!(!locked, "{rule}");
            }
        }
    }

    #[test]
    fn random_bytes_come_from_the_system_or_not_at_all() {
        let bytes = random::random_bytes::<32>().unwrap();
        assert_ne!(*bytes, *random::random_bytes::<32>().unwrap());
        assert_ne!(*bytes, [0; 32]);
        let folder = Folder::new();
        let file = folder.0.join("random");
        assert!(random::from::<16>(&file).is_none());
        fs::write(&file, [7; 64]).unwrap();
        assert!(random::from::<16>(&file).is_none());
        assert!(random::from::<16>(Path::new("/dev/null")).is_none());
    }

    fn nine_keys_waiting_and_an_open_key_file() -> Folder {
        let folder = Folder::new();
        let waiting: Vec<String> = (0..9).map(|n| format!("bk_old{n}")).collect();
        let vault = folder.vault();
        vault.write(REVOKE_TARGET, "", &waiting.join("\n")).unwrap();
        vault.write(KEY_TARGET, "", KEY).unwrap();
        open_to_all(&folder.key());
        folder
    }

    #[test]
    fn with_nine_keys_waiting_the_key_of_an_open_file_still_signs_nobody_in() {
        let folder = nine_keys_waiting_and_an_open_key_file();
        drop(folder.open());
        fs::set_permissions(folder.key(), Permissions::from_mode(0o600)).unwrap();
        let (again, _jobs) = folder.open();
        assert_eq!(again.phase, Phase::SignedOut);
    }

    #[test]
    fn with_nine_keys_waiting_a_new_sign_in_loses_no_key_of_an_open_file() {
        let folder = nine_keys_waiting_and_an_open_key_file();
        let (mut account, _jobs) = folder.open();
        sign_in_with(&mut account, "bk_new");
        let (again, _jobs) = folder.open();
        assert!(again.leaving.waits(KEY));
    }

    #[test]
    fn a_note_about_another_key_does_not_cost_an_open_file_its_cancellation() {
        let folder = Folder::new();
        let older = key_check("bk_older");
        folder.vault().write(SIGNED_OUT_TARGET, "", &older).unwrap();
        folder.vault().write(KEY_TARGET, "", KEY).unwrap();
        open_to_all(&folder.key());
        let (account, _jobs) = folder.open();
        assert!(
            folder.key().exists(),
            "deleted before the site cancelled its key"
        );
        assert!(account.token.is_none() && account.leaving.waits(KEY));
    }

    #[test]
    fn an_error_of_the_site_cancels_nothing_and_keeps_the_open_file() {
        let folder = Folder::new();
        folder.vault().write(KEY_TARGET, "", KEY).unwrap();
        open_to_all(&folder.key());
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let site = Site {
            base: format!("http://127.0.0.1:{port}"),
            local: true,
        };
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut byte = [0];
            while !request.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut byte).unwrap();
                request.push(byte[0]);
            }
            let mut body = [0; 2];
            stream.read_exact(&mut body).unwrap();
            let answer = "HTTP/1.1 500 Internal Server Error\r\nConnection: close\r\nContent-Length: 0\r\n\r\n";
            stream.write_all(answer.as_bytes()).unwrap();
        });
        let (mut account, answers) = open_online(&folder, site);
        one_call(&mut account, &answers);
        server.join().unwrap();
        assert!(folder.key().exists());
        assert!(account.leaving.waits(KEY));
        assert_eq!(account.problem, Some(Problem::KeyOpen));
    }

    /// Keys of the longest kind, so that ten of them need all the room there is.
    fn long_key(n: usize) -> String {
        n.to_string().repeat(512)
    }

    fn nine_long_keys() -> String {
        (0..9).map(long_key).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn nine_waiting_keys_and_one_key_file_both_open_to_others_are_all_cancelled() {
        let folder = Folder::new();
        let last = "x".repeat(512);
        let vault = folder.vault();
        vault.write(REVOKE_TARGET, "", &nine_long_keys()).unwrap();
        vault.write(KEY_TARGET, "", &last).unwrap();
        open_to_all(&folder.keys().join(REVOKE_TARGET));
        open_to_all(&folder.key());
        let (site, server) = cancelling_site(10, folder.key());
        let (mut account, answers) = open_online(&folder, site);
        assert!(account.token.is_none());
        for _ in 0..10 {
            one_call(&mut account, &answers);
        }
        let calls = server.join().unwrap();
        let keys: Vec<String> = calls.into_iter().map(|(key, _)| key).collect();
        let mut expected: Vec<String> = (0..9).map(long_key).collect();
        expected.push(last);
        assert_eq!(keys, expected);
        assert!(folder.names().is_empty(), "{:?}", folder.names());
    }

    #[test]
    fn ten_waiting_keys_are_whole_after_a_restart_also_from_a_file_that_others_can_open() {
        let folder = Folder::new();
        folder
            .vault()
            .write(REVOKE_TARGET, "", &nine_long_keys())
            .unwrap();
        folder.vault().write(KEY_TARGET, "", &long_key(9)).unwrap();
        open_to_all(&folder.key());
        drop(folder.open());
        // Without its file, the tenth key is only in the list.
        fs::remove_file(folder.key()).unwrap();
        let expected: Vec<String> = (0..10).map(long_key).collect();
        for open in [false, true] {
            if open {
                open_to_all(&folder.keys().join(REVOKE_TARGET));
            }
            let (again, _jobs) = folder.open();
            let kept: Vec<String> = again.leaving.all().iter().map(|k| k.to_string()).collect();
            assert_eq!(kept, expected, "{open}");
        }
    }

    #[test]
    fn the_key_of_an_open_file_takes_none_of_the_nine_places_of_the_sign_outs() {
        let folder = Folder::new();
        let waiting: Vec<String> = (0..8).map(|n| format!("bk_old{n}")).collect();
        let vault = folder.vault();
        vault.write(REVOKE_TARGET, "", &waiting.join("\n")).unwrap();
        vault.write(KEY_TARGET, "", KEY).unwrap();
        open_to_all(&folder.key());
        let (mut account, _jobs) = folder.open();
        sign_in_with(&mut account, "bk_ninth");
        account.sign_out(&mut router(), true);
        assert!(account.leaving.waits("bk_ninth") && account.leaving.waits(KEY));
        // Nine sign-outs wait now, the most there are places for.
        sign_in_with(&mut account, "bk_over");
        account.sign_out(&mut router(), true);
        assert!(!account.leaving.waits("bk_over"));
        assert_eq!(account.leaving.all().len(), 10);
    }
}

fn waiting_play(id: &str) -> banana_account::PlayRecord {
    banana_account::PlayRecord {
        id: id.into(),
        at_ms: 1,
        tz_minutes: 0,
        heard_ms: 100_000,
        song: banana_account::Song::new("Song", "Band", None, Some(200_000), Source::Pc, None)
            .expect("song"),
    }
}

#[test]
fn a_refused_batch_drops_only_what_was_in_it() {
    let (mut account, jobs) = signed_in();
    let mut router = router();
    let now = Instant::now();
    account.saved.outbox.push_play(waiting_play("sent"));
    account.next_plays = Some(now);
    account.next_state = Some(now + STATE_EVERY);
    account.step(&mut router, now);
    assert!(matches!(call_of(&jobs), Some((Kind::Plays, ..))));
    // Counted while the call was out.
    account.saved.outbox.push_play(waiting_play("later"));
    answer(&mut account, &mut router, Kind::Plays, 400, "{}");
    let left = account.saved.outbox.plays_batch();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].id, "later");

    // Same for likes: a like added while a batch is out survives a 413 on that batch.
    let first = Song::new("First", "Band", None, Some(200_000), Source::Pc, None).unwrap();
    let second = Song::new("Second", "Band", None, Some(200_000), Source::Pc, None).unwrap();
    account
        .saved
        .outbox
        .push_like(account.saved.book.local("op1".into(), first, true, 1));
    account.next_plays = Some(now + STATE_EVERY);
    account.next_likes_up = Some(now);
    account.step(&mut router, now);
    assert!(matches!(call_of(&jobs), Some((Kind::LikesUp, ..))));
    account
        .saved
        .outbox
        .push_like(account.saved.book.local("op2".into(), second, true, 2));
    answer(&mut account, &mut router, Kind::LikesUp, 413, "{}");
    let left = account.saved.outbox.likes_batch();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].op_id, "op2");
}

#[test]
fn an_answer_that_is_not_the_sites_does_not_end_the_first_merge() {
    let (mut account, _jobs) = signed_in();
    let mut router = router();
    for body in ["<html>Blocked</html>", "{}", r#"{"changes":[]}"#] {
        answer(&mut account, &mut router, Kind::LikesDown, 200, body);
        assert!(!account.saved.merged, "{body}");
    }
    let end = r#"{"changes":[],"cursor":"c_1","more":false}"#;
    answer(&mut account, &mut router, Kind::LikesDown, 200, end);
    assert!(account.saved.merged);
}

#[test]
fn sign_in_saves_account_json_at_once_even_right_after_sign_out() {
    let dir = std::env::temp_dir().join(format!("banana-acct-signin-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let (jobs_tx, _jobs_rx) = mpsc::channel();
    let mut account = Account::blank(None, Some(jobs_tx), Some(&dir));
    let mut router = router();

    // Sign out sets last_save right now; a sign-in within SAVE_EVERY must still write account.json at once.
    account.page(PageRequest::SignOut, &mut router);
    assert!(account.last_save.is_some());
    account.page(PageRequest::SignIn, &mut router);
    let attempt = account.attempts;
    account.done(
        Done::SignedIn {
            attempt,
            token: key("fresh-token"),
            handle: "nate".into(),
            name: "Nate".into(),
        },
        &mut router,
    );
    assert!(dir.join(STATE_FILE).exists());
    let reloaded = account.read_file();
    assert_eq!(reloaded.key_check, key_check("fresh-token"));
    assert!(reloaded.sync);
    assert!(!reloaded.asked_old);
    assert_eq!(reloaded.handle, "nate");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_pc_song_whose_title_tag_equals_its_file_name_is_sent() {
    let dir = std::env::temp_dir().join(format!("banana-acct-titles-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let music = dir.join("music");
    let art = dir.join("art");
    fs::create_dir_all(&music).unwrap();
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../banana-library/tests/fixtures/good");
    // Tagged with title "440 Hz Tone", named "440 Hz Tone.flac": title tag matches the file name.
    fs::copy(fixtures.join("tone.flac"), music.join("440 Hz Tone.flac")).unwrap();
    // Untagged file named "Private memo.flac": title falls back to the file name.
    fs::copy(
        fixtures.join("untagged.flac"),
        music.join("Private memo.flac"),
    )
    .unwrap();

    let scan = banana_library::scan(
        std::slice::from_ref(&music),
        &banana_library::ScanCache::default(),
        &art,
        &AtomicBool::new(false),
        |_| {},
    );
    let (library, paths, art_index) = scan.cache.snapshot(&[music], &art).unwrap();
    let indexes = Indexes::new();
    indexes.swap(paths, art_index);

    let (mut account, _jobs) = signed_in();
    account.paths = Some(Arc::clone(&indexes));

    let tagged_song = library
        .songs
        .iter()
        .find(|s| s.title.as_str() == "440 Hz Tone")
        .expect("tagged song");
    let untagged_song = library
        .songs
        .iter()
        .find(|s| s.title.as_str() == "Private memo")
        .expect("untagged song");

    let tagged_id = LocalId::parse(&tagged_song.id).unwrap();
    let untagged_id = LocalId::parse(&untagged_song.id).unwrap();
    assert!(account.tagged(&tagged_id, "440 Hz Tone"));
    assert!(!account.tagged(&untagged_id, "Private memo"));
    assert!(!account.tagged(&tagged_id, "Unknown Title"));

    // Likes follow the same rule.
    let like = |title: &str, id: &LocalId| PageLike {
        title: title.to_owned(),
        artist: "Banana Synth".to_owned(),
        album: String::new(),
        length_ms: Some(1_000),
        source: Source::Pc,
        reference: None,
        liked: true,
        at: None,
        local: Some(id.as_str().to_owned()),
    };
    account.likes(
        vec![
            like("440 Hz Tone", &tagged_id),
            like("Private memo", &untagged_id),
        ],
        Instant::now(),
    );
    let waiting = account.saved.outbox.likes_batch();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].song.title, "440 Hz Tone");

    let _ = fs::remove_dir_all(&dir);
}
