use super::*;

const STATION: &str = "ra.q-Made_1";

/// A shelf of one station and one shelf whose title names something by its catalog id.
fn home() -> Value {
    json!([
        {
            "id": "rec.stations", "type": "personal-recommendation",
            "attributes": {"title": {"stringForDisplay": "Stations for you"}, "resourceTypes": ["stations"]},
            "relationships": {"contents": {"data": [
                {"id": STATION, "type": "stations", "attributes": {
                    "name": "Made up station", "isLive": false, "mediaKind": "audio",
                    "artwork": {"url": template("station", Art::Own), "width": 4320, "height": 1080},
                    "playParams": {"id": STATION, "kind": "radioStation", "format": "tracks", "hasDrm": false, "mediaType": 0}}},
                {"id": "ra.978194965", "type": "stations", "attributes": {
                    "name": "Live one", "isLive": true, "mediaKind": "audio",
                    "playParams": {"id": "ra.978194965", "kind": "radioStation", "format": "stream"}}}
            ]}}
        },
        {
            "id": "rec.more", "type": "personal-recommendation",
            "attributes": {"title": {"stringForDisplay": "More from Made Up", "contentIds": ["9001"]}, "resourceTypes": ["albums"]},
            "relationships": {"contents": {"data": [
                {"id": "al.1", "type": "albums", "attributes": {"name": "Album One", "artistName": "Made Up"}}
            ]}}
        }
    ])
}

fn home_rig() -> Rig {
    let mut rig = new_rig(&[]);
    quick_browse(&mut rig);
    sign_in_browse(&mut rig);
    let mut a = rig.link.0.lock().unwrap();
    a.groups = Some(home());
    a.shelf_artists = vec![json!({"id": "9001", "type": "artists", "attributes": {
        "name": "Made Up", "artwork": {"url": template("artist", Art::Own)}}})];
    drop(a);
    rig
}

fn shelves(out: &[WorkerOut], id: u32) -> Vec<AppleBrowseShelf> {
    let page = page_for(out, id).expect("the page");
    page.4
        .into_iter()
        .map(|item| match item {
            AppleBrowseItem::Shelf(shelf) => shelf,
            other => panic!("shelf expected, got {other:?}"),
        })
        .collect()
}

fn station_card(shelves: &[AppleBrowseShelf]) -> AppleBrowseCard {
    match shelves[0].items.as_slice() {
        [AppleBrowseItem::Card(card)] => card.clone(),
        other => panic!("one station expected, got {other:?}"),
    }
}

fn ask(request: u32, station: &ResourceRef) -> WorkerMsg {
    WorkerMsg::Requests(vec![AppleRequest::Station {
        request,
        station: station.clone(),
    }])
}

/// What became of each question: the ids of its songs, or why there are none.
fn answers(out: &[WorkerOut]) -> Vec<(u32, Result<Vec<String>, AppleMixFailure>)> {
    events(out)
        .into_iter()
        .filter_map(|event| match event {
            AppleEvent::StationReady { request, tracks } => {
                let ids = catalog_ids(tracks);
                Some((
                    *request,
                    Ok(ids.iter().map(|id| id.as_str().to_owned()).collect()),
                ))
            }
            AppleEvent::StationFailed { request, failure } => Some((*request, Err(*failure))),
            _ => None,
        })
        .collect()
}

fn songs(
    rig: &mut Rig,
    request: u32,
    station: &ResourceRef,
) -> Result<Vec<String>, AppleMixFailure> {
    let mut out = rig.send(ask(request, station));
    if answers(&out).is_empty() {
        out.extend(rig.until(|seen| !answers(seen).is_empty()));
    }
    let mut answers = answers(&out);
    assert_eq!(answers.len(), 1, "one answer for one question");
    let (id, answer) = answers.remove(0);
    assert_eq!(id, request);
    answer
}

#[test]
fn home_shows_song_stations_and_the_artist_a_title_names() {
    let mut rig = home_rig();
    let out = rig.browse(60, req(AppleBrowseView::Recommendations));
    let shelves = shelves(&out, 60);
    let card = station_card(&shelves);
    assert_eq!(card.title, "Made up station");
    assert_eq!(card.reference.kind, ResourceKind::Station);
    assert!(!card.reference.id.contains("ra."), "Apple's id stays here");
    assert!(card.art_key.is_some());
    assert!(shelves[0].artist.is_none());
    let artist = shelves[1].artist.as_ref().expect("the artist");
    assert_eq!(artist.title, "Made Up");
    assert_eq!(artist.catalog_id.as_deref(), Some("9001"));
    assert_eq!(artist.reference.kind, ResourceKind::Artist);
    assert!(artist.art_key.is_some());
    assert_eq!(rig.link.0.lock().unwrap().shelf_artists_sent, ["9001"]);
    // A page from the cache asks for nothing again.
    rig.browse(61, req(AppleBrowseView::Recommendations));
    assert_eq!(rig.link.0.lock().unwrap().shelf_artists_sent.len(), 1);
}

#[test]
fn home_goes_out_without_the_artist_when_apple_does_not_name_one() {
    // An answer without this artist, a refusal, and no answer at all.
    for (known, status, silent) in [
        (false, None, false),
        (true, Some(403), false),
        (true, None, true),
    ] {
        let mut rig = home_rig();
        {
            let mut a = rig.link.0.lock().unwrap();
            if !known {
                a.shelf_artists.clear();
            }
            a.shelf_artists_status = status;
            a.shelf_artists_silent = silent;
        }
        let out = rig.browse(60, req(AppleBrowseView::Recommendations));
        let shelves = shelves(&out, 60);
        assert_eq!(shelves.len(), 2);
        assert_eq!(shelves[1].title, "More from Made Up");
        assert!(shelves[1].artist.is_none());
        assert!(!logs(&out).iter().any(|line| line.contains("9001")));
    }
}

#[test]
fn a_station_gives_its_next_songs_each_time_also_after_home_was_read_again() {
    let mut rig = home_rig();
    let out = rig.browse(60, req(AppleBrowseView::Recommendations));
    let station = station_card(&shelves(&out, 60)).reference;
    rig.link.0.lock().unwrap().station_replies =
        VecDeque::from([Ok(vec!["701", "702", "701"]), Ok(vec!["703"])]);
    assert_eq!(songs(&mut rig, 1, &station).unwrap(), ["701", "702"]);
    let mut again = req(AppleBrowseView::Recommendations);
    again.refresh = true;
    let out = rig.browse(61, again);
    assert_eq!(station_card(&shelves(&out, 61)).reference, station);
    assert_eq!(songs(&mut rig, 2, &station).unwrap(), ["703"]);
    assert_eq!(rig.link.0.lock().unwrap().stations_sent, [STATION, STATION]);
}

#[test]
fn a_failed_station_is_not_asked_again_by_itself() {
    for (reply, why) in [
        (Err(429), AppleMixFailure::AppleBusy),
        (Err(404), AppleMixFailure::NotFound),
        (Err(500), AppleMixFailure::AppleUnavailable),
        (Ok(vec![]), AppleMixFailure::Empty),
    ] {
        let mut rig = home_rig();
        let out = rig.browse(60, req(AppleBrowseView::Recommendations));
        let station = station_card(&shelves(&out, 60)).reference;
        rig.link.0.lock().unwrap().station_replies = VecDeque::from([reply]);
        assert_eq!(songs(&mut rig, 1, &station), Err(why));
        rig.drain(Duration::from_millis(100));
        assert_eq!(rig.link.0.lock().unwrap().stations_sent.len(), 1);
    }
}

#[test]
fn only_a_station_of_this_account_is_asked_and_one_at_a_time() {
    let mut rig = home_rig();
    let out = rig.browse(60, req(AppleBrowseView::Recommendations));
    let shelves = shelves(&out, 60);
    let station = station_card(&shelves).reference;
    let AppleBrowseItem::Card(album) = &shelves[1].items[0] else {
        panic!("an album");
    };
    assert_eq!(
        songs(&mut rig, 1, &album.reference),
        Err(AppleMixFailure::NotFound)
    );
    rig.link.0.lock().unwrap().station_silent = true;
    assert!(answers(&rig.send(ask(2, &station))).is_empty());
    assert_eq!(
        songs(&mut rig, 3, &station),
        Err(AppleMixFailure::AppleBusy)
    );
    // The next account does not hear about the question of the one before, and its old card is unknown.
    rig.send(auth(AuthState::SignedOut));
    sign_in_browse(&mut rig);
    assert!(rig.worker.station.is_none());
    assert_eq!(songs(&mut rig, 4, &station), Err(AppleMixFailure::NotFound));
    assert_eq!(rig.link.0.lock().unwrap().stations_sent.len(), 1);
}
