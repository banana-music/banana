use super::*;
use banana_apple::protocol::SignInWindow;

fn window(state: SignInWindow) -> WorkerMsg {
    notice(Event::SignInWindow(state))
}

/// An `authStatus` that names the command it answers.
fn auth_reply(state: AuthState, reply_to: u32) -> WorkerMsg {
    WorkerMsg::Notice(Notice::Event(Received {
        event: Event::AuthStatus(AuthStatus {
            configured: true,
            state,
            reason: None,
        }),
        reply_to: Some(reply_to),
    }))
}

/// An id of the supervisor's own commands.
const QUESTION: u32 = 0x8000_0007;

fn restart_soon() -> WorkerMsg {
    WorkerMsg::Notice(Notice::RestartSoon)
}

fn library(rig: &Rig, songs: &[&'static str]) {
    rig.link.0.lock().unwrap().library = songs.to_vec();
}

fn library_reads(rig: &Rig) -> usize {
    rig.sent()
        .iter()
        .filter(|path| *path == "/v1/me/library/songs")
        .count()
}

/// Signed in with one song in the library, with a helper that says it has no window open.
fn signed_in() -> Rig {
    let mut rig = new_rig(&[]);
    library(&rig, &["i.one"]);
    rig.send(window(SignInWindow::Closed));
    rig.send(auth(AuthState::SignedIn));
    rig.until(|seen| evidence_events(seen) == 1);
    rig
}

fn fingerprint(songs: &[&str]) -> Option<String> {
    banana_api::library_fingerprint_of(songs.iter().copied())
}

/// The fingerprints the router is told to remember.
fn told(out: &[WorkerOut]) -> Vec<Option<String>> {
    events(out)
        .into_iter()
        .filter_map(|event| match event {
            AppleEvent::AccountRefreshed(evidence) => Some(evidence.library_fingerprint.clone()),
            _ => None,
        })
        .collect()
}

/// The library changed; the restart is announced. What the router hears of it.
fn announce(rig: &mut Rig, songs: &[&'static str]) -> Vec<Option<String>> {
    library(rig, songs);
    let mut out = rig.send(restart_soon());
    out.extend(rig.drain(Duration::from_millis(150)));
    assert_eq!(evidence_events(&out), 0, "never a sign-in: {out:?}");
    told(&out)
}

#[test]
fn a_changed_library_is_remembered_before_a_planned_restart() {
    let mut rig = signed_in();
    assert!(announce(&mut rig, &["i.one"]).is_empty(), "nothing changed");
    assert_eq!(
        announce(&mut rig, &["i.two", "i.one"]),
        [fingerprint(&["i.two", "i.one"])]
    );
    // Again for a second change.
    assert_eq!(
        announce(&mut rig, &["i.three"]),
        [fingerprint(&["i.three"])]
    );
    let paths = rig.sent();
    assert_eq!(
        paths[paths.len() - 2..],
        ["/v1/me/storefront", "/v1/me/library/songs"]
    );
}

#[test]
fn one_read_at_a_time() {
    let mut rig = signed_in();
    let before = rig.sent().len();
    rig.send(restart_soon());
    rig.send(restart_soon());
    rig.drain(Duration::from_millis(150));
    assert_eq!(rig.sent().len(), before + 2);
}

#[test]
fn whatever_happens_to_the_account_during_the_read_drops_it() {
    let expired = || {
        notice(Event::Error(HelperError {
            code: ErrorCode::PlaybackFailed,
            message: "AUTHORIZATION_ERROR: not authorized".into(),
        }))
    };
    let cases: Vec<(&str, WorkerMsg)> = vec![
        ("sign out", WorkerMsg::Requests(vec![AppleRequest::SignOut])),
        ("signed out", auth(AuthState::SignedOut)),
        ("expired", expired()),
        ("signed in again", auth(AuthState::SignedIn)),
        ("authorizing", auth(AuthState::Authorizing)),
        ("window", window(SignInWindow::Open)),
        (
            "restart",
            WorkerMsg::Notice(Notice::Status(Status::Recovering)),
        ),
    ];
    for (name, message) in cases {
        let mut rig = signed_in();
        rig.send(load(Some(slot(1, "a1")), [None, None]));
        library(&rig, &["i.two"]);
        let mut out = rig.send(restart_soon());
        out.extend(rig.send(message));
        out.extend(rig.drain(Duration::from_millis(150)));
        assert!(told(&out).is_empty(), "{name}: {out:?}");
        // And there is no permission until the next sign-in was compared.
        assert!(announce(&mut rig, &["i.three"]).is_empty(), "{name}");
    }
}

#[test]
fn a_read_that_fails_or_does_not_fit_keeps_the_old_evidence() {
    let mut rig = signed_in();
    rig.link.0.lock().unwrap().library_status = Some(500);
    assert!(announce(&mut rig, &["i.two"]).is_empty());
    rig.link.0.lock().unwrap().library_status = None;
    rig.link.0.lock().unwrap().storefront_status = Some(403);
    assert!(announce(&mut rig, &["i.two"]).is_empty());
    rig.link.0.lock().unwrap().storefront_status = None;
    rig.link.0.lock().unwrap().storefront = Some("gb");
    assert!(announce(&mut rig, &["i.two"]).is_empty());
    rig.link.0.lock().unwrap().storefront = None;
    assert!(announce(&mut rig, &[]).is_empty(), "an empty library");
    // None of them was tried again, and the next announcement works.
    assert_eq!(announce(&mut rig, &["i.two"]), [fingerprint(&["i.two"])]);
}

#[test]
fn nothing_is_read_before_the_first_compare_or_without_the_window_report() {
    let mut rig = new_rig(&[]);
    rig.send(window(SignInWindow::Closed));
    assert!(announce(&mut rig, &["i.one"]).is_empty());
    assert!(rig.sent().is_empty());
    // Signed in, but the evidence is still being read.
    rig.send(auth(AuthState::SignedIn));
    rig.send(restart_soon());
    let out = rig.until(|seen| evidence_events(seen) == 1);
    assert!(told(&out).is_empty());
    rig.drain(Duration::from_millis(100));
    assert_eq!(library_reads(&rig), 1);
    // A sign-in whose library could not be read is no base for a refresh.
    let mut rig = new_rig(&[]);
    rig.link.0.lock().unwrap().library_status = Some(403);
    rig.send(window(SignInWindow::Closed));
    rig.send(auth(AuthState::SignedIn));
    rig.until(|seen| evidence_events(seen) == 1);
    rig.link.0.lock().unwrap().library_status = None;
    assert!(announce(&mut rig, &["i.one"]).is_empty());
    // A helper that does not report its windows.
    let mut rig = new_rig(&[]);
    library(&rig, &["i.one"]);
    rig.send(auth(AuthState::SignedIn));
    rig.until(|seen| evidence_events(seen) == 1);
    assert!(announce(&mut rig, &["i.two"]).is_empty());
}

/// The usual sign-in: Apple's window is still open when the player reports it, and one sign-in is reported twice.
#[test]
fn a_sign_in_with_its_window_open_is_confirmed_after_the_window_closed() {
    for changed in [false, true] {
        let mut rig = new_rig(&[]);
        library(&rig, &["i.one"]);
        rig.send(window(SignInWindow::Closed));
        rig.send(window(SignInWindow::Open));
        rig.send(auth(AuthState::SignedIn));
        rig.send(auth(AuthState::SignedIn));
        rig.until(|seen| evidence_events(seen) == 1);
        assert!(announce(&mut rig, &["i.one"]).is_empty(), "still open");
        assert_eq!(library_reads(&rig), 1);
        if changed {
            // Another account, or a song added in that moment: nobody can tell.
            library(&rig, &["i.other"]);
        }
        rig.send(window(SignInWindow::Closed));
        let out = rig.drain(Duration::from_millis(150));
        assert!(told(&out).is_empty());
        assert_eq!(library_reads(&rig), 2, "one more read");
        let expected = if changed {
            Vec::new()
        } else {
            vec![fingerprint(&["i.two"])]
        };
        assert_eq!(announce(&mut rig, &["i.two"]), expected);
    }
}

/// What the last helper said about its windows does not count for the next one.
#[test]
fn a_restarted_helper_has_to_report_its_windows_again() {
    for reports in [false, true] {
        let mut rig = signed_in();
        rig.send(WorkerMsg::Notice(Notice::Status(Status::Recovering)));
        if reports {
            rig.send(window(SignInWindow::Closed));
        }
        rig.send(auth(AuthState::SignedIn));
        rig.until(|seen| evidence_events(seen) == 1);
        let expected = if reports {
            vec![fingerprint(&["i.two"])]
        } else {
            Vec::new()
        };
        assert_eq!(announce(&mut rig, &["i.two"]), expected);
    }
}

/// The player can take over what happened in the window only after it closed. A confirming read sent before that report still
/// answers for the account before it, so it is read again after the report.
#[test]
fn a_report_during_the_confirming_read_makes_it_start_again() {
    for changed in [false, true] {
        let mut rig = new_rig(&[]);
        library(&rig, &["i.one"]);
        rig.send(window(SignInWindow::Open));
        rig.send(auth(AuthState::SignedIn));
        rig.until(|seen| evidence_events(seen) == 1);
        rig.link.0.lock().unwrap().hold_library = true;
        rig.send(window(SignInWindow::Closed));
        let link = rig.link.clone();
        rig.until(|_| !link.0.lock().unwrap().held.is_empty());
        if changed {
            library(&rig, &["i.other"]);
        }
        rig.send(auth(AuthState::SignedIn));
        {
            let mut a = rig.link.0.lock().unwrap();
            a.hold_library = false;
            let late: Vec<_> = a.held.drain(..).collect();
            a.inbox.extend(late);
        }
        rig.drain(Duration::from_millis(150));
        let expected = if changed {
            Vec::new()
        } else {
            vec![fingerprint(&["i.two"])]
        };
        assert_eq!(
            announce(&mut rig, &["i.two"]),
            expected,
            "changed {changed}"
        );
    }
}

/// The supervisor asks a silent player for its state. That it is still signed in is no news, before the read or during it.
#[test]
fn the_answer_to_the_supervisor_s_question_keeps_the_permission() {
    let mut rig = signed_in();
    rig.send(auth_reply(AuthState::SignedIn, QUESTION));
    assert_eq!(announce(&mut rig, &["i.two"]), [fingerprint(&["i.two"])]);
    library(&rig, &["i.three"]);
    let mut out = rig.send(restart_soon());
    out.extend(rig.send(auth_reply(AuthState::SignedIn, QUESTION)));
    out.extend(rig.drain(Duration::from_millis(150)));
    assert_eq!(told(&out), [fingerprint(&["i.three"])]);
}

#[test]
fn the_first_untracked_sign_in_after_rest_keeps_permission() {
    let mut rig = signed_in();
    rig.send(WorkerMsg::Notice(Notice::Status(Status::Resting)));
    rig.send(auth(AuthState::SignedIn));
    rig.send(WorkerMsg::Notice(Notice::Status(Status::Ready)));
    assert_eq!(announce(&mut rig, &["i.two"]), [fingerprint(&["i.two"])]);

    rig.send(auth(AuthState::SignedIn));
    assert!(announce(&mut rig, &["i.three"]).is_empty());
}

/// Any other answer ends it: signed out, or signed in as the answer to a command of the listener.
#[test]
fn an_answer_that_says_more_than_the_same_sign_in_ends_the_permission() {
    for (state, reply_to) in [
        (AuthState::SignedOut, QUESTION),
        (AuthState::Failed, QUESTION),
        (AuthState::Authorizing, QUESTION),
        (AuthState::SignedIn, 7),
    ] {
        let mut rig = signed_in();
        rig.send(auth_reply(state, reply_to));
        assert!(
            announce(&mut rig, &["i.two"]).is_empty(),
            "{state:?} {reply_to}"
        );
    }
}

fn save(request: u32) -> WorkerMsg {
    WorkerMsg::Requests(vec![AppleRequest::LibraryWrite {
        request,
        write: banana_ipc::AppleLibraryWrite::SaveSongs {
            songs: vec!["101".to_owned()],
        },
    }])
}

/// Saves a song that then stands in the library, and waits until the page is told.
fn save_song(rig: &mut Rig, request: u32, reply: Option<u16>, songs: &[&'static str]) {
    {
        let mut a = rig.link.0.lock().unwrap();
        a.write_replies.push_back(reply);
        a.library = songs.to_vec();
    }
    let is_told = |seen: &[WorkerOut]| {
        events(seen)
            .iter()
            .any(|event| matches!(event, AppleEvent::LibraryWrite { .. }))
    };
    let out = rig.send(save(request));
    if !is_told(&out) {
        rig.until(is_told);
    }
}

fn later(rig: &mut Rig, seconds: u64) -> Vec<Option<String>> {
    rig.worker.clock -= Duration::from_secs(seconds);
    let out = rig.drain(Duration::from_millis(150));
    assert_eq!(evidence_events(&out), 0, "never a sign-in: {out:?}");
    told(&out)
}

#[test]
fn a_change_banana_made_is_remembered_a_few_seconds_later() {
    // Confirmed, and left open by a server error.
    for reply in [None, Some(500)] {
        let mut rig = signed_in();
        save_song(&mut rig, 7, reply, &["i.new", "i.one"]);
        assert!(later(&mut rig, 3).is_empty(), "{reply:?}: too early");
        assert_eq!(library_reads(&rig), 1);
        assert_eq!(
            later(&mut rig, 3),
            [fingerprint(&["i.new", "i.one"])],
            "{reply:?}"
        );
        assert!(later(&mut rig, 60).is_empty());
        assert_eq!(library_reads(&rig), 2, "{reply:?}: one read");
    }
    // Refused by Apple: nothing changed.
    let mut rig = signed_in();
    save_song(&mut rig, 7, Some(403), &["i.one"]);
    assert!(later(&mut rig, 60).is_empty());
    assert_eq!(library_reads(&rig), 1);
}

#[test]
fn changes_in_a_row_share_one_read_after_the_last() {
    let mut rig = signed_in();
    save_song(&mut rig, 7, None, &["i.two", "i.one"]);
    assert!(later(&mut rig, 3).is_empty());
    save_song(&mut rig, 8, None, &["i.three", "i.two", "i.one"]);
    assert!(
        later(&mut rig, 3).is_empty(),
        "counted from the last change"
    );
    assert_eq!(
        later(&mut rig, 3),
        [fingerprint(&["i.three", "i.two", "i.one"])]
    );
    assert_eq!(library_reads(&rig), 2);
}

#[test]
fn a_change_is_not_remembered_once_the_account_may_be_another() {
    for message in [
        auth(AuthState::SignedOut),
        auth(AuthState::SignedIn),
        window(SignInWindow::Open),
        WorkerMsg::Notice(Notice::Status(Status::Recovering)),
    ] {
        let mut rig = signed_in();
        save_song(&mut rig, 7, None, &["i.two", "i.one"]);
        rig.send(message);
        assert!(later(&mut rig, 60).is_empty());
        assert_eq!(library_reads(&rig), 1);
    }
    // The change of an earlier sign-in causes no read in the next one.
    let mut rig = signed_in();
    save_song(&mut rig, 7, None, &["i.two", "i.one"]);
    rig.send(auth(AuthState::SignedOut));
    rig.send(auth(AuthState::SignedIn));
    rig.until(|seen| evidence_events(seen) == 1);
    assert!(later(&mut rig, 60).is_empty());
    assert_eq!(library_reads(&rig), 2);
}

/// A sign-in whose window is still open: the change waits until the sign-in is confirmed.
#[test]
fn a_change_waits_for_the_permission() {
    let mut rig = new_rig(&[]);
    library(&rig, &["i.one"]);
    rig.send(window(SignInWindow::Open));
    rig.send(auth(AuthState::SignedIn));
    rig.until(|seen| evidence_events(seen) == 1);
    // Apple does not show the saved song yet.
    save_song(&mut rig, 7, None, &["i.one"]);
    assert!(later(&mut rig, 60).is_empty());
    assert_eq!(library_reads(&rig), 1, "no permission yet");
    rig.link.0.lock().unwrap().hold_library = true;
    rig.send(window(SignInWindow::Closed));
    let link = rig.link.clone();
    rig.until(|_| !link.0.lock().unwrap().held.is_empty());
    library(&rig, &["i.two", "i.one"]);
    {
        let mut a = rig.link.0.lock().unwrap();
        a.hold_library = false;
        let confirming: Vec<_> = a.held.drain(..).collect();
        a.inbox.extend(confirming);
    }
    assert_eq!(later(&mut rig, 0), [fingerprint(&["i.two", "i.one"])]);
    assert_eq!(library_reads(&rig), 3);
}

/// The listener's own change takes the only free slot between the two requests of the read.
#[test]
fn a_full_catalog_between_the_two_requests_only_delays_the_read() {
    let mut rig = new_rig_with_config(&[], 1, Duration::from_secs(5));
    library(&rig, &["i.one"]);
    rig.send(window(SignInWindow::Closed));
    rig.send(auth(AuthState::SignedIn));
    rig.until(|seen| evidence_events(seen) == 1);
    save_song(&mut rig, 7, None, &["i.two", "i.one"]);
    rig.link.0.lock().unwrap().hold_storefront = true;
    assert!(later(&mut rig, 6).is_empty());
    rig.send(save(8));
    {
        let mut a = rig.link.0.lock().unwrap();
        assert_eq!(a.held.len(), 1, "the storefront read");
        a.hold_storefront = false;
        let storefront: Vec<_> = a.held.drain(..).collect();
        a.inbox.extend(storefront);
    }
    // Without another wait, so this is not the read for the second change.
    assert_eq!(later(&mut rig, 0), [fingerprint(&["i.two", "i.one"])]);
    assert_eq!(library_reads(&rig), 2);
}
