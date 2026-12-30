//! Artist and album pages of a source other than SoundCloud, from a fake Spotify add-on.

use super::*;

const ARTIST: &str = "spotify:artist:0OdUWJ0sBjDrqHygGUXeCF";
const ALBUM: &str = "spotify:album:4aawyAB9vmqN3uQ7FjRGTy";
const PORTRAIT: &str = "https://i.scdn.co/image/ab6761610000e5eb00000000000000000000000a";
const COVER: &str = "https://i.scdn.co/image/ab67616d00001e0200000000000000000000000b";

fn song(last: char, title: &str, cover: &str) -> Value {
    json!({"id": format!("spotify:track:2TpxZ7JUBn3uw46aR7qd6{last}"), "title": title, "artist": "Band, Guest",
           "artworkUrl": cover, "artists": [
               {"id": ARTIST, "name": "Band"},
               {"id": "spotify:artist:1vCWHaC5f2uS3yhpwWbIA6", "name": "Guest"}]})
}

fn album() -> Value {
    json!({"id": ALBUM, "title": "First", "kind": "album", "artist": "Band",
           "permalink": "https://open.spotify.com/album/4aawyAB9vmqN3uQ7FjRGTy", "artworkUrl": COVER,
           "releaseYear": "2024", "releaseDate": "2024-05-17", "trackCount": 2,
           "artists": [{"id": ARTIST, "name": "Band"}]})
}

/// `count` releases of the artist's own, then `guests` of others without a picture.
fn releases(count: usize, guests: usize) -> Vec<Value> {
    (0..count + guests)
        .map(|n| {
            let id = format!("4aawyAB9vmqN3uQ7FjR{n:03}");
            let mut one = json!({"id": format!("spotify:album:{id}"), "title": "x", "kind": "album", "artist": "Band",
                                 "permalink": format!("https://open.spotify.com/album/{id}")});
            if n >= count {
                one["artist"] = "Someone else".into();
                one["appearsOn"] = true.into();
            }
            one
        })
        .collect()
}

/// An artist with every release Banana takes. The other pages hold more than it takes, or a guest release out of place.
fn guest_releases(message: &Value) -> Vec<Value> {
    let id = &message["id"];
    let page = |collections: Vec<Value>| {
        vec![json!({"type": "artist", "id": id,
            "artist": {"id": ARTIST, "name": "Band", "avatarUrl": PORTRAIT,
                       "permalink": "https://open.spotify.com/artist/0OdUWJ0sBjDrqHygGUXeCF"},
            "tracks": [], "collections": collections})]
    };
    match message["type"].as_str() {
        Some("hello") => vec![
            json!({"type": "hello", "protocol": 1, "capabilities": ["search", "browse", "play"]}),
        ],
        Some("artist") if message["ref"] == ARTIST => page(releases(50, 20)),
        Some("artist") => page(releases(0, 21)),
        _ => Vec::new(),
    }
}

fn pages(message: &Value) -> Vec<Value> {
    let id = &message["id"];
    match message["type"].as_str() {
        Some("hello") => vec![
            json!({"type": "hello", "protocol": 1, "capabilities": ["search", "browse", "play"]}),
        ],
        Some("artist") => vec![json!({"type": "artist", "id": id,
            "artist": {"id": ARTIST, "name": "Band", "avatarUrl": PORTRAIT,
                       // Not one of Spotify's picture hosts: the page is told of no banner.
                       "bannerUrl": "https://evil.test/image/ab6761860000eab1000000000000000000000000",
                       "permalink": "https://open.spotify.com/artist/0OdUWJ0sBjDrqHygGUXeCF"},
            "tracks": [
                song('V', "One", COVER),
                {"id": "spotify:track:short", "title": "Bad id", "artist": "Band", "artworkUrl": PORTRAIT},
                song('W', "Two", "https://evil.test/image/ab67616d00001e0200000000000000000000000b"),
                song('X', "Three", COVER)],
            "collections": [album()]})],
        Some("collection") => vec![
            json!({"type": "collection", "id": id, "collection": album(),
            "tracks": [song('V', "One", COVER)]}),
        ],
        _ => Vec::new(),
    }
}

/// Refuses every page. Its account is signed out.
fn signed_out(message: &Value) -> Vec<Value> {
    let id = &message["id"];
    match message["type"].as_str() {
        Some("hello") => {
            vec![json!({"type": "hello", "protocol": 1, "capabilities": ["browse", "account"]})]
        }
        Some("account") => vec![json!({"type": "account", "id": id, "signedIn": false})],
        Some("artist") => vec![json!({"type": "error", "id": id, "code": "failed"})],
        Some("collection") => {
            vec![json!({"type": "error", "id": id, "code": "rateLimited", "retryAfterMs": 5000})]
        }
        _ => Vec::new(),
    }
}

fn started(tag: &str, behavior: Behavior) -> Harness {
    let mut harness = Harness::new(tag, &[("sp", "spotify", behavior)]);
    harness.addons.start(harness.now);
    harness.switch("sp", true);
    harness.until(has_state("sp", AddonState::On));
    harness
}

fn artist(query_id: u32, target: &str) -> AddonRequest {
    AddonRequest::Artist {
        query_id,
        source: "spotify".into(),
        target: target.into(),
        shelf: false,
    }
}

fn collection(query_id: u32, target: &str) -> AddonRequest {
    AddonRequest::Collection {
        query_id,
        source: "spotify".into(),
        target: target.into(),
        cover_only: false,
    }
}

fn is_page(message: &Outbound) -> bool {
    matches!(
        message,
        Outbound::ProviderArtist { .. } | Outbound::ProviderCollection { .. }
    )
}

/// The reason of the failed page among `out`.
fn problem(out: &[Outbound]) -> Option<BrowseProblem> {
    match out.iter().find(|message| is_page(message)) {
        Some(
            Outbound::ProviderArtist {
                failed: true,
                problem,
                ..
            }
            | Outbound::ProviderCollection {
                failed: true,
                problem,
                ..
            },
        ) => *problem,
        other => panic!("not a failed page: {other:?}"),
    }
}

/// The pictures of page `query`, by place.
fn pictures(out: &[Outbound], query: u32) -> BTreeMap<u32, String> {
    out.iter()
        .filter_map(|message| match message {
            Outbound::ProviderBrowseArt {
                source,
                query_id,
                covers,
            } if source == "spotify" && *query_id == query => Some(covers),
            _ => None,
        })
        .flatten()
        .map(|cover| (cover.index, cover.art_url.clone()))
        .collect()
}

/// The same add-on, but one that reads the mark of a cover read.
fn pages_and_covers(message: &Value) -> Vec<Value> {
    let mut answers = pages(message);
    if message["type"] == "hello" {
        answers[0]["coverOnly"] = true.into();
    }
    answers
}

/// The same add-on, but one that takes the quality.
fn pages_and_quality(message: &Value) -> Vec<Value> {
    let mut answers = pages(message);
    if message["type"] == "hello" {
        answers[0]["quality"] = true.into();
    }
    answers
}

#[test]
fn the_quality_goes_to_a_spotify_add_on_that_takes_it_and_the_page_hears_which_one_does() {
    let takes = |out: &[Outbound]| {
        out.iter().rev().find_map(|message| match message {
            Outbound::Addons { addons, .. } => {
                Some(addons.iter().find(|one| one.id == "sp")?.quality)
            }
            _ => None,
        })
    };
    for (tag, behavior, told) in [
        ("sp-quality", pages_and_quality as Behavior, Some(true)),
        ("sp-quality-older", pages as Behavior, Some(false)),
    ] {
        let mut harness = Harness::new(tag, &[("sp", "spotify", behavior)]);
        harness.addons.set_spotify_quality(160);
        harness.addons.start(harness.now);
        harness.switch("sp", true);
        let out = harness.until(has_state("sp", AddonState::On));
        assert_eq!(takes(&out), Some(told), "{tag}");
        // The same again is not sent again.
        harness.addons.set_spotify_quality(160);
        harness.addons.set_spotify_quality(320);
        // Answered after what went before it.
        harness.request(artist(1, ARTIST));
        harness.until(|out| out.iter().any(is_page));
        let heard = harness.spy.qualities.lock().unwrap().clone();
        let expected = if told == Some(true) {
            vec![json!(160), json!(320)]
        } else {
            Vec::new()
        };
        assert_eq!(heard, expected, "{tag}");
    }
}

#[test]
fn high_quality_streaming_reaches_the_add_on_from_the_saved_choice_and_from_the_switch() {
    use crate::core_thread::{CoreHandle, CoreMsg};
    let Harness {
        addons,
        events,
        spy,
        _scratch,
        ..
    } = Harness::new("sp-core", &[("sp", "spotify", pages_and_quality)]);
    let off = banana_store::Preferences {
        stream_quality: banana_core::sound::StreamQuality { highest: false },
        ..banana_store::Preferences::default()
    };
    let (core, worker) = CoreHandle::spawn_with_library(
        banana_host::HostMode::Demo,
        off,
        Box::new(MemoryPrefsBackend::default()),
        None,
        |_| true,
        |_| {},
    )
    .unwrap();
    let to_core = core.clone();
    std::thread::spawn(move || {
        while events
            .recv()
            .is_ok_and(|event| to_core.send(CoreMsg::Addon(event)).is_ok())
        {}
    });
    let page = |op: &str, payload: Value| {
        let frame = json!({"v": 1, "id": 9, "sender": "ui", "op": op, "payload": payload});
        let body = serde_json::to_vec(&frame).unwrap();
        let mut bytes = u32::try_from(body.len()).unwrap().to_le_bytes().to_vec();
        bytes.extend_from_slice(&body);
        core.send(CoreMsg::Frame(banana_ipc::Sender::Ui, bytes))
            .unwrap();
    };
    let heard = |expected: &[u16]| {
        let give_up = Instant::now() + PATIENCE;
        loop {
            let now = spy.qualities.lock().unwrap().clone();
            if now.len() >= expected.len() || Instant::now() > give_up {
                assert_eq!(now, expected.iter().map(|k| json!(k)).collect::<Vec<_>>());
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    core.send(CoreMsg::Addons(Box::new(addons))).unwrap();
    page("setAddonEnabled", json!({"id": "sp", "enabled": true}));
    heard(&[160]);
    for (on, expected) in [(true, &[160, 320][..]), (false, &[160, 320, 160][..])] {
        page(
            "setSetting",
            json!({"key": "highQualityStreaming", "value": on}),
        );
        heard(expected);
    }
    core.send(CoreMsg::Stop).unwrap();
    worker.join().unwrap();
}

/// Reads the cover of a page nobody opened, then opens the page, and gives what the add-on was asked.
fn cover_then_page(tag: &str, behavior: Behavior) -> Vec<Value> {
    let mut harness = started(tag, behavior);
    for (query, cover) in [(1, true), (2, false)] {
        let mut request = collection(query, ALBUM);
        if let AddonRequest::Collection { cover_only, .. } = &mut request {
            *cover_only = cover;
        }
        let mut out = harness.request(request);
        out.extend(harness.until(|out| out.iter().any(is_page)));
        assert!(
            out.iter().any(|message| matches!(
                message,
                Outbound::ProviderCollection { query_id, failed: false, .. } if *query_id == query
            )),
            "{out:?}"
        );
    }
    let mut asked = harness.spy.collections.lock().unwrap().clone();
    for request in &mut asked {
        request.as_object_mut().unwrap().remove("id");
    }
    asked
}

#[test]
fn a_cover_read_is_marked_for_an_add_on_that_reads_the_mark_and_an_opened_page_is_not() {
    let page = json!({"type": "collection", "ref": ALBUM});
    let cover = json!({"type": "collection", "ref": ALBUM, "coverOnly": true});
    assert_eq!(
        cover_then_page("sp-cover-marked", pages_and_covers),
        [cover, page.clone()]
    );
    // A released add-on ends on a field it does not know: it gets the requests it always did.
    assert_eq!(
        cover_then_page("sp-cover-older", pages),
        [page.clone(), page]
    );
}

#[test]
fn a_spotify_page_brings_credits_and_pictures_from_spotifys_host_only() {
    let mut harness = started("sp-pages", pages);
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&asked);
    harness.addons.covers = Some(Covers::with_fetch(
        Arc::default(),
        Arc::new(move |url| {
            seen.lock().unwrap().push(url.to_owned());
            Ok(picture(url))
        }),
    ));
    assert!(harness.request(artist(1, ARTIST)).is_empty());
    let out = harness.until(|out| pictures(out, 1).len() == 4);
    let Outbound::ProviderArtist {
        artist: Some(view),
        tracks,
        credits,
        collections,
        failed: false,
        problem: None,
        ..
    } = &out[0]
    else {
        panic!("the page comes first: {out:?}");
    };
    assert_eq!(view.id, ARTIST);
    assert_eq!((tracks.len(), credits.len(), collections.len()), (3, 3, 1));
    assert!(
        credits
            .iter()
            .all(|one| one.len() == 2 && one[0].id == ARTIST)
    );
    assert_eq!(collections[0].release_date.as_deref(), Some("2024-05-17"));
    // The portrait, songs 1 and 3, and the album after the songs. Song 2 names a host that is not Spotify's.
    let shown = pictures(&out, 1);
    assert_eq!(shown.keys().copied().collect::<Vec<_>>(), [0, 1, 3, 4]);
    assert!(shown[&1] == shown[&4] && shown[&0] != shown[&1]);
    let mut urls = asked.lock().unwrap().clone();
    urls.sort();
    assert_eq!(urls, [PORTRAIT, COVER], "one download for each picture");

    // The album page has the same cover, which is held already.
    harness.request(collection(2, ALBUM));
    let out = harness.until(|out| pictures(out, 2).len() == 2);
    assert!(matches!(
        &out[0],
        Outbound::ProviderCollection { collection: Some(view), credits, .. }
            if view.artists.len() == 1 && credits.len() == 1
    ));
    assert_eq!(asked.lock().unwrap().len(), 2);
}

#[test]
fn releases_of_others_reach_the_page_marked_and_without_the_artists_picture() {
    let mut harness = started("sp-guests", guest_releases);
    harness.addons.covers = Some(Covers::with_fetch(
        Arc::default(),
        Arc::new(|url| Ok(picture(url))),
    ));
    harness.request(artist(1, ARTIST));
    let out = harness.until(|out| pictures(out, 1).len() == 51);
    let Outbound::ProviderArtist { collections, .. } = &out[0] else {
        panic!("the page comes first: {out:?}");
    };
    assert_eq!(collections.len(), 70);
    assert!(
        collections
            .iter()
            .enumerate()
            .all(|(n, one)| one.appears_on == (n >= 50))
    );
    // The artist's own releases have none of their own here, so the portrait stands in for them, and only for them.
    assert_eq!(pictures(&out, 1).keys().copied().last(), Some(50));

    harness.request(artist(2, "spotify:artist:1vCWHaC5f2uS3yhpwWbIA6"));
    harness.until(has_state("sp", AddonState::Failed));
}

#[test]
fn a_reference_that_is_not_a_spotify_id_never_reaches_the_add_on() {
    let mut harness = started("sp-refs", pages);
    for request in [
        artist(1, ALBUM),
        artist(2, "https://open.spotify.com/artist/0OdUWJ0sBjDrqHygGUXeCF"),
        collection(3, ARTIST),
        collection(4, "spotify:album:short"),
    ] {
        let out = harness.request(request);
        assert_eq!(problem(&out), Some(BrowseProblem::NotFound));
    }
}

#[test]
fn a_failed_page_says_why() {
    let mut harness = started("sp-why", signed_out);
    harness.until(|out| {
        out.iter().any(|message| {
            serde_json::to_string(message)
                .unwrap()
                .contains("\"signedOut\"")
        })
    });
    harness.request(artist(1, ARTIST));
    let out = harness.until(|out| out.iter().any(is_page));
    assert_eq!(problem(&out), Some(BrowseProblem::SignedOut));
    // A reason the add-on gives itself is kept.
    harness.request(collection(2, ALBUM));
    let out = harness.until(|out| out.iter().any(is_page));
    assert_eq!(problem(&out), Some(BrowseProblem::RateLimited));

    harness.switch("sp", false);
    let out = harness.request(artist(3, ARTIST));
    assert_eq!(problem(&out), Some(BrowseProblem::Off));

    let mut slow = started("sp-slow", browse_silent);
    slow.request(artist(4, ARTIST));
    let out = slow.addons.tick(slow.now + REQUEST_TIMEOUT);
    assert_eq!(problem(&out), Some(BrowseProblem::TimedOut));
    slow.request(artist(5, ARTIST));
    let out = slow.switch("sp", false);
    assert_eq!(problem(&out), Some(BrowseProblem::Off));
}

/// The new fields are left out where there is nothing to say, so SoundCloud's pages read as they did before.
#[test]
fn a_soundcloud_page_message_has_no_new_fields() {
    let mut harness = Harness::new("sc-same", &[("sc", "soundcloud", hello_browse)]);
    harness.addons.start(harness.now);
    harness.switch("sc", true);
    harness.until(has_state("sc", AddonState::On));
    harness.request(AddonRequest::Artist {
        query_id: 1,
        source: "soundcloud".into(),
        target: "https://soundcloud.com/uploader".into(),
        shelf: false,
    });
    let out = harness.until(|out| out.iter().any(is_page));
    let sent = serde_json::to_value(&out[0]).unwrap();
    assert_eq!(
        sent["payload"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        [
            "artist",
            "collections",
            "failed",
            "query_id",
            "source",
            "tracks"
        ]
    );
}
