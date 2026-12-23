use super::*;

#[test]
fn the_mix_interleaver_round_robins_bands_dedupes_and_caps() {
    let track = |id: &str| slot(1, id).track;
    let job = MixJob {
        request: 9,
        deadline: Instant::now(),
        seed_songs: vec![track("1"), track("2"), track("3")],
        similar: VecDeque::new(),
        bands: vec![
            vec![track("2"), track("4")],
            vec![track("5"), track("1"), track("6")],
            vec![
                "7", "8", "9", "10", "11", "12", "13", "14", "15", "16", "17", "18", "19", "20",
                "21", "22", "23", "24", "25", "26", "27",
            ]
            .into_iter()
            .map(track)
            .collect(),
        ],
    };
    let mixed = interleave_mix(&job);
    let ids: Vec<&str> = mixed
        .iter()
        .map(|track| match &track.identity {
            TrackIdentity::Catalog(id) => id.as_str(),
            _ => panic!("not catalog"),
        })
        .collect();
    assert_eq!(
        ids.len(),
        MAX_APPLE_MIX_TRACKS,
        "the mix stays inside the track cap"
    );
    assert_eq!(
        &ids[..9],
        ["1", "2", "5", "7", "4", "8", "3", "6", "9"],
        "one song per band per round, duplicates skipped"
    );
    assert_eq!(
        &ids[9..],
        &[
            "10", "11", "12", "13", "14", "15", "16", "17", "18", "19", "20", "21", "22", "23",
            "24", "25"
        ],
        "the long similar-artist band keeps filling the cap"
    );
    assert_eq!(ids.iter().filter(|id| **id == "1").count(), 1);
}

#[test]
fn a_mix_request_reads_documented_artist_views_without_page_art_and_caps_similar_artists() {
    let mut rig = new_rig(&[]);
    {
        let mut a = rig.link.0.lock().unwrap();
        a.artist_songs = vec!["201".into(), "202".into()];
        a.artist_similar = numbered("7", 8);
        a.artist_art = Art::Own;
    }
    rig.send(mix_request(9, "5765"));
    let out = rig.until(|seen| {
        events(seen)
            .iter()
            .any(|event| matches!(event, AppleEvent::MixReady { .. }))
    });
    let seen = events(&out);
    let ready = seen
        .iter()
        .find_map(|event| match event {
            AppleEvent::MixReady { request, tracks } => Some((*request, tracks)),
            _ => None,
        })
        .expect("a mix");
    assert_eq!(ready.0, 9);
    let ids: Vec<&str> = ready
        .1
        .iter()
        .map(|track| match &track.identity {
            TrackIdentity::Catalog(id) => id.as_str(),
            _ => panic!("not catalog"),
        })
        .collect();
    assert_eq!(
        ids,
        ["201", "202"],
        "repeated top songs across artists are deduplicated"
    );
    assert!(
        pictures(&out).is_empty(),
        "the dedicated mix job downloads no page art"
    );
    let views = rig.link.0.lock().unwrap().artist_views_sent.clone();
    assert_eq!(
        views.first().map(String::as_str),
        Some("latest-release,similar-artists")
    );
    assert_eq!(
        views.len(),
        1 + 1 + MAX_APPLE_MIX_SIMILAR,
        "one extras read, the seed top songs and at most five similar artists"
    );
    assert!(views[1..].iter().all(|view| view == "top-songs"));
    assert_eq!(
        rig.sent().len(),
        2 + views.len(),
        "one storefront read, the mix's artist reads and one lookup of its songs' artists"
    );
}

#[test]
fn only_one_mix_runs_at_a_time_and_sign_out_drops_it_without_a_late_answer() {
    let mut rig = new_rig(&[]);
    rig.send(mix_request(9, "5765"));
    assert_eq!(rig.worker.mix.as_ref().map(|job| job.request), Some(9));
    let out = rig.send(mix_request(10, "5765"));
    assert!(
        matches!(
            events(&out).as_slice(),
            [AppleEvent::MixFailed {
                request: 10,
                failure: AppleMixFailure::AppleBusy
            }]
        ),
        "{out:?}"
    );
    assert_eq!(rig.worker.mix.as_ref().map(|job| job.request), Some(9));
    let _ = rig.send(WorkerMsg::Requests(vec![AppleRequest::SignOut]));
    assert!(rig.worker.mix.is_none());
    let late = rig.drain(Duration::from_millis(60));
    assert!(
        !events(&late).iter().any(|event| matches!(
            event,
            AppleEvent::MixReady { .. } | AppleEvent::MixFailed { .. }
        )),
        "the signed-out mix sends no tracks or failure: {late:?}"
    );
}

#[test]
fn a_missing_mix_artist_ends_as_not_found() {
    let mut rig = new_rig(&[]);
    rig.link.0.lock().unwrap().artist_status = Some(404);
    rig.send(mix_request(12, "5765"));
    let out = rig.until(|seen| !events(seen).is_empty());
    assert!(
        matches!(
            events(&out).as_slice(),
            [AppleEvent::MixFailed {
                request: 12,
                failure: AppleMixFailure::NotFound
            }]
        ),
        "{out:?}"
    );
    assert!(rig.worker.mix.is_none());
}
