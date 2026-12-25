//! Listen together's lookups: a host's Spotify or SoundCloud song, looked up through the listener's own add-on.

use super::*;

const ID: &str = "spotify-look";
const SONG: &str = "spotify:track:4cOdK2wGLETKBW3PvgPWqT";
const GONE: &str = "spotify:track:0000000000000000000000";
const BLOCKED: &str = "spotify:track:1111111111111111111111";
const SLOW: &str = "spotify:track:2222222222222222222222";
const BUSY: &str = "spotify:track:3333333333333333333333";

/// Signed in. Gives one song for `SONG`, none for `GONE`, `notFound` for `BLOCKED`, `rateLimited` for `BUSY` and `offline`
/// for `SLOW`.
fn looking(message: &Value) -> Vec<Value> {
    let id = &message["id"];
    match message["type"].as_str() {
        Some("hello") => vec![json!({"type": "hello", "protocol": 1,
            "capabilities": ["search", "resolve", "account", "play"]})],
        Some("account") => {
            vec![json!({"type": "account", "id": id, "signedIn": true, "display": "Nate"})]
        }
        Some("resolve") => match message["url"].as_str() {
            Some(SONG) => vec![json!({"type": "results", "id": id, "tracks": [
                {"id": SONG, "title": "Song", "artist": "Band", "durationMs": 200000}]})],
            Some(GONE) => vec![json!({"type": "results", "id": id, "tracks": []})],
            Some(BLOCKED) => vec![json!({"type": "error", "id": id, "code": "notFound"})],
            Some(BUSY) => vec![json!({"type": "error", "id": id, "code": "rateLimited"})],
            _ => vec![json!({"type": "error", "id": id, "code": "offline"})],
        },
        _ => Vec::new(),
    }
}

/// The same add-on with `resolve` in its manifest, on, signed in and ready.
fn ready() -> Harness {
    let mut harness = Harness::new("listen-lookup", &[(ID, "spotify", looking)]);
    let manifest = json!({
        "schema": 1, "id": ID, "name": "Add-on look", "version": "0.1.0", "kind": "provider",
        "disclaimer": "Probably not allowed by the service. Use at your own risk.",
        "provider": {"source": "spotify", "executable": "bin/addon.exe",
            "capabilities": ["search", "resolve", "account", "play"]}
    });
    std::fs::write(
        harness.folder(ID).join(MANIFEST_FILE),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();
    harness.addons.start(harness.now);
    harness.switch(ID, true);
    harness.until(|out| {
        account_of(out, ID).is_some_and(|account| account.state == AccountState::SignedIn)
    });
    harness
}

fn answer_to(harness: &mut Harness, lookup: u32) -> Looked {
    let give_up = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some((_, looked)) = harness
            .addons
            .take_looked()
            .into_iter()
            .find(|(id, _)| *id == lookup)
        {
            return looked;
        }
        let left = give_up.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "no answer to lookup {lookup}");
        if let Ok(event) = harness.events.recv_timeout(left) {
            let out = harness.addons.event(event, harness.now);
            assert!(
                !out.iter()
                    .any(|m| matches!(m, Outbound::ProviderSearchResults { .. })),
                "nothing of a lookup goes to the page: {out:?}"
            );
        }
    }
}

#[test]
fn a_song_is_looked_up_through_the_listeners_own_add_on_and_each_failure_says_why() {
    let mut harness = ready();
    harness
        .addons
        .look_up(1, "spotify", SONG.into(), harness.now);
    let Looked::Found(track) = answer_to(&mut harness, 1) else {
        panic!("the song");
    };
    assert_eq!(track.title.as_str(), "Song");
    assert_eq!(
        track.identity,
        TrackIdentity::Addon(banana_core::ids::AddonTrackRef::new("spotify", SONG).unwrap())
    );
    for (lookup, song, expected) in [
        (2, GONE, Looked::NotHere),
        (3, BLOCKED, Looked::NotHere),
        (4, SLOW, Looked::Failed),
        (6, BUSY, Looked::Limited),
    ] {
        harness
            .addons
            .look_up(lookup, "spotify", song.into(), harness.now);
        assert_eq!(answer_to(&mut harness, lookup), expected, "{song}");
    }
    // A service with no add-on on: said at once, and nothing is asked.
    harness.addons.look_up(
        5,
        "soundcloud",
        "https://soundcloud.com/some-one/a-song".into(),
        harness.now,
    );
    assert_eq!(harness.addons.take_looked(), [(5, Looked::NoService)]);
}

#[test]
fn one_lookup_is_out_at_a_time_and_an_add_on_that_stops_answers_them() {
    let mut harness = ready();
    harness
        .addons
        .look_up(1, "spotify", SONG.into(), harness.now);
    harness
        .addons
        .look_up(2, "spotify", SONG.into(), harness.now);
    assert_eq!(
        harness.addons.take_looked(),
        [(2, Looked::Failed)],
        "a second one waits for a later try"
    );
    assert!(matches!(answer_to(&mut harness, 1), Looked::Found(_)));
    harness
        .addons
        .look_up(3, "spotify", SONG.into(), harness.now);
    harness.switch(ID, false);
    assert_eq!(answer_to(&mut harness, 3), Looked::NoService);
}
