use super::*;

const CODE: &str = "K7MQ4-XP2RT9";

/// Robin's and Ana's Bananas: Ana's Mash knows Robin is online with his key, and the other way round.
fn two() -> (Mash, Mash) {
    let mut robin = Mash::default();
    let mut ana = Mash::default();
    let now = Instant::now();
    let Some(Call::Open(robin_open)) = robin.next_call("robin", now) else {
        panic!("open")
    };
    let Some(Call::Open(ana_open)) = ana.next_call("ana", now) else {
        panic!("open")
    };
    let key = |body: &str| {
        serde_json::from_str::<serde_json::Value>(body).unwrap()["key"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    robin.take_online(
        &serde_json::json!({ "online": [{ "handle": "ana", "keys": [key(&ana_open)] }] }),
    );
    ana.take_online(
        &serde_json::json!({ "online": [{ "handle": "robin", "keys": [key(&robin_open)] }] }),
    );
    (robin, ana)
}

/// Robin invites Ana; returns what the site would hand Ana.
fn invite(robin: &mut Mash) -> serde_json::Value {
    assert!(robin.want("ana".to_owned(), Instant::now()));
    robin.code_ready("robin", CODE, Instant::now());
    let Some(Call::Invite(body)) = robin.next_call("robin", Instant::now()) else {
        panic!("invite")
    };
    let body: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(body["to"], "ana");
    assert!(
        !body.to_string().contains("XP2RT9"),
        "the secret never goes out in the clear"
    );
    assert!(!body.to_string().contains("K7MQ4"), "nor the room");
    serde_json::json!({ "ok": true, "invites": [{
        "id": "i_1", "from": { "handle": "robin", "name": "Robin Hale" }, "data": body["sealed"][0]["data"],
    }] })
}

#[test]
fn an_invite_goes_sealed_and_joins_with_the_code_without_the_page_seeing_it() {
    let (mut robin, mut ana) = two();
    let answer = invite(&mut robin);
    let now = Instant::now();
    ana.opened(200, &answer.to_string(), "ana", false, now);
    let status = serde_json::to_value(ana.status(true, now)).unwrap();
    assert_eq!(
        status["invites"],
        serde_json::json!([{ "id": "i_1", "handle": "robin", "name": "Robin Hale" }])
    );
    assert!(!status.to_string().contains("XP2RT9"));
    // The site repeats an invite until it runs out: it shows once.
    ana.opened(200, &answer.to_string(), "ana", false, now);
    assert_eq!(
        serde_json::to_value(ana.status(true, now)).unwrap()["invites"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    ana.join("i_1", now);
    assert_eq!(ana.take_join().unwrap().as_str(), CODE);
    assert!(
        serde_json::to_value(ana.status(true, now)).unwrap()["invites"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn an_invite_for_someone_else_from_another_sender_or_while_busy_is_dropped() {
    let (mut robin, mut ana) = two();
    let answer = invite(&mut robin);
    let now = Instant::now();
    let as_mila = answer
        .to_string()
        .replace("\"handle\":\"robin\"", "\"handle\":\"mila\"");
    ana.opened(200, &as_mila, "ana", false, now);
    assert!(
        serde_json::to_value(ana.status(true, now)).unwrap()["invites"]
            .as_array()
            .unwrap()
            .is_empty(),
        "another sender"
    );
    let (mut robin, mut ana) = two();
    let answer = invite(&mut robin);
    ana.opened(200, &answer.to_string(), "jonas", false, now);
    assert!(
        serde_json::to_value(ana.status(true, now)).unwrap()["invites"]
            .as_array()
            .unwrap()
            .is_empty(),
        "not for me"
    );
    let (mut robin, mut ana) = two();
    let answer = invite(&mut robin);
    ana.opened(200, &answer.to_string(), "ana", true, now);
    assert!(
        serde_json::to_value(ana.status(true, now)).unwrap()["invites"]
            .as_array()
            .unwrap()
            .is_empty(),
        "in a Mash"
    );
}

#[test]
fn not_now_keeps_that_friend_away_for_ten_minutes() {
    let (mut robin, mut ana) = two();
    let answer = invite(&mut robin);
    let now = Instant::now();
    ana.opened(200, &answer.to_string(), "ana", false, now);
    ana.not_now("i_1", now);
    let again = answer.to_string().replace("i_1", "i_2");
    ana.opened(200, &again, "ana", false, now + Duration::from_secs(60));
    assert!(
        serde_json::to_value(ana.status(true, now)).unwrap()["invites"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(ana.take_join().is_none());
}

#[test]
fn only_online_friends_can_be_invited_and_a_mash_that_ends_takes_its_invites_back() {
    let (mut robin, _) = two();
    assert!(!robin.want("mila".to_owned(), Instant::now()), "offline");
    let _ = invite(&mut robin);
    assert!(
        !robin.want("ana".to_owned(), Instant::now()),
        "invited already"
    );
    assert_eq!(
        serde_json::to_value(robin.status(true, Instant::now())).unwrap()["invited"],
        serde_json::json!(["ana"])
    );
    robin.mash_over();
    assert!(
        matches!(robin.next_call("robin", Instant::now()), Some(Call::TakeBack(h)) if h == "ana")
    );
    assert!(
        robin.want("ana".to_owned(), Instant::now()),
        "a new Mash may invite again"
    );
}

#[test]
fn an_invite_already_shown_stays_shown_after_signing_out_and_in() {
    let (mut robin, mut ana) = two();
    let answer = invite(&mut robin).to_string();
    let now = Instant::now();
    ana.opened(200, &answer, "ana", false, now);
    ana.join("i_1", now);
    assert!(ana.take_join().is_some());
    // The site may still hand out the same invite, sealed to this run's key, with a code that is used up.
    ana.reset();
    ana.opened(200, &answer, "ana", false, now);
    assert!(
        serde_json::to_value(ana.status(true, now)).unwrap()["invites"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn the_open_signal_waits_after_a_refusal_and_an_old_list_shows_nobody_online() {
    let (mut robin, _) = two();
    let now = Instant::now();
    assert!(robin.next_call("robin", now).is_none(), "every 10 seconds");
    robin.opened(409, "{}", "robin", false, now);
    assert!(robin.next_call("robin", now + OPEN_EVERY).is_none());
    assert!(matches!(
        robin.next_call("robin", now + REFUSED_EVERY),
        Some(Call::Open(_))
    ));
    assert!(
        robin.close_call().is_none(),
        "the site keeps nothing after a refusal"
    );
    robin.opened(200, "{}", "robin", false, now);
    assert!(matches!(robin.close_call(), Some(Call::Close)));
    assert!(
        serde_json::to_value(robin.status(false, now)).unwrap()["online"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn keys_that_are_not_keys_make_a_friend_offline() {
    let mut robin = Mash::default();
    robin.take_online(&serde_json::json!({ "online": [
        { "handle": "ana", "keys": ["short"] }, { "handle": "Bad Name", "keys": [] }, { "handle": "mila" },
    ] }));
    assert!(!robin.is_online("ana") && !robin.is_online("mila"));
}

#[test]
fn an_invite_the_site_refused_or_forgot_can_be_sent_again() {
    let (mut robin, _) = two();
    let _ = invite(&mut robin);
    let now = Instant::now();
    // Offline, too many or no answer: the + is back at once.
    robin.invite_failed();
    assert!(
        serde_json::to_value(robin.status(true, now)).unwrap()["invited"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(robin.want("ana".to_owned(), now));
    // Two minutes on, the site forgot the invite; the friend may have missed it.
    let (mut robin, _) = two();
    let _ = invite(&mut robin);
    assert!(!robin.want("ana".to_owned(), now + SHOWN_FOR - Duration::from_secs(1)));
    let later = now + SHOWN_FOR + Duration::from_secs(1);
    assert!(
        serde_json::to_value(robin.status(true, later)).unwrap()["invited"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(robin.want("ana".to_owned(), later));
}
