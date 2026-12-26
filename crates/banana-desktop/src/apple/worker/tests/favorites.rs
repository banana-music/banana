use super::*;
use banana_ipc::AppleFavoriteResult as Told;

fn like(request: u32, song: &str) -> WorkerMsg {
    WorkerMsg::Requests(vec![AppleRequest::Favorite {
        request,
        song: CatalogId::new(song).expect("id"),
    }])
}

fn told(out: &[WorkerOut]) -> Vec<(u32, Told)> {
    events(out)
        .into_iter()
        .filter_map(|event| match event {
            AppleEvent::Favorite { request, result } => Some((*request, *result)),
            _ => None,
        })
        .collect()
}

fn signed_in(timeout: Duration) -> Rig {
    let mut rig = new_rig_with_config(&[], 4, timeout);
    rig.send(auth(AuthState::SignedIn));
    rig.until(|seen| evidence_events(seen) == 1);
    rig
}

fn sent(rig: &Rig) -> Vec<String> {
    rig.link.0.lock().unwrap().favorites_sent.clone()
}

fn checks(rig: &Rig) -> usize {
    rig.link.0.lock().unwrap().favorite_checks
}

#[test]
fn a_like_is_written_once_and_told() {
    let mut rig = signed_in(Duration::from_secs(5));
    let mut out = rig.send(like(7, "101"));
    out.extend(rig.until(|seen| !told(seen).is_empty()));
    assert_eq!(told(&out), [(7, Told::Added)]);
    rig.drain(Duration::from_millis(60));
    assert_eq!(sent(&rig), ["101"]);
    assert_eq!(checks(&rig), 0, "a clear answer needs no second look");
}

/// Liked songs shows the favorites Apple has, so a like or an unlike makes the page kept here out of date.
#[test]
fn the_favorites_are_read_again_after_a_like_or_an_unlike() {
    let mut rig = signed_in(Duration::from_secs(5));
    let open = |rig: &mut Rig, id: u32| {
        rig.browse(id, req(AppleBrowseView::Favorites));
        let sent = rig.browse_sent();
        sent.iter()
            .filter(|read| read.0 == "favoriteTracks")
            .count()
    };
    assert_eq!(open(&mut rig, 201), 1);
    assert_eq!(open(&mut rig, 202), 1, "the cached page");
    rig.send(like(7, "101"));
    rig.until(|seen| !told(seen).is_empty());
    assert_eq!(open(&mut rig, 203), 2);
    rig.send(WorkerMsg::Requests(vec![AppleRequest::LibraryWrite {
        request: 8,
        write: banana_ipc::AppleLibraryWrite::UnfavoriteSong {
            song: "101".to_owned(),
        },
    }]));
    rig.until(|seen| {
        events(seen)
            .into_iter()
            .any(|event| matches!(event, AppleEvent::LibraryWrite { request: 8, .. }))
    });
    assert_eq!(open(&mut rig, 204), 3);
}

#[test]
fn apples_refusals_are_told_apart_from_a_rate_limit_and_nothing_is_sent_again() {
    for (status, expected) in [
        (400, Told::Refused),
        (401, Told::Refused),
        (403, Told::Refused),
        (404, Told::Refused),
        (429, Told::AppleBusy),
    ] {
        let mut rig = signed_in(Duration::from_secs(5));
        rig.link
            .0
            .lock()
            .unwrap()
            .favorite_replies
            .push_back(Some(status));
        rig.send(like(7, "101"));
        let out = rig.until(|seen| !told(seen).is_empty());
        assert_eq!(told(&out), [(7, expected)], "{status}");
        rig.drain(Duration::from_millis(60));
        assert_eq!(sent(&rig), ["101"], "{status}");
        assert_eq!(checks(&rig), 0, "{status}");
    }
}

/// After a timeout, a server error or a failure on the way nobody knows whether Apple kept the like: one read, no resend.
#[test]
fn an_unclear_answer_is_checked_once_and_never_sent_again() {
    for reply in [None, Some(408), Some(500), Some(0)] {
        for (kept, expected) in [
            (Some(true), Told::Added),
            (Some(false), Told::Unconfirmed),
            (None, Told::Unconfirmed),
        ] {
            let timeout = if reply.is_none() {
                Duration::from_millis(150)
            } else {
                Duration::from_secs(30)
            };
            let mut rig = signed_in(timeout);
            {
                let mut a = rig.link.0.lock().unwrap();
                a.favorite_silent = reply.is_none();
                a.favorite_replies.push_back(reply);
                a.in_favorites = kept;
            }
            rig.send(like(7, "101"));
            let out = rig.until(|seen| !told(seen).is_empty());
            assert_eq!(told(&out), [(7, expected)], "{reply:?} {kept:?}");
            rig.drain(Duration::from_millis(60));
            assert_eq!(sent(&rig), ["101"]);
            assert_eq!(checks(&rig), 1);
        }
    }
}

#[test]
fn likes_go_one_at_a_time_in_the_order_of_the_clicks() {
    let mut rig = signed_in(Duration::from_secs(30));
    rig.link.0.lock().unwrap().hold_next_favorite = true;
    rig.send(like(7, "101"));
    rig.send(like(8, "102"));
    rig.drain(Duration::from_millis(60));
    assert_eq!(sent(&rig), ["101"], "the second waits for the first");
    {
        let mut answers = rig.link.0.lock().unwrap();
        let reply = answers
            .held_favorite
            .take()
            .expect("held first like answer");
        answers.inbox.push_back(reply);
    }
    let out = rig.until(|seen| told(seen).len() == 2);
    assert_eq!(told(&out), [(7, Told::Added), (8, Told::Added)]);
    assert_eq!(sent(&rig), ["101", "102"]);
    assert_eq!(checks(&rig), 0);
}

#[test]
fn a_like_waits_for_a_free_slot_and_is_told_busy_when_none_comes() {
    let mut rig = new_rig_with_config(&[], 1, Duration::from_secs(30));
    rig.send(auth(AuthState::SignedIn));
    rig.until(|seen| evidence_events(seen) == 1);
    rig.link.0.lock().unwrap().hold_search = true;
    rig.send(search(3));
    let out = rig.send(like(7, "101"));
    assert!(told(&out).is_empty());
    assert!(sent(&rig).is_empty(), "the only slot is taken");
    rig.release_search();
    let out = rig.until(|seen| !told(seen).is_empty());
    assert_eq!(told(&out), [(7, Told::Added)]);
}

#[test]
fn a_like_is_not_sent_without_a_sign_in_or_into_the_next_account() {
    let mut rig = new_rig(&[]);
    let out = rig.send(like(7, "101"));
    assert_eq!(told(&out), [(7, Told::AppleUnavailable)]);
    assert!(sent(&rig).is_empty());

    // A like left over from the old account must time out within the drain below.
    let mut rig = signed_in(Duration::from_millis(300));
    rig.link.0.lock().unwrap().favorite_silent = true;
    rig.send(like(7, "101"));
    rig.send(like(8, "102"));
    rig.send(auth(AuthState::SignedOut));
    rig.link.0.lock().unwrap().favorite_silent = false;
    rig.send(auth(AuthState::SignedIn));
    let out = rig.drain(Duration::from_millis(500));
    assert!(told(&out).is_empty(), "the host ended both requests itself");
    assert_eq!(
        sent(&rig),
        ["101"],
        "the waiting like died with its account"
    );
    assert_eq!(checks(&rig), 0);
}

/// Apple's web player reads this playlist page by page too, but its answers do not always link to the next page. The list must
/// not end there.
#[test]
fn every_favorite_is_read_in_few_requests_and_all_of_them_stay_playable() {
    let mut rig = new_rig(&[]);
    quick_browse(&mut rig);
    sign_in_browse(&mut rig);
    let (mut cursor, mut rows, mut total) = (None, Vec::new(), None);
    for id in 301..320 {
        let out = rig.browse(
            id,
            AppleBrowseRequest {
                cursor: cursor.take(),
                ..req(AppleBrowseView::Favorites)
            },
        );
        assert!(
            retired(&out).is_empty(),
            "no page is dropped for a later one"
        );
        for event in events(&out) {
            if let AppleEvent::BrowsePage {
                items,
                next_cursor,
                total: told,
                ..
            } = event
            {
                assert!(items.len() <= MAX_APPLE_BROWSE_ROWS);
                rows.extend(items.iter().filter_map(|item| match item {
                    AppleBrowseItem::Song(row) => Some(row.position),
                    _ => None,
                }));
                cursor.clone_from(next_cursor);
                total = total.or(*told);
            }
        }
        if cursor.is_none() {
            break;
        }
    }
    let mut expected = vec![0];
    expected.extend(25..130);
    assert_eq!(rows, expected);
    assert_eq!(total, Some(130));
    let reads: Vec<_> = rig
        .browse_sent()
        .into_iter()
        .filter(|read| read.0 == "favoriteTracks")
        .map(|read| (read.1, read.2))
        .collect();
    assert_eq!(reads, [(100, 0), (100, 25), (100, 125)]);
}
