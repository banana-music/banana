use super::*;
use crate::discord_rpc::{
    ArtistPicture, activity_payload, presence_from_snapshot, preview_from_snapshot,
    preview_payload, tests::sample_snapshot,
};
use banana_core::{
    discord::{DiscordCard, SmallImage},
    ids::AddonTrackRef,
    session::QueueSnapshot,
    soundcloud::Permalink,
};

const FIRST: &str = "spotify:artist:0OdUWJ0sBjDrqHygGUXeCF";
const SECOND: &str = "spotify:artist:1vCWHaC5f2uS3yhpwWbIA6";
const SONG: &str = "spotify:track:2TpxZ7JUBn3uw46aR7qd6V";
const OTHER: &str = "spotify:track:4aawyAB9vmqN3uQ7FjRGTy";
const PHOTO: &str = "https://i.scdn.co/image/ab67616d00001e028ac778cc7d88779f74d33311";
const SC_PHOTO: &str = "https://i1.sndcdn.com/avatars-dj-t300x300.jpg";
const PATH: &str = "/art/0123456789abcdef0123456789abcdef.jpg";

fn track(id: &str, artist: &str) -> Value {
    json!({"id": id, "title": "Song", "artist": "Band", "artists": [
        {"id": artist, "name": "Band"},
        {"id": SECOND, "name": "Guest"}
    ]})
}

fn profile(id: &str, picture: Option<&str>) -> Value {
    json!({"id": id, "name": "Band", "avatarUrl": picture,
        "permalink": id.replace("spotify:artist:", "https://open.spotify.com/artist/")})
}

/// The test delivers each artist reply at a chosen time. Foreground requests still answer.
fn fake(message: &Value) -> Vec<Value> {
    let id = &message["id"];
    match message["type"].as_str() {
        Some("hello") => vec![json!({"type": "hello", "protocol": 1,
            "capabilities": ["search", "browse", "resolve", "account", "play"]})],
        Some("account") => vec![json!({"type": "account", "id": id,
            "signedIn": message["action"] != "signOut"})],
        Some("search") => vec![json!({"type": "results", "id": id,
            "tracks": [track(SONG, FIRST), track(OTHER, SECOND)]})],
        Some("resolve") if message["url"] == SONG => {
            vec![json!({"type": "results", "id": id, "tracks": [track(SONG, FIRST)]})]
        }
        Some("play") => vec![playback(message, "playing", 4_000)],
        _ => Vec::new(),
    }
}

fn connected(tag: &str) -> Harness {
    let mut h = Harness::new(tag, &[(SPOTIFY_ADDON, SPOTIFY_SOURCE, fake)]);
    let path = h.folder(SPOTIFY_ADDON).join(MANIFEST_FILE);
    let mut manifest: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    manifest["provider"]["capabilities"]
        .as_array_mut()
        .unwrap()
        .push(json!("resolve"));
    std::fs::write(path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    h.addons.start(h.now);
    h.switch(SPOTIFY_ADDON, true);
    h.until(|out| {
        account_of(out, SPOTIFY_ADDON).is_some_and(|a| a.state == AccountState::SignedIn)
    });
    h
}

fn spotify(id: &str) -> TrackIdentity {
    TrackIdentity::Addon(AddonTrackRef::new(SPOTIFY_SOURCE, id).unwrap())
}

fn soundcloud(owner: &str, track: &str) -> TrackIdentity {
    TrackIdentity::SoundCloud(
        Permalink::parse(&format!("https://soundcloud.com/{owner}/{track}")).unwrap(),
    )
}

fn running(h: &Harness) -> &Running {
    h.addons.slots[SPOTIFY_ADDON].running.as_ref().unwrap()
}

fn picture_id(h: &Harness) -> Option<u32> {
    running(h).pending.iter().find_map(|(&id, p)| {
        matches!(p.request, Request::DiscordArtist | Request::DiscordTrack).then_some(id)
    })
}

fn search(h: &mut Harness, query_id: u32) -> Vec<TrackMeta> {
    h.request(AddonRequest::Search {
        query_id,
        source: SPOTIFY_SOURCE.into(),
        query: "song".into(),
    });
    h.until(|out| !results(out).is_empty())
        .into_iter()
        .find_map(|message| match message {
            Outbound::ProviderSearchResults {
                query_id: id,
                tracks,
                ..
            } if id == query_id => Some(tracks),
            _ => None,
        })
        .unwrap()
}

fn reply(h: &mut Harness, message: Value) -> Vec<Outbound> {
    h.addons.event(
        AddonEvent {
            id: SPOTIFY_ADDON.into(),
            run: running(h).run,
            kind: EventKind::Message(Box::new(serde_json::from_value(message).unwrap())),
        },
        h.now,
    )
}

fn photo_reply(h: &mut Harness, id: u32, artist: &str, url: Option<&str>) -> Vec<Outbound> {
    reply(
        h,
        json!({"type": "artist", "id": id, "artist": profile(artist, url), "tracks": [], "collections": []}),
    )
}

fn fetch_spotify(h: &mut Harness, song: &TrackIdentity) -> u32 {
    assert_eq!(h.addons.request_artist_picture(song, h.now), None);
    let id = picture_id(h).expect("a Discord artist request left Banana");
    assert!(matches!(
        running(h).pending[&id].request,
        Request::DiscordArtist
    ));
    id
}

fn snapshot(song: TrackIdentity, position: u32) -> QueueSnapshot {
    let mut snapshot = sample_snapshot("Song", "Band", None, true, position, Some(200_000));
    if let QueueSnapshot::Open {
        current: Some(view),
        ..
    } = &mut snapshot
    {
        view.entry.track.identity = song;
    }
    snapshot
}

fn prove_card_and_preview(addons: &Addons, snapshot: &QueueSnapshot, expected: &str) {
    let card = DiscordCard {
        small_image: SmallImage::Artist,
        ..DiscordCard::default()
    };
    let picture = |song: &TrackIdentity| addons.artist_picture(song).map(str::to_owned);
    let presence = presence_from_snapshot(snapshot, card, |_| None, picture).unwrap();
    let activity = activity_payload(Some(&presence), 42, 7, 1_000_000);
    assert_eq!(
        activity["args"]["activity"]["assets"]["small_image"],
        expected
    );
    let mut preview = preview_from_snapshot(snapshot, card, |_| None, picture).unwrap();
    let mut art = ArtistPicture::default();
    assert_eq!(
        art.wanted(preview.artist_address(), |_| true).as_deref(),
        Some(expected)
    );
    art.arrived(expected, Some(PATH.to_owned()));
    art.attach(&mut preview);
    assert_eq!(preview_payload(Some(&preview), 0)["artistArt"], PATH);
}

#[test]
fn discord_artist_spotify_first_credit_late_answer_and_no_photo() {
    let mut h = connected("discord-artist-spotify");
    search(&mut h, 1);
    let song = spotify(SONG);
    let other = spotify(OTHER);
    let id = fetch_spotify(&mut h, &song);
    h.addons.request_artist_picture(&other, h.now);
    assert_eq!(picture_id(&h), Some(id), "one at a time");
    assert!(
        photo_reply(&mut h, id, FIRST, Some(PHOTO)).is_empty(),
        "no page event"
    );
    assert_eq!(
        h.addons.artist_picture(&other),
        None,
        "a late reply cannot land on the next song"
    );
    let id = fetch_spotify(&mut h, &other);
    assert!(photo_reply(&mut h, id, SECOND, None).is_empty());
    for item in [&song, &other] {
        h.addons.request_artist_picture(item, h.now);
        assert_eq!(picture_id(&h), None, "remember both hits and misses");
    }
    prove_card_and_preview(&h.addons, &snapshot(song, 4_000), PHOTO);
}

#[test]
fn discord_artist_spotify_saved_track_and_page_picture() {
    let mut h = connected("discord-artist-resume");
    let song = spotify(SONG);
    let other = spotify(OTHER);
    h.addons.request_artist_picture(&song, h.now);
    let id = picture_id(&h).unwrap();
    assert!(matches!(
        running(&h).pending[&id].request,
        Request::DiscordTrack
    ));
    let event = h.events.recv_timeout(PATIENCE).unwrap();
    assert!(
        h.addons.event(event, h.now).is_empty(),
        "Resolve is private to the card"
    );
    let id = fetch_spotify(&mut h, &song);
    assert!(photo_reply(&mut h, id, FIRST, Some(PHOTO)).is_empty());
    search(&mut h, 42);
    h.request(AddonRequest::Artist {
        query_id: 12,
        source: SPOTIFY_SOURCE.into(),
        target: SECOND.into(),
        shelf: false,
    });
    let (&id, _) = running(&h).pending.iter().next().unwrap();
    assert!(matches!(
        photo_reply(&mut h, id, SECOND, Some(PHOTO)).as_slice(),
        [Outbound::ProviderArtist { query_id: 12, .. }]
    ));
    assert_eq!(h.addons.artist_picture(&other), Some(PHOTO));
    h.addons.request_artist_picture(&other, h.now);
    assert_eq!(
        picture_id(&h),
        None,
        "the open artist page already supplied the photo"
    );
}

#[test]
fn discord_artist_spotify_foreground_requests_and_sign_out() {
    let mut h = connected("discord-artist-foreground");
    let mut tracks = search(&mut h, 1);
    let song = spotify(SONG);
    let other = spotify(OTHER);
    let id = fetch_spotify(&mut h, &song);
    let track = tracks.pop().unwrap();
    command(
        &mut h,
        PlayerCommand::LoadWindow(PlayerWindow {
            rev: WindowRev(3),
            current: Some(banana_core::player::WindowSlot {
                entry: ENTRY(),
                track,
            }),
            next: [None, None],
            playing: true,
            position_ms: 0,
        }),
    );
    reports_until(&mut h, |out| {
        out.contains(&PlayerReport::Started { entry: ENTRY() })
    });
    search(&mut h, 2);
    assert_eq!(
        picture_id(&h),
        Some(id),
        "Play and search left while the artist reply was held"
    );
    assert!(photo_reply(&mut h, id, FIRST, Some(PHOTO)).is_empty());
    let id = fetch_spotify(&mut h, &other);
    ask_spotify(&mut h, false);
    assert_eq!(
        h.addons.artist_picture(&song),
        None,
        "sign-out clears the picture at once"
    );
    assert!(photo_reply(&mut h, id, SECOND, Some(PHOTO)).is_empty());
    h.until(|out| {
        account_of(out, SPOTIFY_ADDON).is_some_and(|a| a.state == AccountState::SignedOut)
    });
    h.addons.request_artist_picture(&other, h.now);
    assert_eq!(picture_id(&h), None);
    assert_eq!(
        h.addons.artist_picture(&other),
        None,
        "the late reply did not refill the cache"
    );
}

#[test]
fn discord_artist_spotify_waits_for_user_requests_and_service_limits() {
    let mut h = connected("discord-artist-limits");
    search(&mut h, 1);
    let song = spotify(SONG);
    h.request(AddonRequest::Artist {
        query_id: 7,
        source: SPOTIFY_SOURCE.into(),
        target: FIRST.into(),
        shelf: false,
    });
    let (&foreground, _) = running(&h).pending.iter().next().unwrap();
    h.addons.request_artist_picture(&song, h.now);
    assert_eq!(picture_id(&h), None, "the page goes first");
    reply(
        &mut h,
        json!({"type": "error", "id": foreground, "code": "rateLimited"}),
    );
    h.addons
        .request_artist_picture(&song, h.now + LIMIT_REST - Duration::from_secs(1));
    assert_eq!(picture_id(&h), None, "obeys a rate limit from any request");
    h.now += LIMIT_REST;
    let id = fetch_spotify(&mut h, &song);
    reply(
        &mut h,
        json!({"type": "error", "id": id, "code": "offline"}),
    );
    h.now += Duration::from_secs(59);
    h.addons.request_artist_picture(&song, h.now);
    assert_eq!(picture_id(&h), None);
    h.now += Duration::from_secs(1);
    let id = fetch_spotify(&mut h, &song);
    reply(&mut h, json!({"type": "error", "id": id, "code": "failed"}));
    h.addons.request_artist_picture(&song, h.now + LIMIT_REST);
    assert_eq!(picture_id(&h), None, "at most one retry");
}

#[test]
fn discord_artist_spotify_timeout_and_signed_out_are_private() {
    let mut h = connected("discord-artist-timeout");
    search(&mut h, 1);
    let song = spotify(SONG);
    let id = fetch_spotify(&mut h, &song);
    h.now += REQUEST_TIMEOUT;
    assert!(h.addons.tick(h.now).is_empty());
    assert!(photo_reply(&mut h, id, FIRST, Some(PHOTO)).is_empty());
    assert_eq!(h.addons.artist_picture(&song), None);
    h.now += Duration::from_secs(59);
    h.addons.request_artist_picture(&song, h.now);
    assert_eq!(picture_id(&h), None);
    h.now += Duration::from_secs(1);
    let id = fetch_spotify(&mut h, &song);
    assert!(
        reply(
            &mut h,
            json!({"type": "error", "id": id, "code": "signedOut"})
        )
        .is_empty()
    );
    h.until(|out| account_of(out, SPOTIFY_ADDON).is_some());
    h.addons.request_artist_picture(&song, h.now + LIMIT_REST);
    assert_eq!(
        picture_id(&h),
        None,
        "SignedOut never retries, even if the account still claims signed in"
    );
}

#[test]
fn discord_artist_listening_waits_for_real_playback_and_artist_choice() {
    let mut listening = crate::addons::artist_pictures::ArtistListening::default();
    let now = Instant::now();
    let mut queue = snapshot(spotify(SONG), 60_000);
    assert_eq!(listening.ready(&queue, true, SmallImage::Artist, now), None);
    assert_eq!(
        listening.ready(
            &queue,
            true,
            SmallImage::Artist,
            now + Duration::from_secs(4)
        ),
        None
    );
    if let QueueSnapshot::Open {
        position_ms,
        play_pending,
        ..
    } = &mut queue
    {
        *position_ms += 1_000;
        *play_pending = true;
    }
    assert_eq!(
        listening.ready(
            &queue,
            true,
            SmallImage::Artist,
            now + Duration::from_secs(4)
        ),
        None
    );
    if let QueueSnapshot::Open { play_pending, .. } = &mut queue {
        *play_pending = false;
    }
    let now = now + Duration::from_secs(5);
    assert_eq!(listening.ready(&queue, true, SmallImage::Artist, now), None);
    let next = snapshot(spotify(SONG), 64_000);
    assert_eq!(
        listening.ready(
            &next,
            true,
            SmallImage::Artist,
            now + Duration::from_secs(2)
        ),
        None
    );
    for (enabled, choice) in [
        (false, SmallImage::Artist),
        (true, SmallImage::Logo),
        (true, SmallImage::None),
    ] {
        assert_eq!(
            listening.ready(&next, enabled, choice, now + Duration::from_secs(3)),
            None
        );
    }
    assert_eq!(
        listening.ready(
            &next,
            true,
            SmallImage::Artist,
            now + Duration::from_secs(3)
        ),
        Some(&spotify(SONG))
    );

    let mut skipped = snapshot(soundcloud("dj", "next"), 0);
    if let QueueSnapshot::Open {
        current: Some(view),
        ..
    } = &mut skipped
    {
        view.entry.id = EntryId::from_raw(2);
    }
    assert_eq!(
        listening.ready(
            &skipped,
            true,
            SmallImage::Artist,
            now + Duration::from_secs(4)
        ),
        None
    );
}

#[test]
fn discord_artist_soundcloud_public_miss_rate_limit_and_card() {
    let mut h = Harness::new("discord-artist-sc", &[]);
    let song = soundcloud("dj", "first");
    let another = soundcloud("dj", "second");
    let other = soundcloud("band", "song");
    let ask = h.addons.request_artist_picture(&song, h.now).unwrap();
    assert_eq!(h.addons.request_artist_picture(&other, h.now), None);
    h.addons
        .soundcloud_artist_picture(&ask, Ok(Some(SC_PHOTO.into())), h.now);
    assert_eq!(h.addons.artist_picture(&other), None);
    assert_eq!(h.addons.artist_picture(&another), Some(SC_PHOTO));
    assert_eq!(h.addons.request_artist_picture(&another, h.now), None);
    let pending = h.addons.request_artist_picture(&other, h.now).unwrap();
    h.addons.soundcloud_artist_picture(
        &pending,
        Err(banana_api::ApiError::RateLimited {
            retry_after_ms: Some(90_000),
        }),
        h.now,
    );
    assert_eq!(
        h.addons
            .request_artist_picture(&other, h.now + Duration::from_secs(89)),
        None
    );
    h.now += Duration::from_secs(90);
    assert_eq!(
        h.addons.request_artist_picture(&other, h.now),
        Some(pending.clone())
    );
    h.addons.soundcloud_artist_picture(
        &pending,
        Ok(Some("https://i1.sndcdn.com/default_avatar.jpg".into())),
        h.now,
    );
    assert_eq!(h.addons.artist_picture(&other), None);
    assert_eq!(
        h.addons.request_artist_picture(&other, h.now + LIMIT_REST),
        None
    );
    prove_card_and_preview(&h.addons, &snapshot(song, 4_000), SC_PHOTO);
}

#[test]
fn discord_artist_spotify_refuses_wrong_profiles_and_untrusted_urls() {
    let mut h = connected("discord-artist-invalid");
    search(&mut h, 1);
    let song = spotify(SONG);
    let id = fetch_spotify(&mut h, &song);
    assert!(photo_reply(&mut h, id, SECOND, Some(PHOTO)).is_empty());
    assert_eq!(h.addons.artist_picture(&song), None);
    let other = spotify(OTHER);
    let id = fetch_spotify(&mut h, &other);
    let bad = PHOTO.replace("i.scdn.co", "i.scdn.co.example.test");
    assert!(photo_reply(&mut h, id, SECOND, Some(&bad)).is_empty());
    assert_eq!(h.addons.artist_picture(&other), None);
}

#[test]
fn discord_artist_spotify_does_not_retry_signed_out_and_disable_drops_photos() {
    let mut h = connected("discord-artist-off");
    search(&mut h, 1);
    let song = spotify(SONG);
    let other = spotify(OTHER);
    let id = fetch_spotify(&mut h, &song);
    assert!(photo_reply(&mut h, id, FIRST, Some(PHOTO)).is_empty());
    let id = fetch_spotify(&mut h, &other);
    assert!(
        reply(
            &mut h,
            json!({"type": "error", "id": id, "code": "signedOut"})
        )
        .is_empty()
    );
    h.until(|out| account_of(out, SPOTIFY_ADDON).is_some());
    h.addons.request_artist_picture(&other, h.now + LIMIT_REST);
    assert_eq!(
        picture_id(&h),
        None,
        "SignedOut did not use the retry budget"
    );
    h.switch(SPOTIFY_ADDON, false);
    assert_eq!(h.addons.artist_picture(&song), None);
}

#[test]
fn discord_artist_waits_again_after_seeking_back() {
    use crate::addons::artist_pictures::ArtistListening;

    let start = Instant::now();
    for choice_at_seek in [SmallImage::Artist, SmallImage::Logo] {
        let mut listening = ArtistListening::default();
        let mut ready = |seconds, position, image| {
            listening
                .ready(
                    &snapshot(spotify(SONG), position),
                    true,
                    image,
                    start + Duration::from_secs(seconds),
                )
                .is_some()
        };
        assert!(!ready(0, 60_000, SmallImage::Artist));
        assert!(!ready(1, 61_000, SmallImage::Artist));
        assert!(!ready(2, 0, choice_at_seek));
        assert!(!ready(4, 2_000, SmallImage::Artist));
        assert!(ready(5, 3_000, SmallImage::Artist));

        // A smaller seek can still land above the position at which the wait began.
        assert!(ready(7, 5_000, SmallImage::Artist));
        assert!(!ready(8, 4_000, SmallImage::Artist));
        assert!(!ready(10, 6_000, SmallImage::Artist));
        assert!(ready(11, 7_000, SmallImage::Artist));
    }
}

#[test]
fn discord_artist_late_reply_after_sign_out_then_back() {
    let mut h = connected("discord-artist-late-back");
    search(&mut h, 1);
    let song = spotify(SONG);
    let first_scope = h.addons.artist_picture_scope(&song).unwrap();
    let old = fetch_spotify(&mut h, &song);
    ask_spotify(&mut h, false);
    h.until(|out| {
        account_of(out, SPOTIFY_ADDON).is_some_and(|a| a.state == AccountState::SignedOut)
    });
    ask_spotify(&mut h, true);
    h.until(|out| {
        account_of(out, SPOTIFY_ADDON).is_some_and(|a| a.state == AccountState::SignedIn)
    });
    let scope = h.addons.artist_picture_scope(&song).unwrap();
    assert_ne!(scope, first_scope);
    assert!(photo_reply(&mut h, old, FIRST, Some(PHOTO)).is_empty());
    search(&mut h, 2);
    assert_eq!(h.addons.artist_picture(&song), None);
    let new = fetch_spotify(&mut h, &song);
    assert!(photo_reply(&mut h, new, FIRST, Some(PHOTO)).is_empty());
    assert_eq!(h.addons.artist_picture(&song), Some(PHOTO));
    assert_eq!(h.addons.artist_picture_scope(&song), Some(scope));
    h.switch(SPOTIFY_ADDON, false);
    assert_eq!(h.addons.artist_picture_scope(&song), None);
}

#[test]
fn discord_artist_removing_the_add_on_ends_its_picture_scope() {
    let mut h = connected("discord-artist-removed");
    search(&mut h, 1);
    let song = spotify(SONG);
    let id = fetch_spotify(&mut h, &song);
    assert!(photo_reply(&mut h, id, FIRST, Some(PHOTO)).is_empty());
    assert!(h.addons.artist_picture_scope(&song).is_some());
    h.uninstall(SPOTIFY_ADDON);
    assert_eq!(h.addons.artist_picture_scope(&song), None);
    assert_eq!(h.addons.artist_picture(&song), None);
}
