//! Listen together: a song looked up by its catalog id alone in this listener's storefront, then the version Apple offers
//! here, and why not when there is none.

use super::*;
use banana_host::AppleListenFound;

fn ask(lookup: u32, song: &str) -> WorkerMsg {
    WorkerMsg::Requests(vec![AppleRequest::ListenLookup {
        lookup,
        song: CatalogId::new(song).unwrap(),
    }])
}

fn looked(out: &[WorkerOut]) -> Option<(u32, AppleListenFound)> {
    events(out).into_iter().find_map(|event| match event {
        AppleEvent::ListenLooked { lookup, found } => Some((*lookup, found.clone())),
        _ => None,
    })
}

/// A song as the catalog sends it.
fn offered(id: &str) -> Value {
    json!({"id": id, "type": "songs", "attributes": {"name": format!("Song {id}"), "artistName": "A",
        "durationInMillis": 180_000, "playParams": {"id": id, "kind": "song"}}})
}

fn found_id(found: &AppleListenFound) -> Option<String> {
    match found {
        AppleListenFound::Song(track) => match &track.identity {
            TrackIdentity::Catalog(id) => Some(id.as_str().to_owned()),
            _ => None,
        },
        _ => None,
    }
}

fn answer_to(rig: &mut Rig, lookup: u32, song: &str) -> AppleListenFound {
    rig.send(ask(lookup, song));
    let out = rig.until(|seen| looked(seen).is_some());
    let (answered, found) = looked(&out).unwrap();
    assert_eq!(answered, lookup);
    found
}

#[test]
fn a_listen_lookup_finds_the_song_here_or_the_version_apple_offers_here() {
    let mut rig = new_rig(&["7"]);
    let found = answer_to(&mut rig, 1, "7");
    assert_eq!(found_id(&found).as_deref(), Some("7"));
    assert!(
        rig.link.0.lock().unwrap().equivalents_sent.is_empty(),
        "found under its own id: nothing more is asked"
    );

    // Not in this storefront under that id: Apple's version here plays instead.
    let mut rig = new_rig(&[]);
    rig.link.0.lock().unwrap().equivalents = vec![offered("9")];
    let found = answer_to(&mut rig, 2, "7");
    assert_eq!(found_id(&found).as_deref(), Some("9"));
    assert_eq!(rig.link.0.lock().unwrap().equivalents_sent, ["7"]);

    let mut rig = new_rig(&[]);
    assert_eq!(answer_to(&mut rig, 3, "7"), AppleListenFound::NotHere);

    // A 404 says the same as an empty answer.
    let mut rig = new_rig(&[]);
    rig.link.0.lock().unwrap().lookup_status = Some(404);
    assert_eq!(answer_to(&mut rig, 4, "7"), AppleListenFound::NotHere);
}

#[test]
fn a_listen_lookup_apple_does_not_answer_says_so_and_may_be_asked_again() {
    let mut rig = new_rig(&["7"]);
    rig.link.0.lock().unwrap().lookup_status = Some(500);
    assert_eq!(answer_to(&mut rig, 4, "7"), AppleListenFound::Failed);
    rig.link.0.lock().unwrap().lookup_status = None;
    let found = answer_to(&mut rig, 5, "7");
    assert_eq!(found_id(&found).as_deref(), Some("7"));
}

#[test]
fn a_slow_down_from_apple_says_so_and_a_refused_sign_in_reads_as_signed_out() {
    for (status, expected) in [
        (429, AppleListenFound::Limited),
        (401, AppleListenFound::NotConnected),
    ] {
        let mut rig = new_rig(&["7"]);
        rig.link.0.lock().unwrap().lookup_status = Some(status);
        assert_eq!(answer_to(&mut rig, 6, "7"), expected, "{status}");
    }
}

fn find(lookup: u32, isrc: Option<&str>, term: &str) -> WorkerMsg {
    WorkerMsg::Requests(vec![AppleRequest::ListenFind {
        lookup,
        isrc: isrc.map(Into::into),
        term: term.into(),
    }])
}

fn candidates(rig: &mut Rig, ask: WorkerMsg) -> Vec<(String, Option<String>)> {
    rig.send(ask);
    let out = rig.until(|seen| looked(seen).is_some());
    let Some((_, AppleListenFound::Candidates(songs))) = looked(&out) else {
        panic!("the songs found");
    };
    songs
        .into_iter()
        .map(|(track, isrc)| match track.identity {
            TrackIdentity::Catalog(id) => (id.as_str().to_owned(), isrc),
            other => panic!("only catalog songs, not {other:?}"),
        })
        .collect()
}

#[test]
fn a_find_reads_the_isrc_first_and_searches_only_when_apple_has_nothing_under_it() {
    let mut rig = new_rig(&[]);
    let mut song = offered("9");
    song["attributes"]["isrc"] = json!("USRC11700001");
    rig.link.0.lock().unwrap().isrc_songs = vec![song];
    let found = candidates(&mut rig, find(1, Some("USRC11700001"), "A Song"));
    assert_eq!(found, [("9".to_owned(), Some("USRC11700001".to_owned()))]);
    assert_eq!(rig.link.0.lock().unwrap().isrc_sent, ["USRC11700001"]);

    // Nothing under the code here: the search for the artist and title brings the songs it finds.
    let mut rig = new_rig(&[]);
    let found = candidates(&mut rig, find(2, Some("USRC11700001"), "A Song"));
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(rig.link.0.lock().unwrap().isrc_sent, ["USRC11700001"]);

    // Without a code it searches at once.
    let mut rig = new_rig(&[]);
    let found = candidates(&mut rig, find(3, None, "A Song"));
    assert_eq!(found.len(), 2);
    assert!(rig.link.0.lock().unwrap().isrc_sent.is_empty());
}
