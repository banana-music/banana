//! Cards made from the covers named by a provider add-on.

use super::*;
use crate::{
    art::MemoryArt,
    discord_rpc::{activity_payload, presence_from_snapshot},
};
use banana_core::{discord::DiscordCard, queue::Origin, session::Command};
use banana_host::{HostMode, Router};

const ID: &str = "spotify-discord";

fn uri(n: u32) -> String {
    format!("spotify:track:{n:022}")
}
fn cover(n: u32) -> String {
    format!("https://i.scdn.co/image/ab67616d00001e02{n:024x}")
}
/// Five songs. The second has an invalid ID and is left out. The fourth has a cover from another site.
fn five(base: u32) -> Vec<Value> {
    (0..5).map(|k| { let n = base + k;
        json!({"id": if k == 1 { "spotify:track:short".to_owned() } else { uri(n) }, "title": format!("T{n}"), "artist": "Band", "durationMs": 200000,
               "artworkUrl": if k == 3 { "https://evil.test/image/ab67616d00001e0200000000000000000000000b".to_owned() } else { cover(n) }}) }).collect()
}
fn fake(message: &Value) -> Vec<Value> {
    let id = &message["id"];
    let own = "https://i.scdn.co/image/ab67616d00001e02ffffffffffffffffffffffff";
    match message["type"].as_str() {
        Some("hello") => vec![
            json!({"type": "hello", "protocol": 1, "capabilities": ["search", "resolve", "browse", "browseTracks", "account", "play", "library", "related"]}),
        ],
        Some("account") => {
            vec![json!({"type": "account", "id": id, "signedIn": true, "display": "Nate"})]
        }
        Some("search") => vec![json!({"type": "results", "id": id, "tracks": five(100)})],
        Some("artist") => vec![
            json!({"type": "artist", "id": id, "artist": {"id": "spotify:artist:0OdUWJ0sBjDrqHygGUXeCF", "name": "Band", "avatarUrl": own, "permalink": "https://open.spotify.com/artist/0OdUWJ0sBjDrqHygGUXeCF"}, "tracks": five(200), "collections": []}),
        ],
        Some("collection") => vec![
            json!({"type": "collection", "id": id, "collection": {"id": "spotify:album:4aawyAB9vmqN3uQ7FjRGTy", "title": "First", "kind": "album", "artist": "Band", "permalink": "https://open.spotify.com/album/4aawyAB9vmqN3uQ7FjRGTy", "artworkUrl": own}, "tracks": five(300)}),
        ],
        Some("artistTracks") => {
            vec![json!({"type": "artistTracks", "id": id, "tracks": five(400)})]
        }
        Some("library") => vec![json!({"type": "library", "id": id, "tracks": five(500)})],
        Some("related") => vec![json!({"type": "results", "id": id, "tracks": five(600)})],
        _ => Vec::new(),
    }
}

#[test]
fn the_card_keeps_the_right_spotify_cover_for_each_browse_route_after_eviction() {
    let mut harness = Harness::new("spotify-discord-covers", &[(ID, "spotify", fake)]);
    let manifest = json!({"schema": 1, "id": ID, "name": "Add-on look", "version": "0.1.0", "kind": "provider",
        "disclaimer": "Probably not allowed by the service. Use at your own risk.",
        "provider": {"source": "spotify", "executable": format!("bin/{PROGRAM}"), "capabilities": ["search", "resolve", "browse", "browseTracks", "account", "play", "library", "related"]}});
    std::fs::write(
        harness.folder(ID).join(MANIFEST_FILE),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();
    harness.addons.start(harness.now);
    harness.switch(ID, true);
    harness.until(|out| account_of(out, ID).is_some_and(|a| a.state == AccountState::SignedIn));
    let art = Arc::new(MemoryArt::default());
    let asked = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen = Arc::clone(&asked);
    harness.addons.covers = Some(Covers::with_fetch(
        Arc::clone(&art),
        Arc::new(move |url| {
            seen.lock().unwrap().push(url.to_owned());
            Ok(picture(url))
        }),
    ));
    let mut router = Router::new(HostMode::Demo);
    router.enable_addons();
    let s = || "spotify".to_owned();
    let album = || "spotify:album:4aawyAB9vmqN3uQ7FjRGTy".to_owned();
    let list = || "spotify:playlist:37i9dQZF1DXcBWIGoYBM5M".to_owned();
    let ways = [
        (
            "search",
            100,
            AddonRequest::Search {
                query_id: 1,
                source: s(),
                query: "q".into(),
            },
        ),
        (
            "artist",
            200,
            AddonRequest::Artist {
                query_id: 2,
                source: s(),
                target: "spotify:artist:0OdUWJ0sBjDrqHygGUXeCF".into(),
                shelf: false,
            },
        ),
        (
            "album",
            300,
            AddonRequest::Collection {
                query_id: 3,
                source: s(),
                target: album(),
                cover_only: false,
            },
        ),
        (
            "playlist",
            400,
            AddonRequest::ArtistTracks {
                query_id: 4,
                source: s(),
                target: list(),
                cursor: None,
            },
        ),
        (
            "likes",
            500,
            AddonRequest::Library {
                query_id: 5,
                source: s(),
                list: banana_ipc::LibraryList::Likes,
                cursor: None,
            },
        ),
        (
            "related",
            600,
            AddonRequest::Related {
                query_id: 6,
                source: s(),
                target: uri(1),
            },
        ),
    ];
    let mut found = Vec::new();
    for (way, base, request) in ways {
        let mut out = harness.request(request);
        assert!(out.is_empty(), "{way}: {out:?}");
        let own = usize::from(matches!(way, "artist" | "album"));
        out.extend(harness.until(|out| {
            out.iter()
                .map(|m| match m {
                    Outbound::ProviderBrowseArt { covers, .. }
                    | Outbound::ProviderSearchArt { covers, .. } => covers.len(),
                    _ => 0,
                })
                .sum::<usize>()
                == 3 + own
        }));
        let tracks = out
            .iter()
            .find_map(|m| match m {
                Outbound::ProviderSearchResults { tracks, .. }
                | Outbound::ProviderArtist { tracks, .. }
                | Outbound::ProviderCollection { tracks, .. }
                | Outbound::ProviderArtistTracks { tracks, .. }
                | Outbound::ProviderLibrary { tracks, .. }
                | Outbound::ProviderRelated { tracks, .. } => Some(tracks.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(tracks.len(), 4, "{way}");
        for one in out {
            router.allow_addon_tracks(&[one]);
        }
        found.push((way, base, tracks));
    }
    // A longer browse has filled the image list since these replies arrived.
    for n in 1_000..1_000 + crate::art::THUMB_ART_CAP as u32 {
        art.insert_from("spotify", &cover(n), crate::art::ArtKind::Jpeg, vec![1]);
    }
    let mut n = 0;
    for _ in 0..2 {
        for (way, base, tracks) in &found {
            for (track, k) in tracks.iter().zip([0u32, 2, 3, 4]) {
                router.relay(banana_ipc::Inbound::Command(Command::PlayNow {
                    track: track.clone(),
                    origin: Origin::Pick,
                }));
                for on in [true, false] {
                    let song = presence_from_snapshot(
                        &router.current_with_art(),
                        DiscordCard {
                            cover: on,
                            ..DiscordCard::default()
                        },
                        |p| art.address_of(p),
                        |_| None,
                    );
                    let card = activity_payload(song.as_ref(), 1, 1, 0);
                    let text = card.to_string();
                    assert!(text.contains(track.title.as_str()));
                    let image = card["args"]["activity"]["assets"]["large_image"]
                        .as_str()
                        .unwrap_or_default();
                    if on && k != 3 {
                        assert_eq!(image, cover(base + k), "{way} {k}");
                        n += 1;
                    } else {
                        assert!(
                            !text.contains("scdn") && !text.contains("evil"),
                            "{way} {k} {text}"
                        );
                    }
                }
            }
        }
    }
    assert!(
        asked
            .lock()
            .unwrap()
            .iter()
            .all(|url| url.starts_with("https://i.scdn.co/image/"))
    );
    assert_eq!(n, 36);
}

#[test]
fn a_spotify_cover_named_again_after_the_add_on_leaves_keeps_its_address() {
    for (off, welcome_after_reply) in [(false, false), (true, false), (true, true)] {
        let art = Arc::new(MemoryArt::default());
        let never_download = |_: &str| Err(banana_api::ApiError::Offline);
        let covers = Covers::with_fetch(Arc::clone(&art), Arc::new(never_download));
        let sink: EventSink = Arc::new(|_| true);
        let add = |n| art.insert_from("spotify", &cover(n), crate::art::ArtKind::Jpeg, vec![1]);
        let named_again = add(0);
        let left_alone = add(1);

        covers.let_go("spotify", off);
        if off && !welcome_after_reply {
            covers.welcome("spotify");
        }
        let address = cover(0);
        covers.expect("spotify", 1);
        let answer = covers.start("spotify", 1, &[(None, 0, address.clone())], &sink);
        let Some(Outbound::ProviderSearchArt { covers: held, .. }) = answer else {
            panic!("the held cover should come back without a download");
        };
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].art_url, named_again);
        assert_eq!(
            art.address_of(&named_again).as_deref(),
            Some(address.as_str())
        );
        if welcome_after_reply {
            covers.welcome("spotify");
        }

        for n in 2..2 + u32::try_from(crate::art::THUMB_ART_CAP).unwrap() {
            add(n);
        }
        assert!(!art.holds(&named_again) && !art.holds(&left_alone));
        assert_eq!(art.address_of(&named_again), Some(address));
        assert_eq!(art.address_of(&left_alone), None);
    }
}

#[test]
fn soundcloud_still_sends_the_right_cover_to_discord() {
    fn sc(message: &Value) -> Vec<Value> {
        match message["type"].as_str() {
            Some("hello") => {
                vec![json!({"type": "hello", "protocol": 1, "capabilities": ["search"]})]
            }
            Some("search") => vec![json!({"type": "results", "id": message["id"], "tracks": [
                {"id": "sc-0", "title": "A", "artist": "Up", "permalink": "https://soundcloud.com/up/a", "artworkUrl": "https://i1.sndcdn.com/artworks-a-large.jpg"},
                {"id": "sc-1", "title": "B", "artist": "Up", "permalink": "https://soundcloud.com/up/b", "artworkUrl": "https://i1.sndcdn.com/artworks-b-large.jpg"}]})],
            _ => Vec::new(),
        }
    }
    let mut harness = Harness::new("soundcloud-discord-covers", &[("covers", "soundcloud", sc)]);
    let art = Arc::new(MemoryArt::default());
    harness.addons.covers = Some(Covers::with_fetch(
        Arc::clone(&art),
        Arc::new(|url| Ok(picture(url))),
    ));
    harness.addons.start(harness.now);
    harness.switch("covers", true);
    harness.until(|out| list(out).is_some_and(|all| all.iter().any(|a| a.state == AddonState::On)));
    let mut router = Router::new(HostMode::Demo);
    router.enable_soundcloud();
    router.enable_addons();
    harness.search(1, "q");
    let out = harness.until(|out| {
        out.iter()
            .map(|m| match m {
                Outbound::ProviderSearchArt { covers, .. } => covers.len(),
                _ => 0,
            })
            .sum::<usize>()
            == 2
    });
    router.allow_addon_tracks(&out);
    for name in ["a", "b", "a"] {
        let track = out
            .iter()
            .find_map(|m| match m {
                Outbound::ProviderSearchResults { tracks, .. } => tracks
                    .iter()
                    .find(|t| t.title.as_str().eq_ignore_ascii_case(name))
                    .cloned(),
                _ => None,
            })
            .unwrap();
        router.relay(banana_ipc::Inbound::Command(Command::PlayNow {
            track,
            origin: Origin::Pick,
        }));
        let song = presence_from_snapshot(
            &router.current_with_art(),
            DiscordCard::default(),
            |p| art.address_of(p),
            |_| None,
        );
        let card = activity_payload(song.as_ref(), 1, 1, 0);
        assert_eq!(
            card["args"]["activity"]["assets"]["large_image"],
            format!("https://i1.sndcdn.com/artworks-{name}-t300x300.jpg")
        );
    }
}
