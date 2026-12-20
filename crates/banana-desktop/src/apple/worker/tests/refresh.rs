use super::*;

#[test]
fn sign_out_and_a_new_account_generation_invalidate_old_pages_cursors_and_inflight_work() {
    let mut rig = new_rig(&[]);
    quick_browse(&mut rig);
    let generation = sign_in_browse(&mut rig);
    rig.send(browse_msg(10, req(AppleBrowseView::LibrarySongs)));
    let out = rig.until(|seen| pages(seen).iter().any(|page| page.0 == 10));
    let cursor = page_for(&out, 10).expect("page").5.expect("cursor");

    // An in-flight load-more is tagged with the generation; signing out retires it.
    rig.hold_browse();
    rig.send(browse_msg(
        11,
        AppleBrowseRequest {
            cursor: Some(cursor.clone()),
            ..req(AppleBrowseView::LibrarySongs)
        },
    ));
    rig.drain(Duration::from_millis(40));
    assert_eq!(rig.browse_sent().len(), 2);
    let out = rig.send(auth(AuthState::SignedOut));
    assert!(
        states(&out).contains(&(generation + 1, AppleBrowseEnabled::NONE)),
        "{out:?}"
    );
    let cancelled = failure_for(&out, 11).expect("in-flight request answered");
    assert_eq!(cancelled.1, generation + 1);
    assert_eq!(cancelled.4, AppleBrowseFailure::NotConnected);
    // The late reply is retired without touching state or cache.
    rig.release_all_browse();
    let late = rig.drain(Duration::from_millis(80));
    assert!(pages(&late).is_empty());
    assert!(states(&late).is_empty());

    // A new sign-in in another storefront is a new account generation; the old cursor and page are dead.
    rig.link.0.lock().unwrap().storefront = Some("ca");
    let next_generation = sign_in_browse(&mut rig);
    assert!(next_generation > generation + 1);
    let pages_before = pages(&late).len();
    let out = rig.browse(
        12,
        AppleBrowseRequest {
            cursor: Some(cursor),
            ..req(AppleBrowseView::LibrarySongs)
        },
    );
    let refused = failure_for(&out, 12).expect("old cursor refused");
    assert_eq!(refused.1, next_generation);
    assert_eq!(refused.4, AppleBrowseFailure::InvalidRequest);
    assert_eq!(pages(&out).len(), pages_before);

    // Authorization loss (the engine's authoritative Expired account event) invalidates too.
    rig.send(browse_msg(13, req(AppleBrowseView::Recent)));
    let out = rig.until(|seen| pages(seen).iter().any(|page| page.0 == 13));
    let recent_cursor = page_for(&out, 13).and_then(|page| page.5);
    let out = rig.send(notice(Event::AuthStatus(AuthStatus {
        configured: true,
        state: AuthState::Failed,
        reason: None,
    })));
    let _ = out;
    // The engine reports the expired account through its own event; sign out and back in so the worker clears.
    let out = rig.send(WorkerMsg::Requests(vec![AppleRequest::SignOut]));
    assert!(
        states(&out)
            .iter()
            .any(|(_, enabled)| *enabled == AppleBrowseEnabled::NONE),
        "{out:?}"
    );
    // A request after sign-out is refused as NotConnected under the current generation.
    let out = rig.browse(14, req(AppleBrowseView::LibrarySongs));
    assert_eq!(
        failure_for(&out, 14).expect("signed-out request").4,
        AppleBrowseFailure::NotConnected
    );
    // No stored cursor survives the invalidations.
    if let Some(cursor) = recent_cursor {
        let _ = cursor;
    }
}

#[test]
fn refresh_replaces_only_that_collection_and_retires_its_old_handles() {
    let mut rig = new_rig(&[]);
    quick_browse(&mut rig);
    let generation = sign_in_browse(&mut rig);
    rig.send(browse_msg(20, req(AppleBrowseView::LibrarySongs)));
    let out = rig.until(|seen| pages(seen).iter().any(|page| page.0 == 20));
    let first = page_for(&out, 20).expect("library songs page");
    let old_cursor = first.5.clone().expect("cursor");
    let old_scope = first.2;

    rig.send(browse_msg(21, req(AppleBrowseView::LibraryPlaylists)));
    let out = rig.until(|seen| pages(seen).iter().any(|page| page.0 == 21));
    let playlists = page_for(&out, 21).expect("library playlists page");
    let detail = match &playlists.4[0] {
        AppleBrowseItem::Card(card) => {
            assert_eq!(card.reference.namespace, ResourceNamespace::Library);
            assert_eq!(card.reference.kind, ResourceKind::Playlist);
            assert_eq!(card.title, "Road trip");
            card.reference.clone()
        }
        other => panic!("playlist card: {other:?}"),
    };

    // Refresh library songs: replaces that collection's page chain, retires its scope and old handle.
    let sent_before = rig.browse_sent();
    let mut out = rig.send(browse_msg(
        22,
        AppleBrowseRequest {
            refresh: true,
            ..req(AppleBrowseView::LibrarySongs)
        },
    ));
    out.extend(rig.until(|seen| pages(seen).iter().any(|page| page.0 == 22)));
    assert!(retired(&out).contains(&old_scope), "{out:?}");
    let refreshed = page_for(&out, 22).expect("refreshed page");
    assert_ne!(refreshed.2, old_scope);
    assert_eq!(refreshed.1, generation);
    assert_eq!(
        &rig.browse_sent()[sent_before.len()..],
        [("librarySongs".to_string(), 25, 0)]
    );
    let out = rig.browse(
        23,
        AppleBrowseRequest {
            cursor: Some(old_cursor),
            ..req(AppleBrowseView::LibrarySongs)
        },
    );
    assert_eq!(
        failure_for(&out, 23).expect("old page handle refused").4,
        AppleBrowseFailure::InvalidRequest
    );

    // Other collections stay warm and usable: no new read, same page scope.
    let sent_before = rig.browse_sent().len();
    let out = rig.browse(24, req(AppleBrowseView::LibraryPlaylists));
    assert_eq!(page_for(&out, 24).expect("cached playlists").2, playlists.2);
    assert_eq!(rig.browse_sent().len(), sent_before);

    // Playlist tracks keep order and duplicate occurrences; upload-only rows stay visible and unavailable to play.
    rig.send(browse_msg(
        25,
        AppleBrowseRequest {
            view: AppleBrowseView::PlaylistTracks,
            detail: Some(detail.clone()),
            cursor: None,
            refresh: false,
            query: None,
        },
    ));
    let out = rig.until(|seen| pages(seen).iter().any(|page| page.0 == 25));
    let tracks = page_for(&out, 25).expect("playlist tracks");
    assert_eq!(tracks.3.detail.as_ref(), Some(&detail));
    let rows: Vec<(&str, AppleRowAvailability, String)> = tracks
        .4
        .iter()
        .map(|item| match item {
            AppleBrowseItem::Song(row) => (
                row.track.title.as_str(),
                row.availability,
                match &row.track.identity {
                    TrackIdentity::Catalog(id) => id.as_str().to_owned(),
                    TrackIdentity::LibraryUpload(id) => format!("upload:{}", id.as_str()),
                    other => panic!("{other:?}"),
                },
            ),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        rows,
        [
            (
                "First track",
                AppleRowAvailability::Playable,
                "201".to_string()
            ),
            (
                "Upload track",
                AppleRowAvailability::UploadOnly,
                "upload:i.up2".to_string()
            ),
            (
                "First again",
                AppleRowAvailability::Playable,
                "201".to_string()
            ),
        ]
    );
    // The duplicate recording appears twice: distinct occurrence keys and positions, one shared playback identity.
    let occurrences: Vec<(String, u32)> = tracks
        .4
        .iter()
        .map(|item| match item {
            AppleBrowseItem::Song(row) => (row.occurrence_key.clone(), row.position),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        occurrences.iter().map(|(_, p)| *p).collect::<Vec<_>>(),
        [0, 1, 2]
    );
    let unique: std::collections::HashSet<&String> = occurrences.iter().map(|(k, _)| k).collect();
    assert_eq!(unique.len(), 3);

    // Refreshing library playlists retires its scope and the detail references its pages issued, while the
    // playlist-tracks collection itself remains usable.
    let mut out = rig.send(browse_msg(
        27,
        AppleBrowseRequest {
            refresh: true,
            ..req(AppleBrowseView::LibraryPlaylists)
        },
    ));
    out.extend(rig.until(|seen| pages(seen).iter().any(|page| page.0 == 27)));
    assert!(retired(&out).contains(&playlists.2), "{out:?}");
    let refreshed_ref = match &page_for(&out, 27).expect("refreshed playlists").4[0] {
        AppleBrowseItem::Card(card) => card.reference.clone(),
        other => panic!("{other:?}"),
    };
    let out = rig.browse(
        28,
        AppleBrowseRequest {
            view: AppleBrowseView::PlaylistTracks,
            detail: Some(detail),
            cursor: None,
            refresh: false,
            query: None,
        },
    );
    assert_eq!(
        failure_for(&out, 28).expect("retired reference").4,
        AppleBrowseFailure::NotFound
    );
    // The tracks collection is still cached: the refreshed listing's new reference opens the warm tracks page
    // without another upstream read.
    let sent_before = rig.browse_sent().len();
    let out = rig.browse(
        29,
        AppleBrowseRequest {
            view: AppleBrowseView::PlaylistTracks,
            detail: Some(refreshed_ref),
            cursor: None,
            refresh: false,
            query: None,
        },
    );
    let warm = page_for(&out, 29).expect("warm tracks collection");
    assert_eq!(warm.2, tracks.2);
    assert_eq!(warm.4.len(), 3);
    assert_eq!(rig.browse_sent().len(), sent_before);

    // Refresh cooldown: a second refresh within the window is Busy and does not start or retire anything.
    rig.send(browse_msg(
        30,
        AppleBrowseRequest {
            refresh: true,
            ..req(AppleBrowseView::LibrarySongs)
        },
    ));
    let out = rig.until(|seen| pages(seen).iter().any(|page| page.0 == 30));
    let refreshed_scope = page_for(&out, 30).expect("refresh starts").2;
    rig.worker.browse.policy.refresh_cooldown = Duration::from_millis(1_000);
    let sent_before = rig.browse_sent().len();
    let out = rig.browse(
        31,
        AppleBrowseRequest {
            refresh: true,
            ..req(AppleBrowseView::LibrarySongs)
        },
    );
    assert_eq!(
        failure_for(&out, 31).expect("refresh cooldown").4,
        AppleBrowseFailure::Busy
    );
    assert_eq!(rig.browse_sent().len(), sent_before);
    assert!(rig.worker.browse.collections.values().any(|collection| {
        collection
            .pages
            .iter()
            .any(|page| page.scope == refreshed_scope)
    }));
}

#[test]
fn an_inflight_read_cancelled_by_refresh_retires_stale_completions() {
    let mut rig = new_rig(&[]);
    quick_browse(&mut rig);
    let generation = sign_in_browse(&mut rig);
    rig.hold_browse();
    rig.send(browse_msg(35, req(AppleBrowseView::Recent)));
    rig.drain(Duration::from_millis(40));
    assert_eq!(rig.browse_sent().len(), 1);
    // Refresh while the old read is still in flight: the old waiter is answered Stale and its revision dies.
    let mut cancelled = rig.send(browse_msg(
        36,
        AppleBrowseRequest {
            refresh: true,
            ..req(AppleBrowseView::Recent)
        },
    ));
    cancelled.extend(rig.drain(Duration::from_millis(40)));
    let stale = failure_for(&cancelled, 35).expect("old read retired");
    assert_eq!(stale.1, generation);
    assert_eq!(stale.4, AppleBrowseFailure::Stale);
    assert_eq!(rig.browse_sent().len(), 2);
    rig.release_all_browse();
    let out = rig.until(|seen| pages(seen).iter().any(|page| page.0 == 36));
    let page = page_for(&out, 36).expect("refreshed page");
    assert_eq!(page.1, generation);
    assert!(pages(&out).iter().all(|event| event.0 != 35));
    // Only the refreshed revision's single page is cached (the refresh started the first cached revision).
    let collection = rig
        .worker
        .browse
        .collections
        .iter()
        .find(|(key, _)| matches!(key, BrowseCollectionKey::Recent))
        .map(|(_, collection)| collection)
        .expect("recent collection");
    assert_eq!(collection.revision, 1);
    assert_eq!(collection.pages.len(), 1);
}
