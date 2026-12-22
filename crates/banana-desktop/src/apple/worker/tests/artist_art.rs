use super::*;

#[test]
fn library_artist_catalog_artwork_becomes_a_real_card_avatar() {
    let mut rig = new_rig(&[]).showing();
    quick_browse(&mut rig);
    sign_in_browse(&mut rig);
    rig.link.0.lock().unwrap().browse_artist_art = Art::Own;
    rig.send(browse_msg(202, req(AppleBrowseView::LibraryArtists)));
    let out = rig
        .until(|seen| pages(seen).iter().any(|page| page.0 == 202) && browse_arts(seen).len() == 1);
    let page = page_for(&out, 202).expect("library artists page");
    let AppleBrowseItem::Card(first) = &page.4[0] else {
        panic!("artist card expected");
    };
    let AppleBrowseItem::Card(second) = &page.4[1] else {
        panic!("artist card expected");
    };
    assert_eq!(
        first.art_key.as_ref().map(AppleBrowseArtKey::as_str),
        Some(format!("b{:x}-0", page.2).as_str())
    );
    assert_eq!(
        second.art_key, None,
        "an artist without artwork stays a placeholder"
    );
    let art = browse_arts(&out);
    assert_eq!(art.len(), 1);
    assert_eq!(art[0].3.as_str(), first.art_key.as_ref().unwrap().as_str());
    assert_eq!(art[0].4, first.reference.id);
    assert_eq!(fetched(&rig), [thumb_url("browse-artist-one", Art::Own)]);
}

#[test]
fn a_discord_preview_picture_is_downloaded_like_a_cover_and_only_from_apple() {
    let mut rig = new_rig(&[]).showing();
    let ask = |address: &str| {
        WorkerMsg::Requests(vec![AppleRequest::PreviewPicture {
            address: address.to_owned(),
        }])
    };
    let answers = |out: &[WorkerOut]| -> Vec<(String, Option<String>)> {
        events(out)
            .into_iter()
            .filter_map(|event| match event {
                AppleEvent::PreviewPicture { address, path } => {
                    Some((address.clone(), path.clone()))
                }
                _ => None,
            })
            .collect()
    };
    let picture = thumb_url("face", Art::Own);
    rig.send(ask(&picture));
    let out = rig.until(|seen| !answers(seen).is_empty());
    let [(address, Some(path))] = &answers(&out)[..] else {
        panic!("a path: {:?}", answers(&out));
    };
    assert_eq!(address, &picture);
    assert!(path.starts_with("/art/"));
    assert_eq!(fetched(&rig), std::slice::from_ref(&picture));
    let elsewhere = "https://example.com/face.jpg";
    let out = rig.send(ask(elsewhere));
    assert_eq!(answers(&out), [(elsewhere.to_owned(), None)]);
    assert_eq!(fetched(&rig).len(), 1, "no other host is asked");
}

#[test]
fn editorial_artist_extras_deliver_a_banner_and_wordmark_after_the_page() {
    let mut rig = new_rig(&[]).showing();
    rig.link.0.lock().unwrap().artist_art = Art::Own;
    rig.link.0.lock().unwrap().artist_editorial = true;
    rig.send(artist_request(203, "5765"));
    let out = rig.until(|seen| {
        let kinds: Vec<ArtistArtKind> = pictures(seen)
            .into_iter()
            .filter(|(_, _, id, _)| id == "5765")
            .map(|(_, kind, ..)| kind)
            .collect();
        kinds.contains(&ArtistArtKind::Banner) && kinds.contains(&ArtistArtKind::Logo)
    });
    let page_at = events(&out)
        .iter()
        .position(|event| matches!(event, AppleEvent::ArtistPage { .. }))
        .expect("page");
    let first_art = events(&out)
        .iter()
        .position(|event| matches!(event, AppleEvent::PageArt { .. }))
        .expect("art");
    assert!(
        page_at < first_art,
        "the page still goes out before its pictures"
    );
    let fetched_urls = fetched(&rig);
    assert!(fetched_urls.contains(&editorial_url("artist-banner", 2400, 1350, false)));
    assert!(fetched_urls.contains(&editorial_url("artist-logo", 800, 240, true)));
    assert!(
        !fetched_urls.contains(&thumb_url("artist-banner", Art::Own))
            && !fetched_urls.contains(&thumb_url("artist-logo", Art::Own)),
        "editorial art is never fetched as a 300 px JPEG square"
    );
}

#[test]
fn a_wordmark_too_big_for_a_cover_comes_smaller_in_its_own_shape() {
    let mut rig = new_rig(&[]).showing();
    rig.link.0.lock().unwrap().artist_art = Art::Own;
    rig.link.0.lock().unwrap().artist_editorial = true;
    *rig.fetcher.big_contains.lock().unwrap() = vec!["/800x240bb.png"];
    rig.send(artist_request(203, "5765"));
    rig.until(|seen| {
        pictures(seen)
            .iter()
            .any(|(_, kind, id, _)| *kind == ArtistArtKind::Logo && id == "5765")
    });
    let logos: Vec<String> = fetched(&rig)
        .into_iter()
        .filter(|url| url.contains("artist-logo"))
        .collect();
    assert_eq!(
        logos,
        [
            editorial_url("artist-logo", 533, 160, true),
            editorial_url("artist-logo", 800, 240, true)
        ]
    );
}

#[test]
fn refused_editorial_extras_retry_without_extend_and_keep_latest_and_similar() {
    refused_editorial_retry(Some(403));
}

#[test]
fn a_status_less_helper_failure_of_the_editorial_read_also_retries_without_extend() {
    // MusicKit reports an HTTP error of a read, such as Apple's 400 for `extend=editorialArtwork` on api.music.apple.com, as a
    // failed read with no status, so the retry must not depend on a 403 or 400.
    refused_editorial_retry(Some(0));
}

fn refused_editorial_retry(refusal: Option<u16>) {
    let mut rig = new_rig(&[]).showing();
    {
        let mut a = rig.link.0.lock().unwrap();
        a.artist_editorial = true;
        a.artist_editorial_status = refusal;
        a.artist_songs = vec!["201".into()];
        a.artist_albums = vec!["301".into()];
        a.artist_latest = Some("399".into());
        a.artist_similar = vec!["5801".into()];
    }
    rig.send(artist_request(9, "5765"));
    let out = rig.until(|seen| {
        events(seen)
            .iter()
            .any(|event| matches!(event, AppleEvent::ArtistPage { .. }))
    });
    let AppleEvent::ArtistPage {
        latest, similar, ..
    } = page_event(&out)
    else {
        unreachable!()
    };
    assert_eq!(
        latest.as_ref().map(|a| a.id.as_str()),
        Some("399"),
        "the latest release survives an editorialArtwork refusal"
    );
    assert_eq!(
        similar.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
        ["5801"],
        "similar artists survive an editorialArtwork refusal"
    );
    assert_eq!(
        rig.link.0.lock().unwrap().artist_views_sent,
        [
            "top-songs,full-albums",
            "latest-release,similar-artists",
            "latest-release,similar-artists"
        ],
        "one plain retry of the optional views after the refused editorial read"
    );
    let late = rig.drain(Duration::from_millis(100));
    assert!(
        !page_covers(&out)
            .iter()
            .chain(page_covers(&late).iter())
            .any(|(_, slot, _)| matches!(
                slot,
                ArtSlot::Picture {
                    role: ArtistArtKind::Banner | ArtistArtKind::Logo,
                    ..
                }
            )),
        "only the banner and wordmark are lost"
    );
    assert_eq!(artist_traffic(&late), 0, "the page is reported once");
}

#[test]
fn artist_extras_wait_for_a_busy_catalog_instead_of_being_skipped() {
    let mut rig = new_rig(&[]);
    quick_browse(&mut rig);
    sign_in_browse(&mut rig);
    rig.hold_browse();
    rig.send(browse_msg(301, req(AppleBrowseView::LibrarySongs)));
    rig.send(browse_msg(302, req(AppleBrowseView::LibraryPlaylists)));
    for _ in 0..100 {
        rig.drain(Duration::from_millis(5));
        if rig.worker.catalog.in_flight() >= 2 {
            break;
        }
    }
    assert_eq!(
        rig.worker.catalog.in_flight(),
        2,
        "two held browse reads fill the background catalog room"
    );
    {
        let mut a = rig.link.0.lock().unwrap();
        a.artist_songs = vec!["201".into(), "202".into()];
        a.artist_albums = vec!["301".into()];
        a.artist_latest = Some("399".into());
        a.artist_similar = vec!["5801".into()];
    }
    rig.send(artist_request(9, "5765"));
    let mut early = Vec::new();
    for _ in 0..200 {
        early.extend(rig.drain(Duration::from_millis(5)));
        if rig.worker.queued_artist_extras.len() == 1 {
            break;
        }
    }
    assert_eq!(
        rig.worker.queued_artist_extras.len(),
        1,
        "the optional views wait in the bounded queue while the catalog is busy"
    );
    assert!(
        !events(&early)
            .iter()
            .any(|event| matches!(event, AppleEvent::ArtistPage { .. })),
        "the core page waits inside its budget instead of shipping without extras"
    );
    assert_eq!(
        rig.link.0.lock().unwrap().artist_views_sent,
        ["top-songs,full-albums"],
        "no optional read started while the catalog was full"
    );
    rig.release_all_browse();
    let out = rig.until(|seen| {
        events(seen)
            .iter()
            .any(|event| matches!(event, AppleEvent::ArtistPage { .. }))
    });
    let AppleEvent::ArtistPage {
        songs,
        latest,
        similar,
        ..
    } = page_event(&out)
    else {
        unreachable!()
    };
    assert_eq!(songs.len(), 2);
    assert_eq!(latest.as_ref().map(|a| a.id.as_str()), Some("399"));
    assert_eq!(
        similar.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
        ["5801"]
    );
    assert_eq!(
        rig.link.0.lock().unwrap().artist_views_sent,
        ["top-songs,full-albums", "latest-release,similar-artists"],
        "the deferred optional read starts once the browse reads free their slots"
    );
}

#[test]
fn editorial_art_templates_that_cannot_derive_a_wide_or_png_rendition_are_refused() {
    let fixed = ArtworkTemplate::parse(
        "https://is1-ssl.mzstatic.com/image/thumb/Music/fixed/300x300bb.jpg",
    )
    .expect("valid template");
    assert!(editorial_source(Some(&fixed), EDITORIAL_BANNER_BOX, false).is_none());
    assert!(editorial_source(Some(&fixed), EDITORIAL_LOGO_BOX, true).is_none());
    let jpg_only =
        ArtworkTemplate::parse("https://is1-ssl.mzstatic.com/image/thumb/Music/x/{w}x{h}bb.jpg")
            .expect("valid template");
    assert!(editorial_source(Some(&jpg_only), EDITORIAL_BANNER_BOX, false).is_some());
    assert!(
        editorial_source(Some(&jpg_only), EDITORIAL_LOGO_BOX, true)
            .is_some_and(|url| url.as_str().ends_with("/800x240bb.png")),
        "a jpg wordmark template is fetched as its transparent png rendition"
    );
    let other =
        ArtworkTemplate::parse("https://is1-ssl.mzstatic.com/image/thumb/Music/x/{w}x{h}bb.webp")
            .expect("valid template");
    assert!(
        editorial_source(Some(&other), EDITORIAL_LOGO_BOX, true).is_none(),
        "only a jpg or jpeg ending is swapped for png"
    );
}

fn motion_request(request: u32, artist: &str, still_only: bool) -> WorkerMsg {
    WorkerMsg::Requests(vec![AppleRequest::ArtistMotion {
        request,
        artist: CatalogId::new(artist).unwrap(),
        wide: false,
        still_only,
    }])
}

fn motions(out: &[WorkerOut]) -> Vec<(u32, Option<String>, Option<String>)> {
    events(out)
        .into_iter()
        .filter_map(|event| match event {
            AppleEvent::ArtistMotion {
                request,
                still,
                video,
            } => Some((*request, still.clone(), video.clone())),
            _ => None,
        })
        .collect()
}

fn open_motion_page(rig: &mut Rig) -> bool {
    rig.link.0.lock().unwrap().artist_motion = true;
    rig.send(artist_request(203, "5765"));
    let out = rig.until(|seen| {
        events(seen)
            .iter()
            .any(|event| matches!(event, AppleEvent::ArtistPage { .. }))
    });
    events(&out)
        .into_iter()
        .any(|event| matches!(event, AppleEvent::ArtistPage { motion: true, .. }))
}

#[test]
fn a_motion_header_arrives_still_first_then_the_clip_and_goes_when_the_page_is_left() {
    let mut rig = new_rig(&[]).showing();
    assert!(open_motion_page(&mut rig), "the page says it has a header");
    rig.send(motion_request(7, "5765", false));
    let out = rig.until(|seen| motions(seen).len() == 2);
    let told = motions(&out);
    assert_eq!((told[0].0, told[0].2.as_ref()), (7, None));
    assert!(
        told[0]
            .1
            .as_deref()
            .is_some_and(|path| path.starts_with("/art/"))
    );
    let video = told[1].2.clone().expect("the clip");
    assert!(video.starts_with("/media/") && video.ends_with(".mp4"));
    assert_eq!(told[1].1, told[0].1);
    let urls = fetched(&rig);
    assert!(urls.contains(&editorial_url("motion-still", 1280, 720, false)));
    assert!(urls.contains(&"https://mvod.itunes.apple.com/clip/small.mp4".to_owned()));
    let store = Arc::clone(&rig.worker.art.store);
    let sources = crate::art::ArtSources::new(Arc::new(crate::art::ArtMap::default()), store);
    let key = crate::art::match_media_request("GET", &format!("banana://localhost{video}"))
        .expect("a media address");
    assert!(crate::art::ArtSource::clip(&sources, &key).is_some());

    rig.send(WorkerMsg::Requests(vec![AppleRequest::CancelArtistMotion]));
    assert!(crate::art::ArtSource::clip(&sources, &key).is_none());
}

#[test]
fn reduced_motion_fetches_the_still_alone_and_an_unknown_artist_gets_nothing() {
    let mut rig = new_rig(&[]).showing();
    assert!(open_motion_page(&mut rig));
    rig.send(motion_request(8, "5765", true));
    let out = rig.until(|seen| !motions(seen).is_empty());
    assert!(motions(&out)[0].1.is_some());
    assert!(!fetched(&rig).iter().any(|url| url.contains("mvod")));

    let out = rig.send(motion_request(9, "1234", false));
    assert_eq!(motions(&out), [(9, None, None)]);
}
