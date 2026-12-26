//! When the player may rest, and that a rest changes nothing for the listener.

use super::*;

fn settle(rig: &mut Rig) -> Vec<WorkerOut> {
    rig.drain(Duration::from_millis(30))
}

/// What the supervisor was told since the last look, without the other commands.
fn told(rig: &mut Rig) -> Vec<String> {
    settle(rig);
    rig.port
        .take()
        .into_iter()
        .filter(|line| line.contains("rest"))
        .collect()
}

fn page_seen(rig: &mut Rig, seen: bool) {
    rig.send(WorkerMsg::PageSeen(seen));
}

/// The helper's answer to its configure, which is the supervisor's own command.
fn configured_again(state: AuthState) -> WorkerMsg {
    WorkerMsg::Notice(Notice::Event(Received {
        event: Event::AuthStatus(AuthStatus {
            configured: true,
            state,
            reason: None,
        }),
        reply_to: Some(0x8000_0001),
    }))
}

fn status(status: Status) -> WorkerMsg {
    WorkerMsg::Notice(Notice::Status(status))
}

#[test]
fn the_player_of_a_signed_in_listener_rests_only_while_nobody_sees_banana() {
    let mut rig = signed_in_rig(&[]);
    assert!(told(&mut rig).is_empty(), "on screen it stays");
    page_seen(&mut rig, false);
    assert_eq!(told(&mut rig), ["rest after 600"]);
    page_seen(&mut rig, true);
    assert_eq!(told(&mut rig), ["no rest"]);
}

#[test]
fn an_apple_song_playing_or_near_keeps_the_player() {
    let mut rig = signed_in_rig(&["1", "2"]);
    page_seen(&mut rig, false);
    assert_eq!(told(&mut rig), ["rest after 600"]);
    // Two songs ahead, then the next one, then playing: the player is back before the first of them.
    rig.send(load(None, [None, Some(slot(2, "2"))]));
    assert_eq!(told(&mut rig), ["no rest"]);
    rig.send(load(None, [Some(slot(2, "2")), None]));
    rig.send(load(Some(slot(2, "2")), [None, None]));
    assert!(told(&mut rig).is_empty());
    rig.send(load(None, [None, None]));
    assert_eq!(told(&mut rig), ["rest after 600"]);
}

#[test]
fn the_player_of_a_signed_out_listener_rests_on_screen_too() {
    let mut rig = new_rig(&[]);
    assert!(
        told(&mut rig).is_empty(),
        "it has not said who is signed in"
    );
    rig.send(auth(AuthState::SignedOut));
    assert_eq!(told(&mut rig), ["rest after 30"]);
    rig.send(WorkerMsg::Requests(vec![AppleRequest::SignIn]));
    assert_eq!(told(&mut rig), ["no rest"], "the sign-in is under way");
}

#[test]
fn a_sign_out_that_is_owed_keeps_the_player() {
    let mut rig = signed_in_rig(&[]);
    page_seen(&mut rig, false);
    assert_eq!(told(&mut rig), ["rest after 600"]);
    rig.send(WorkerMsg::Requests(vec![AppleRequest::SignOut]));
    assert_eq!(told(&mut rig), ["no rest"]);
}

#[test]
fn a_rest_keeps_the_account_and_says_nothing_to_the_page() {
    let mut rig = new_rig(&[]);
    rig.send(status(Status::Ready));
    let generation = sign_in_browse(&mut rig);
    settle(&mut rig);
    let account = rig.worker.account_gen;
    let mut out = rig.send(status(Status::Resting));
    out.extend(rig.send(configured_again(AuthState::SignedIn)));
    out.extend(rig.send(status(Status::Ready)));
    out.extend(settle(&mut rig));
    assert!(events(&out).is_empty(), "{:?}", events(&out));
    assert_eq!(rig.worker.account_gen, account);
    assert_eq!(rig.worker.browse.generation, generation);
    assert!(rig.worker.signed_in);
}

#[test]
fn a_sign_in_that_is_gone_after_the_rest_ends_the_account() {
    let mut rig = new_rig(&[]);
    rig.send(status(Status::Ready));
    sign_in_browse(&mut rig);
    rig.send(status(Status::Resting));
    let out = rig.send(configured_again(AuthState::SignedOut));
    assert!(
        events(&out)
            .iter()
            .any(|event| matches!(event, AppleEvent::Account(AppleAccount::SignedOut)))
    );
    assert!(!rig.worker.signed_in);
}

#[test]
fn a_player_that_does_not_come_back_is_a_lost_one() {
    let mut rig = new_rig(&[]);
    rig.send(status(Status::Ready));
    sign_in_browse(&mut rig);
    rig.send(status(Status::Resting));
    let out = rig.send(status(Status::Recovering));
    assert!(events(&out).iter().any(|event| matches!(
        event,
        AppleEvent::Status {
            state: banana_ipc::AppleState::Recovering,
            ..
        }
    )));
    assert!(!rig.worker.signed_in);
}
