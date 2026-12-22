use super::*;
use banana_ipc::{AppleFavoriteResult as Told, AppleLibraryWrite as Write};

fn playlist() -> ResourceRef {
    ResourceRef {
        provider: ResourceProvider::AppleMusic,
        namespace: ResourceNamespace::Library,
        kind: ResourceKind::Playlist,
        id: "d4".into(),
    }
}

fn add(songs: &[&str]) -> Write {
    Write::AddToPlaylist {
        playlist: playlist(),
        songs: songs.iter().map(|song| (*song).to_owned()).collect(),
    }
}

fn ask(router: &mut Router, id: u32, write: Write) -> Vec<Outbound> {
    router.relay_with_id(id, Inbound::AppleLibraryWrite(write))
}

fn told(out: &[Outbound]) -> Vec<(u32, Told)> {
    out.iter()
        .filter_map(|message| match message {
            Outbound::AppleLibraryWrite { request, result } => Some((*request, *result)),
            _ => None,
        })
        .collect()
}

fn asked(router: &mut Router) -> Vec<AppleRequest> {
    router
        .take_apple_requests()
        .into_iter()
        .filter(|request| matches!(request, AppleRequest::LibraryWrite { .. }))
        .collect()
}

#[test]
fn a_change_needs_a_connection_and_songs_the_page_was_given() {
    let (mut router, _) = router();
    found(&mut router, &[apple("100", "Song"), apple("101", "Other")]);
    router.take_apple_requests();
    let out = ask(&mut router, 3, add(&["100", "999"]));
    assert_eq!(
        told(&out),
        [(3, Told::NotListed)],
        "one unknown song is enough"
    );
    assert!(asked(&mut router).is_empty());
    assert!(ask(&mut router, 4, add(&["101", "100"])).is_empty());
    assert_eq!(
        asked(&mut router),
        [AppleRequest::LibraryWrite {
            request: 4,
            write: add(&["101", "100"])
        }]
    );
    router.apple_event(AppleEvent::Status {
        state: AppleState::Recovering,
        reason: None,
    });
    let named = Write::NewPlaylist {
        name: "Mine".into(),
        songs: Vec::new(),
    };
    assert_eq!(
        told(&ask(&mut router, 5, named)),
        [(5, Told::AppleUnavailable)]
    );
    assert!(asked(&mut router).is_empty());
}

#[test]
fn a_change_is_answered_once_and_shares_the_waiting_limit_with_likes() {
    let (mut router, _) = router();
    found(&mut router, &[apple("100", "Song")]);
    router.relay_with_id(1, Inbound::AppleFavorite { song: cid("100") });
    for id in 2..=APPLE_FAVORITE_REQUESTS as u32 {
        assert!(ask(&mut router, id, add(&["100"])).is_empty());
    }
    assert_eq!(
        told(&ask(&mut router, 50, add(&["100"]))),
        [(50, Told::AppleBusy)]
    );
    let answer = |request| AppleEvent::LibraryWrite {
        request,
        result: Told::Added,
    };
    assert!(
        router.apple_event(answer(1)).is_empty(),
        "a like is not a change"
    );
    assert_eq!(told(&router.apple_event(answer(2))), [(2, Told::Added)]);
    assert!(router.apple_event(answer(2)).is_empty());
}

#[test]
fn another_account_ends_waiting_changes() {
    for next in [
        AppleAccount::SignedOut,
        AppleAccount::SignedIn(evidence("us", "bb")),
    ] {
        let (mut router, _) = router();
        router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
            "us", "aa",
        ))));
        found(&mut router, &[apple("100", "Song")]);
        ask(&mut router, 4, add(&["100"]));
        let out = router.apple_event(AppleEvent::Account(next));
        assert_eq!(told(&out), [(4, Told::AppleUnavailable)]);
        assert!(asked(&mut router).is_empty());
    }
}

#[test]
fn a_lost_connection_or_sign_in_answers_every_waiting_change_and_frees_its_place() {
    for lost in [
        AppleEvent::Status {
            state: AppleState::Recovering,
            reason: None,
        },
        AppleEvent::Account(AppleAccount::Expired),
    ] {
        let (mut router, _) = router();
        router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
            "us", "aa",
        ))));
        found(&mut router, &[apple("100", "Song")]);
        ask(&mut router, 1, add(&["100"]));
        assert_eq!(asked(&mut router).len(), 1, "the worker has this one");
        ask(&mut router, 2, add(&["100"]));
        router.relay_with_id(3, Inbound::AppleFavorite { song: cid("100") });
        let out = router.apple_event(lost);
        assert_eq!(
            told(&out),
            [(1, Told::Unconfirmed), (2, Told::AppleUnavailable)]
        );
        assert!(out.iter().any(|message| matches!(
            message,
            Outbound::AppleFavorite {
                request: 3,
                result: Told::AppleUnavailable
            }
        )));
        assert!(asked(&mut router).is_empty(), "taken back from the worker");
        router.apple_event(AppleEvent::Status {
            state: AppleState::Connected,
            reason: None,
        });
        for id in 10..10 + APPLE_FAVORITE_REQUESTS as u32 {
            assert!(
                ask(&mut router, id, add(&["100"])).is_empty(),
                "every place is free"
            );
        }
    }
}

/// Taking a favorite back follows the rules of adding one: a connection, and a song or artist the page was given.
#[test]
fn only_a_song_or_artist_the_page_was_given_can_stop_being_a_favorite() {
    let (mut router, _) = router();
    found(&mut router, &[apple("100", "Song")]);
    router.apple.artists.insert(cid("5765"));
    router.take_apple_requests();
    let song = |id: &str| Write::UnfavoriteSong { song: id.into() };
    let artist = |id: &str| Write::UnfavoriteArtist { artist: id.into() };
    for (id, write) in [(3, song("999")), (4, artist("999"))] {
        assert_eq!(told(&ask(&mut router, id, write)), [(id, Told::NotListed)]);
    }
    assert!(asked(&mut router).is_empty());
    for (id, write) in [(5, song("100")), (6, artist("5765"))] {
        assert!(ask(&mut router, id, write.clone()).is_empty());
        assert_eq!(
            asked(&mut router),
            [AppleRequest::LibraryWrite { request: id, write }]
        );
    }
    ask(&mut router, 7, song("100"));
    let out = router.apple_event(AppleEvent::Status {
        state: AppleState::Recovering,
        reason: None,
    });
    assert_eq!(
        told(&out),
        [
            (5, Told::Unconfirmed),
            (6, Told::Unconfirmed),
            (7, Told::AppleUnavailable)
        ]
    );
    assert!(asked(&mut router).is_empty(), "taken back from the worker");
    assert_eq!(
        told(&ask(&mut router, 8, song("100"))),
        [(8, Told::AppleUnavailable)]
    );
}

#[test]
fn only_an_artist_the_page_was_given_can_become_a_favorite() {
    let (mut router, _) = router();
    router.apple.artists.insert(cid("5765"));
    let artist = |id: &str| Write::FavoriteArtist { artist: id.into() };
    assert_eq!(
        told(&ask(&mut router, 3, artist("999"))),
        [(3, Told::NotListed)]
    );
    assert!(ask(&mut router, 4, artist("5765")).is_empty());
    assert_eq!(
        asked(&mut router),
        [AppleRequest::LibraryWrite {
            request: 4,
            write: artist("5765")
        }]
    );
    router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
        "us", "aa",
    ))));
    router.apple_event(AppleEvent::Account(AppleAccount::SignedOut));
    assert_eq!(
        told(&ask(&mut router, 5, artist("5765"))),
        [(5, Told::NotListed)],
        "it went with the account"
    );
}
