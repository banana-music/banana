use super::*;

fn cover_url(dir: &str) -> String {
    format!("https://is1-ssl.mzstatic.com/image/thumb/Music/v4/{dir}/cover.jpg/300x300bb.jpg")
}

fn large_url(dir: &str) -> String {
    format!("https://is1-ssl.mzstatic.com/image/thumb/Music/v4/{dir}/cover.jpg/10000x10000-999.jpg")
}

/// Downloads a cover through the worker's own cover path, as a search or browse page would, and returns the path shown.
fn show_cover(rig: &Rig, dir: &str) -> String {
    let url = ArtworkUrl::parse(&cover_url(dir)).expect("a valid cover address");
    rig.worker
        .art
        .fetch_thumb(&url, rig.worker.art.store.epoch())
        .expect("the cover is held")
}

fn ask_hires(request: u32, path: &str) -> WorkerMsg {
    WorkerMsg::Requests(vec![AppleRequest::HiResArt {
        request,
        path: path.to_owned(),
    }])
}

fn large_fetches(rig: &Rig, dir: &str) -> usize {
    let large = large_url(dir);
    rig.fetcher
        .urls
        .lock()
        .unwrap()
        .iter()
        .filter(|url| **url == large)
        .count()
}

fn hires_answer(out: &[WorkerOut], request: u32) -> Option<(String, String)> {
    events(out).into_iter().find_map(|event| match event {
        AppleEvent::HiResArt {
            request: r,
            path,
            hires_path,
        } if *r == request => Some((path.clone(), hires_path.clone())),
        _ => None,
    })
}

fn hires_failed(out: &[WorkerOut], request: u32) -> bool {
    events(out)
        .into_iter()
        .any(|event| matches!(event, AppleEvent::HiResArtFailed { request: r } if *r == request))
}

#[test]
fn an_editorial_playlist_cover_with_a_language_query_downloads_its_large_form_once() {
    let mut rig = signed_in_rig(&[]);
    let cover = "https://is1-ssl.mzstatic.com/image/thumb/Features125/v4/aa/bb/cc/source/300x300SC.DN02.jpg?l=en-US";
    // The large form keeps the editorial descriptor, so the official cover keeps its Apple Music logo.
    let large = "https://is1-ssl.mzstatic.com/image/thumb/Features125/v4/aa/bb/cc/source/3000x3000SC.DN02.jpg?l=en-US";
    let shown = rig
        .worker
        .art
        .fetch_thumb(
            &ArtworkUrl::parse(cover).expect("a valid editorial cover"),
            rig.worker.art.store.epoch(),
        )
        .expect("the editorial cover is held");
    assert_eq!(
        rig.worker.art.store.origin_of(&shown).as_deref(),
        Some(cover),
        "the editorial cover keeps the address it came from"
    );
    let mut out = rig.send(ask_hires(1, &shown));
    out.extend(rig.send(ask_hires(2, &shown)));
    out.extend(rig.until(|seen| hires_answer(seen, 2).is_some()));
    let (path, hires) = hires_answer(&out, 1).expect("the first request is answered");
    assert_eq!(path, shown);
    assert_eq!(hires_answer(&out, 2), Some((shown.clone(), hires.clone())));
    assert!(banana_ipc::is_art_route(&hires), "{hires}");
    let urls = rig.fetcher.urls.lock().unwrap();
    assert_eq!(
        urls.iter().filter(|url| *url == large).count(),
        1,
        "the editorial large form is fetched once with the language selector kept: {urls:?}"
    );
}

#[test]
fn a_large_cover_is_derived_from_the_shown_cover_and_downloaded_once() {
    let mut rig = signed_in_rig(&[]);
    let shown = show_cover(&rig, "aa");
    assert_eq!(
        rig.worker.art.store.origin_of(&shown).as_deref(),
        Some(cover_url("aa").as_str()),
        "the cover path keeps the address it came from"
    );
    // Two surfaces ask for the same cover: one download answers both.
    let mut out = rig.send(ask_hires(1, &shown));
    out.extend(rig.send(ask_hires(2, &shown)));
    out.extend(rig.until(|seen| hires_answer(seen, 2).is_some()));
    let (path, large) = hires_answer(&out, 1).expect("the first request is answered");
    assert_eq!(path, shown);
    assert_eq!(hires_answer(&out, 2), Some((shown.clone(), large.clone())));
    assert!(
        banana_ipc::is_art_route(&large) && large != shown,
        "{large}"
    );
    assert_eq!(large_fetches(&rig, "aa"), 1);
    // Held now: the next request is answered at once, with no download.
    let out = rig.send(ask_hires(3, &shown));
    assert_eq!(hires_answer(&out, 3), Some((shown.clone(), large)));
    assert_eq!(large_fetches(&rig, "aa"), 1);
    // The small cover is untouched.
    assert_eq!(
        rig.worker.art.store.find_source(&art_source_key(
            &ArtworkUrl::parse(&cover_url("aa")).unwrap()
        )),
        Some(shown)
    );
}

#[test]
fn a_large_cover_that_cannot_be_used_keeps_the_thumbnail_and_is_not_asked_for_again() {
    let mut rig = signed_in_rig(&[]);
    let shown = show_cover(&rig, "bb");
    rig.fetcher
        .size
        .store(MAX_HIRES_ART_BYTES as usize + 1, Ordering::SeqCst);
    rig.send(ask_hires(1, &shown));
    let out = rig.until(|seen| hires_failed(seen, 1));
    assert!(hires_answer(&out, 1).is_none());
    // Remembered: no second download for the same cover, the answer comes at once.
    let out = rig.send(ask_hires(2, &shown));
    assert!(hires_failed(&out, 2));
    assert_eq!(large_fetches(&rig, "bb"), 1);
    assert_eq!(
        rig.worker.art.store.origin_of(&shown).as_deref(),
        Some(cover_url("bb").as_str()),
        "the thumbnail stays"
    );
    assert_eq!(rig.worker.art.store.find_hires(&large_url("bb")), None);
}

#[test]
fn a_large_cover_the_network_missed_is_downloaded_when_asked_again() {
    let mut rig = signed_in_rig(&[]);
    let shown = show_cover(&rig, "cc");
    *rig.fetcher.fail_contains.lock().unwrap() = Some("10000x10000".into());
    rig.send(ask_hires(1, &shown));
    rig.until(|seen| hires_failed(seen, 1));
    *rig.fetcher.fail_contains.lock().unwrap() = None;
    let mut out = rig.send(ask_hires(2, &shown));
    assert!(!hires_failed(&out, 2), "refused from memory: {out:?}");
    out.extend(rig.until(|seen| hires_answer(seen, 2).is_some()));
    assert_eq!(large_fetches(&rig, "cc"), 2);
}

#[test]
fn large_covers_are_never_fetched_without_an_account_or_a_known_apple_address() {
    // Not signed in: the request ends at once and nothing is downloaded.
    let mut rig = new_rig(&[]);
    let shown = show_cover(&rig, "dd");
    let before = rig.fetcher.count.load(Ordering::SeqCst);
    assert!(hires_failed(&rig.send(ask_hires(1, &shown)), 1));
    let mut rig = signed_in_rig(&[]);
    // A path the worker never issued, and an image held without an Apple address, have no large form.
    let local = rig
        .worker
        .art
        .store
        .insert("local", ArtKind::Png, PNG.to_vec());
    for (request, path) in [
        (2, "/art/0123456789abcdef0123456789abcdef.jpg"),
        (3, local.as_str()),
    ] {
        assert!(
            hires_failed(&rig.send(ask_hires(request, path)), request),
            "{path}"
        );
    }
    rig.drain(Duration::from_millis(150));
    assert_eq!(rig.fetcher.count.load(Ordering::SeqCst), 0);
    assert_eq!(before, 1);
}

#[test]
fn a_large_cover_finishing_after_the_account_changed_is_dropped_without_a_word() {
    let mut rig = signed_in_rig(&[]);
    let shown = show_cover(&rig, "ee");
    rig.fetcher.delay.store(300, Ordering::SeqCst);
    assert!(rig.send(ask_hires(1, &shown)).is_empty());
    rig.send(WorkerMsg::Requests(vec![AppleRequest::SignOut]));
    let out = rig.drain(Duration::from_millis(600));
    assert!(
        hires_answer(&out, 1).is_none() && !hires_failed(&out, 1),
        "{out:?}"
    );
    assert_eq!(large_fetches(&rig, "ee"), 1);
    assert!(rig.worker.hires_running.is_none());
    assert_eq!(rig.worker.art.store.find_hires(&large_url("ee")), None);
    assert!(rig.worker.hires_failed.is_empty() && rig.worker.hires_waiters.is_empty());

    // Same account, but its covers were reset while the download ran: the large one is not kept, the request ends, and
    // the cover is not marked as failed.
    let mut rig = signed_in_rig(&[]);
    let shown = show_cover(&rig, "ff");
    rig.fetcher.delay.store(300, Ordering::SeqCst);
    rig.send(ask_hires(2, &shown));
    rig.worker.art.store.clear_thumbs();
    let out = rig.until(|seen| hires_failed(seen, 2));
    assert!(hires_answer(&out, 2).is_none());
    assert_eq!(rig.worker.art.store.find_hires(&large_url("ff")), None);
    assert!(rig.worker.hires_failed.is_empty());
}

#[test]
fn only_the_newest_waiting_large_cover_is_kept_behind_the_running_one() {
    let mut rig = signed_in_rig(&[]);
    let [a, b, c] = ["a1", "b1", "c1"].map(|dir| show_cover(&rig, dir));
    rig.fetcher.delay.store(200, Ordering::SeqCst);
    let mut out = rig.send(ask_hires(1, &a));
    out.extend(rig.send(ask_hires(2, &b)));
    // A third cover pushes out the one waiting: its request ends at once and keeps the thumbnail.
    let pushed = rig.send(ask_hires(3, &c));
    assert!(hires_failed(&pushed, 2), "{pushed:?}");
    out.extend(pushed);
    out.extend(rig.until(|seen| hires_answer(seen, 3).is_some()));
    assert!(hires_answer(&out, 1).is_some());
    assert_eq!(large_fetches(&rig, "a1"), 1);
    assert_eq!(large_fetches(&rig, "b1"), 0);
    assert_eq!(large_fetches(&rig, "c1"), 1);
    assert_eq!(
        rig.fetcher.most.load(Ordering::SeqCst),
        1,
        "one large download at a time"
    );
}
