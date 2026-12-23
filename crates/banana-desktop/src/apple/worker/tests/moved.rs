use super::*;

/// The song `t` by `a` of [`slot`], as the catalog sends it.
fn offered(id: &str, title: &str, length_ms: u32) -> Value {
    json!({"id": id, "type": "songs", "attributes": {"name": title, "artistName": "A",
        "durationInMillis": length_ms, "playParams": {"id": id, "kind": "song"}}})
}

/// The song the queue goes on with, and why an entry was refused.
fn outcome(out: &[WorkerOut]) -> Option<Result<(&str, &str), UnavailableReason>> {
    events(out).into_iter().find_map(|event| match event {
        AppleEvent::SongMoved { from, track } => match &track.identity {
            TrackIdentity::Catalog(id) => Some(Ok((from.as_str(), id.as_str()))),
            _ => None,
        },
        AppleEvent::Report(PlayerReport::Rejected { reason, .. }) => Some(Err(*reason)),
        _ => None,
    })
}

#[test]
fn a_song_whose_id_apple_withdrew_goes_on_under_the_new_one() {
    use UnavailableReason::{NotInStorefront, Unknown};
    let version = offered("8", "T (Live)", 180_000);
    let cut = offered("8", "T", 150_000);
    let same = offered("9", "T", 181_900);
    for (equivalents, elsewhere, expected) in [
        (
            vec![version.clone(), cut.clone(), same],
            vec![],
            Ok(("7", "9")),
        ),
        // Another version or a shorter cut is not the song.
        (vec![version, cut], vec![], Err(Unknown)),
        (vec![], vec![], Err(Unknown)),
        (vec![], vec!["7"], Err(NotInStorefront)),
    ] {
        let mut rig = new_rig(&[]);
        {
            let mut answers = rig.link.0.lock().unwrap();
            answers.equivalents = equivalents;
            answers.elsewhere = elsewhere;
        }
        rig.send(load(None, [Some(slot(2, "7")), None]));
        let out = rig.until(|seen| outcome(seen).is_some());
        assert_eq!(outcome(&out), Some(expected));
        // Another entry of the song gets the same answer without asking for other ids again.
        rig.send(load(None, [Some(slot(3, "7")), None]));
        let out = rig.until(|seen| outcome(seen).is_some());
        assert_eq!(outcome(&out), Some(expected));
        assert_eq!(rig.link.0.lock().unwrap().equivalents_sent, ["7"]);
    }
}

#[test]
fn a_song_picked_by_hand_finds_its_new_id_after_the_player_did_not() {
    let mut rig = new_rig(&["9"]);
    rig.link.0.lock().unwrap().equivalents = vec![offered("9", "T", 180_000)];
    rig.send(load(Some(slot(1, "7")), [None, None]));
    assert_eq!(rig.port.take(), ["setQueue", "play"]);
    rig.send(notice(Event::Error(HelperError {
        code: ErrorCode::PlaybackFailed,
        message: "NOT_FOUND: x".into(),
    })));
    let out = rig.until(|seen| outcome(seen).is_some());
    assert_eq!(outcome(&out), Some(Ok(("7", "9"))));
    rig.port.take();
    rig.send(load(Some(slot(1, "9")), [None, None]));
    assert_eq!(
        rig.port.take(),
        ["setQueue", "play"],
        "the same entry, loaded with its new id"
    );
}
