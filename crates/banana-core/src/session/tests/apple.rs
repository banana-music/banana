//! What a sign-out and an expired sign-in of Apple Music leave in the queue.

use super::*;
use crate::ids::LocalId;

/// An Apple song: `track` makes those. This one is a song of the PC.
fn pc(name: &str) -> TrackMeta {
    let mut id = [0_u8; 16];
    id[..name.len()].copy_from_slice(name.as_bytes());
    TrackMeta {
        identity: TrackIdentity::Local(LocalId::from_bytes(id)),
        ..track(name)
    }
}

/// Names that start with `a` are Apple songs, the others songs of the PC.
fn song(name: &str) -> TrackMeta {
    if name.starts_with('a') {
        track(name)
    } else {
        pc(name)
    }
}

fn collection(s: &mut Session, name: &str, songs: &[&str]) -> Vec<Effect> {
    command(
        s,
        Command::StartCollection {
            source: source(name),
            tracks: songs.iter().map(|name| song(name)).collect(),
            start_at: 0,
            picked: false,
        },
    )
}

fn add(s: &mut Session, name: &str) {
    command(s, Command::AddToEnd { track: song(name) });
}

fn event(s: &mut Session, event: AccountEvent) -> Vec<Effect> {
    s.handle(Input::Account(event))
}

fn sign_out(s: &mut Session) -> Vec<Effect> {
    event(
        s,
        AccountEvent::AppleRemoved {
            reason: WipeReason::SignOut,
        },
    )
}

/// The current song, a `*` when it should play, and the songs up next.
fn shown(s: &Session) -> String {
    let QueueSnapshot::Open {
        current,
        picks,
        lane,
        tail,
        ..
    } = s.snapshot()
    else {
        panic!("locked")
    };
    let title = |view: &EntryView| view.entry.track.title.to_string();
    let up: Vec<_> = picks.iter().chain(&lane).chain(&tail).map(title).collect();
    format!(
        "{}{} | {}",
        current.as_ref().map_or("-".into(), title),
        if s.playing { "*" } else { "" },
        up.join(" ")
    )
}

fn next(s: &mut Session) {
    command(s, Command::Next);
}

/// Up next with songs of both kinds in every group.
fn mixed(first: &str) -> Session {
    let mut s = session();
    collection(&mut s, "list", &[first, "a1", "l1", "a2", "l2"]);
    for name in ["a3", "p1"] {
        command(&mut s, Command::PlayNext { track: song(name) });
    }
    add(&mut s, "a4");
    add(&mut s, "t1");
    s
}

#[test]
fn a_sign_out_removes_only_the_apple_songs_and_the_next_one_left_stands_paused() {
    let mut s = mixed("a0");
    assert_eq!(shown(&s), "a0* | p1 a3 a1 l1 a2 l2 a4 t1");
    let effects = sign_out(&mut s);
    assert_eq!(shown(&s), "p1 | l1 l2 t1");
    let loaded = window(&effects);
    assert!(!loaded.playing);
    assert_eq!(loaded.position_ms, 0);
    assert!(effects.contains(&Effect::Wiped(WipeReason::SignOut)));
    assert_eq!(
        notice(&effects).kind,
        NoticeKind::AppleCleared {
            reason: WipeReason::SignOut,
            removed: 5
        }
    );
    assert!(!format!("{s:?}").contains("Catalog"), "{s:?}");
}

#[test]
fn a_song_of_another_source_plays_on_through_a_sign_out() {
    let mut s = mixed("l0");
    let id = s.queue.current.as_ref().unwrap().id;
    s.handle(Input::Player(PlayerReport::Position {
        entry: id,
        position_ms: 4_000,
    }));
    let effects = sign_out(&mut s);
    assert_eq!(shown(&s), "l0* | p1 l1 l2 t1");
    let loaded = window(&effects);
    assert_eq!(loaded.current.as_ref().unwrap().entry, id);
    assert_eq!((loaded.playing, loaded.position_ms), (true, 4_000));
    assert!(!effects.iter().any(|e| matches!(
        e,
        Effect::Player(PlayerCommand::Pause | PlayerCommand::ResetSession)
    )));
}

#[test]
fn nothing_brings_a_removed_apple_song_back() {
    // Back and Repeat all.
    let mut s = session();
    command(
        &mut s,
        Command::SetRepeat {
            mode: RepeatMode::All,
        },
    );
    collection(&mut s, "list", &["l0", "a1", "l2", "a3"]);
    next(&mut s);
    next(&mut s);
    sign_out(&mut s);
    assert_eq!(shown(&s), "l2* | ");
    command(&mut s, Command::Previous);
    assert_eq!(shown(&s), "l0* | l2");
    for _ in 0..6 {
        next(&mut s);
        assert!(!format!("{s:?}").contains("Catalog"));
    }

    // Undo of a removal, a clear and a replaced collection, from the button and from the notice.
    for edit in 0..3 {
        let mut s = mixed("l0");
        let effects = match edit {
            0 => {
                let entry = s.queue.lane[0].id;
                command(&mut s, Command::Remove { entry })
            }
            1 => command(&mut s, Command::ClearQueue),
            _ => {
                let asked = collection(&mut s, "other", &["l8", "l9"]);
                let prompt = prompt(&asked).id;
                command(
                    &mut s,
                    Command::ResolveKeepQueue {
                        prompt,
                        choice: KeepQueueChoice::StartInstead,
                    },
                )
            }
        };
        let token = notice(&effects).undo.expect("can be undone");
        sign_out(&mut s);
        for scope in [UndoScope::Notice(token), UndoScope::Global] {
            command(&mut s, Command::Undo { scope });
            assert!(!format!("{s:?}").contains("Catalog"), "edit {edit}");
        }
    }

    // The question about a collection with an Apple song.
    let mut s = mixed("l0");
    let asked = collection(&mut s, "other", &["l8", "a9"]);
    sign_out(&mut s);
    let answer = Command::ResolveKeepQueue {
        prompt: prompt(&asked).id,
        choice: KeepQueueChoice::StartInstead,
    };
    assert_eq!(s.validate(&answer), Err(CoreError::StalePrompt));

    // A late report about a song that was handed to a player.
    let mut s = session();
    collection(&mut s, "list", &["l0", "a1", "l2"]);
    let handed = s.queue.lane[0].id;
    sign_out(&mut s);
    s.handle(Input::Player(PlayerReport::Started { entry: handed }));
    assert_eq!(shown(&s), "l0* | l2");
}

#[test]
fn a_sign_out_with_only_apple_songs_leaves_an_open_empty_queue() {
    let mut s = session();
    collection(&mut s, "list", &["a0", "a1"]);
    let effects = sign_out(&mut s);
    assert_eq!(shown(&s), "- | ");
    assert!(window(&effects).current.is_none());
    add(&mut s, "l1");
    assert_eq!(shown(&s), "- | l1");
    // And one without any changes nothing that plays.
    let effects = sign_out(&mut s);
    assert!(!effects.iter().any(|e| matches!(e, Effect::Player(_))));
}

/// Repeat all starts the cycle again when the Apple songs were all that was left of it.
#[test]
fn repeat_all_goes_on_with_the_songs_that_are_left() {
    let mut s = session();
    command(
        &mut s,
        Command::SetRepeat {
            mode: RepeatMode::All,
        },
    );
    collection(&mut s, "list", &["l0", "l1", "a2"]);
    next(&mut s);
    next(&mut s);
    assert_eq!(shown(&s), "a2* | l0 l1 a2");
    sign_out(&mut s);
    assert_eq!(shown(&s), "l0 | l1");
    next(&mut s);
    assert_eq!(shown(&s), "l1* | l0 l1");
}

fn repeating(songs: &[&str], start_at: u32) -> Session {
    let mut s = session();
    command(
        &mut s,
        Command::SetRepeat {
            mode: RepeatMode::All,
        },
    );
    command(
        &mut s,
        Command::StartCollection {
            source: source("list"),
            tracks: songs.iter().map(|name| song(name)).collect(),
            start_at,
            picked: false,
        },
    );
    s
}

/// The titles of the next `count` songs.
fn coming(s: &mut Session, count: usize) -> String {
    let titles: Vec<_> = (0..count)
        .map(|_| {
            next(s);
            s.queue.current.as_ref().unwrap().track.title.to_string()
        })
        .collect();
    titles.join(" ")
}

#[test]
fn repeat_all_leaves_out_the_apple_songs_from_before_the_start_after_a_sign_out() {
    let mut s = repeating(&["a0", "l1", "a2", "l3", "a4", "l5"], 3);
    sign_out(&mut s);
    assert_eq!(coming(&mut s, 7), "l5 l1 l3 l5 l1 l3 l5");
}

#[test]
fn repeat_all_plays_the_whole_list_again_after_an_expired_sign_in() {
    let list = ["a0", "l1", "a2", "l3", "a4"];
    let whole = "a0 l1 a2 l3 a4";
    // From the middle, before the next round waits in the lane.
    let mut s = repeating(&list, 2);
    event(&mut s, AccountEvent::AppleExpired);
    event(&mut s, AccountEvent::AppleConfirmed);
    assert_eq!(shown(&s), "a2 | l3 a4");
    assert_eq!(coming(&mut s, 7), format!("l3 a4 {whole}"));

    // While the next round waits: nothing happens, a song is added in front of it, or it begins.
    let waiting = |list: &[&str]| {
        let mut s = repeating(list, 0);
        for _ in 1..list.len() {
            next(&mut s);
        }
        event(&mut s, AccountEvent::AppleExpired);
        s
    };
    let list = ["a0", "l1", "a2", "l3"];
    let mut s = waiting(&list);
    assert_eq!(shown(&s), "l3* | l1 l3");
    event(&mut s, AccountEvent::AppleConfirmed);
    assert_eq!(shown(&s), "l3* | a0 l1 a2 l3");
    assert_eq!(coming(&mut s, 8), "a0 l1 a2 l3 a0 l1 a2 l3");

    let mut s = waiting(&list);
    add(&mut s, "t1");
    event(&mut s, AccountEvent::AppleConfirmed);
    assert_eq!(shown(&s), "l3* | t1");
    assert_eq!(coming(&mut s, 9), "t1 a0 l1 a2 l3 a0 l1 a2 l3");

    let mut s = waiting(&list);
    next(&mut s);
    assert_eq!(shown(&s), "l1* | l3");
    event(&mut s, AccountEvent::AppleConfirmed);
    let round = coming(&mut s, 3);
    for name in ["a0", "a2", "l3"] {
        assert!(round.contains(name), "{round}");
    }

    // The current one is an Apple song and the only other one stands in for it.
    let mut s = waiting(&["l0", "a1"]);
    event(&mut s, AccountEvent::AppleConfirmed);
    assert_eq!(coming(&mut s, 4), "l0 a1 l0 a1");

    // Every song left of the round is Apple's, so a next round began without them. Untouched, it all comes back.
    let mut s = repeating(&["l1", "l2", "a1", "a2"], 2);
    event(&mut s, AccountEvent::AppleExpired);
    event(&mut s, AccountEvent::AppleConfirmed);
    assert_eq!(shown(&s), "a1 | a2");
    assert_eq!(coming(&mut s, 5), "a2 l1 l2 a1 a2");
}

#[test]
fn a_list_that_arrives_in_parts_brings_in_no_apple_song_while_they_are_aside() {
    let mut s = session();
    event(&mut s, AccountEvent::AppleExpired);
    for blocked in [
        Command::StartList {
            list: 1,
            source: source("list"),
            tracks: vec![song("l0"), song("a1")],
            picked: false,
        },
        Command::ExtendList {
            list: 1,
            tracks: vec![song("a1")],
            earlier: false,
        },
    ] {
        assert_eq!(s.validate(&blocked), Err(CoreError::AccountLocked));
    }
}

#[test]
fn an_expired_sign_in_sets_the_apple_songs_aside_and_the_same_account_gets_them_back() {
    for first in ["a0", "l0"] {
        let mut s = mixed(first);
        next(&mut s);
        command(&mut s, Command::Previous);
        let id = s.queue.current.as_ref().unwrap().id;
        s.handle(Input::Player(PlayerReport::Position {
            entry: id,
            position_ms: 4_000,
        }));
        let before = shown(&s);
        let (round, history) = (format!("{:?}", s.round), format!("{:?}", s.history));
        let effects = event(&mut s, AccountEvent::AppleExpired);
        assert!(!format!("{effects:?}").contains("Catalog"), "{effects:?}");
        assert_eq!(
            shown(&s),
            if first == "a0" {
                "p1 | l1 l2 t1"
            } else {
                "l0* | p1 l1 l2 t1"
            }
        );
        // A second report changes nothing.
        assert!(event(&mut s, AccountEvent::AppleExpired).is_empty());
        let effects = event(&mut s, AccountEvent::AppleConfirmed);
        assert_eq!(shown(&s), before.replace("a0*", "a0"));
        assert_eq!(window(&effects).playing, first == "l0");
        assert_eq!(s.position_ms, 4_000);
        assert_eq!(format!("{:?}", s.round), round);
        assert_eq!(format!("{:?}", s.history), history);
    }
}

#[test]
fn an_apple_song_that_was_passed_over_gets_a_turn_after_the_sign_in_is_back() {
    let mut s = session();
    collection(&mut s, "list", &["l0", "a1", "l2", "l3"]);
    next(&mut s);
    fails(&mut s, UnavailableReason::Restricted);
    assert_eq!(shown(&s), "l2* | a1 l3");
    event(&mut s, AccountEvent::AppleExpired);
    event(&mut s, AccountEvent::AppleConfirmed);
    assert_eq!(shown(&s), "l2* | a1 l3");
    next(&mut s);
    assert_eq!(shown(&s), "a1* | l3");
}

#[test]
fn while_the_apple_songs_are_aside_the_others_can_be_used_and_no_apple_song_comes_in() {
    let mut s = mixed("a0");
    event(&mut s, AccountEvent::AppleExpired);
    for blocked in [
        Command::PlayNext { track: song("a9") },
        Command::PlayNextRun {
            track: song("a9"),
            join: false,
        },
        Command::AddToEnd { track: song("a9") },
        Command::AppendArtistTrack { track: song("a9") },
        Command::PlayNow {
            track: song("a9"),
            origin: Origin::Pick,
        },
        Command::InsertBefore {
            tracks: vec![song("l9"), song("a9")],
            before: None,
        },
    ] {
        assert_eq!(s.validate(&blocked), Err(CoreError::AccountLocked));
    }
    command(&mut s, Command::TogglePlay);
    next(&mut s);
    assert_eq!(shown(&s), "l1* | l2 t1");
    command(&mut s, Command::Previous);
    assert_eq!(shown(&s), "p1* | l1 l2 t1");
    // The song that plays goes on. The Apple song from before is in the history, like after any other change of song.
    event(&mut s, AccountEvent::AppleConfirmed);
    assert_eq!(shown(&s), "p1* | a3 a1 l1 a2 l2 a4 t1");
    command(&mut s, Command::Previous);
    assert_eq!(shown(&s), "a0* | p1 a3 a1 l1 a2 l2 a4 t1");
}

#[test]
fn what_the_listener_cleared_or_replaced_meanwhile_does_not_come_back() {
    let mut s = mixed("l0");
    event(&mut s, AccountEvent::AppleExpired);
    command(&mut s, Command::ClearQueue);
    event(&mut s, AccountEvent::AppleConfirmed);
    assert_eq!(shown(&s), "l0* | ");

    let mut s = session();
    collection(&mut s, "list", &["l0", "a1"]);
    add(&mut s, "a4");
    event(&mut s, AccountEvent::AppleExpired);
    collection(&mut s, "other", &["l8", "l9"]);
    event(&mut s, AccountEvent::AppleConfirmed);
    assert_eq!(shown(&s), "l8* | l9 a4");
}

#[test]
fn songs_set_aside_are_gone_after_a_sign_out_or_another_account() {
    for last in [
        AccountEvent::AppleRemoved {
            reason: WipeReason::SignOut,
        },
        AccountEvent::AppleRemoved {
            reason: WipeReason::AccountUnmatched,
        },
        AccountEvent::AppleRemoved {
            reason: WipeReason::AccountChanged,
        },
        // The full reset of a mode switch.
        AccountEvent::SignedOut,
    ] {
        let mut s = mixed("a0");
        event(&mut s, AccountEvent::AppleExpired);
        event(&mut s, last);
        event(
            &mut s,
            AccountEvent::Reauthorized {
                result: AccountMatch::Confirmed,
            },
        );
        event(&mut s, AccountEvent::AppleConfirmed);
        assert!(!format!("{s:?}").contains("Catalog"), "{s:?}");
        command(&mut s, Command::PlayNext { track: song("a9") });
        assert!(shown(&s).contains("a9"), "Apple songs can be added again");
    }
}

/// A session with the marker title in every place a title can sit.
fn everywhere(current: &str) -> Session {
    let mut s = session();
    command(
        &mut s,
        Command::SetRepeat {
            mode: RepeatMode::All,
        },
    );
    collection(&mut s, "list", &["amarker", "l1", "amarker", "l2"]);
    next(&mut s);
    command(
        &mut s,
        Command::PlayNext {
            track: song("amarker"),
        },
    );
    add(&mut s, "amarker");
    let removed = s.queue.lane[0].id;
    command(&mut s, Command::Remove { entry: removed });
    if current == "amarker" {
        next(&mut s);
    }
    let id = s.queue.current.as_ref().unwrap().id;
    s.handle(Input::Player(PlayerReport::Failed {
        entry: id,
        reason: UnavailableReason::Restricted,
    }));
    s.last_prompt += 1;
    s.pending = Some(PendingCollection {
        id: PromptId(s.last_prompt),
        source: source("other"),
        tracks: vec![song("amarker")],
        start_at: 0,
        picked: false,
    });
    s
}

/// Whatever ends the account, no title of its songs is left in what the page gets, then or after any later command.
#[test]
fn no_apple_title_reaches_the_page_after_its_account_is_gone() {
    let removed = |reason| AccountEvent::AppleRemoved { reason };
    for ended in [
        removed(WipeReason::SignOut),
        removed(WipeReason::AccountChanged),
        removed(WipeReason::AccountUnmatched),
        AccountEvent::AppleExpired,
    ] {
        for current in ["amarker", "l1"] {
            let mut s = everywhere(current);
            let before = serde_json::to_string(&s.snapshot()).unwrap();
            assert!(before.contains("amarker"));
            let ids: Vec<_> = s
                .queue
                .current
                .iter()
                .chain(s.queue.upcoming())
                .filter(|entry| entry.track.title.as_str() == "amarker")
                .map(|entry| entry.id)
                .collect();
            assert!(!ids.is_empty());
            let clean = |s: &Session, effects: &[Effect], what: &str| {
                let page = serde_json::to_string(&s.snapshot()).unwrap();
                assert!(!page.contains("amarker"), "{ended:?} {what}: {page}");
                assert!(!format!("{s:?}{effects:?}").contains("amarker"), "{what}");
            };
            let effects = event(&mut s, ended.clone());
            clean(&s, &effects, "at once");
            for entry in ids {
                // The same answer as for an id that never was.
                for command in [
                    Command::Jump { entry },
                    Command::Remove { entry },
                    Command::RetryEntry { entry },
                ] {
                    assert_eq!(s.validate(&command), Err(CoreError::UnknownEntry));
                }
                for report in [
                    PlayerReport::Started { entry },
                    PlayerReport::Position {
                        entry,
                        position_ms: 5,
                    },
                    PlayerReport::Ended { entry },
                    PlayerReport::Failed {
                        entry,
                        reason: UnavailableReason::Restricted,
                    },
                ] {
                    let before = shown(&s);
                    let effects = s.handle(Input::Player(report));
                    clean(&s, &effects, "report");
                    assert_eq!(shown(&s), before);
                }
            }
            for later in [
                Command::Undo {
                    scope: UndoScope::Global,
                },
                Command::Previous,
                Command::Previous,
                Command::Next,
                Command::Next,
                Command::Next,
                Command::SetShuffle { on: true },
                Command::ClearQueue,
                Command::Undo {
                    scope: UndoScope::Global,
                },
            ] {
                let what = format!("{later:?}");
                let effects = command(&mut s, later);
                clean(&s, &effects, &what);
            }
        }
    }
}

/// A notice speaks of removed songs only when there were some.
#[test]
fn the_notice_names_removed_songs_only_when_there_were_some() {
    for reason in [
        WipeReason::SignOut,
        WipeReason::AccountChanged,
        WipeReason::AccountUnmatched,
    ] {
        for removed in [0, 1] {
            let text = NoticeKind::AppleCleared { reason, removed }.text();
            assert_eq!(text.contains("removed from your queue"), removed > 0);
        }
    }
}

fn start_list(s: &mut Session, name: &str, songs: &[&str]) {
    command(
        s,
        Command::StartList {
            list: 1,
            source: source(name),
            tracks: songs.iter().map(|name| song(name)).collect(),
            picked: false,
        },
    );
}

fn ends() -> [AccountEvent; 2] {
    [
        AccountEvent::AppleRemoved {
            reason: WipeReason::SignOut,
        },
        AccountEvent::AppleExpired,
    ]
}

/// A PC song dropped between the songs of an Apple playlist knows its name, and it stays in the queue.
#[test]
fn an_apple_list_name_leaves_the_rows_that_stay() {
    for ended in ends() {
        let mut s = session();
        start_list(&mut s, "amarkerlist", &["a1", "a2", "a3"]);
        let before = s.queue.lane.last().unwrap().id;
        command(
            &mut s,
            Command::InsertBefore {
                tracks: vec![song("l1")],
                before: Some(before),
            },
        );
        let whole = format!("{:?}", s.queue.upcoming().collect::<Vec<_>>());
        event(&mut s, ended.clone());
        assert!(!format!("{s:?}").contains("amarkerlist"), "{ended:?}");
        if ended == AccountEvent::AppleExpired {
            event(&mut s, AccountEvent::AppleConfirmed);
            assert_eq!(
                format!("{:?}", s.queue.upcoming().collect::<Vec<_>>()),
                whole
            );
        }
    }
}

/// The step that puts back the collection before a new one names it, also when its songs were cleared before.
#[test]
fn an_apple_list_name_is_not_said_by_a_later_undo() {
    for ended in ends() {
        for cleared in [false, true] {
            let mut s = session();
            start_list(&mut s, "amarkerlist", &["a1", "a2", "a3"]);
            if cleared {
                command(
                    &mut s,
                    Command::PlayNow {
                        track: song("l0"),
                        origin: Origin::Pick,
                    },
                );
                command(&mut s, Command::ClearQueue);
                s.history = History::default();
            }
            add(&mut s, "l1");
            add(&mut s, "l2");
            event(&mut s, ended.clone());
            assert!(!format!("{s:?}").contains("amarkerlist"), "{ended:?}");
            let mut effects = collection(&mut s, "pclist", &["l3", "l4"]);
            let prompt = s.pending.as_ref().unwrap().id;
            effects.extend(command(
                &mut s,
                Command::ResolveKeepQueue {
                    prompt,
                    choice: KeepQueueChoice::StartInstead,
                },
            ));
            let undone = command(
                &mut s,
                Command::Undo {
                    scope: UndoScope::Global,
                },
            );
            let text = notice(&undone).kind.text();
            assert!(text.starts_with("Upcoming songs restored."), "{text}");
            assert!(!format!("{effects:?}{undone:?}").contains("amarkerlist"));
        }
    }
}

/// The listener's own playlist, with songs of both kinds, keeps its name.
#[test]
fn a_mixed_list_keeps_its_name() {
    for ended in ends() {
        let mut s = session();
        start_list(&mut s, "mine", &["a1", "l1", "a2"]);
        event(&mut s, ended);
        assert_eq!(s.queue.lane_source, Some(source("mine")));
    }
}

/// The Undo step of a new start holds the song before it, Banana's own songs and the queued song that was started. None of
/// them comes back once their account is gone.
#[test]
fn undo_of_a_new_start_brings_no_apple_song_back() {
    for ended in ends() {
        for name in ["a2", "l2"] {
            let mut s = session();
            play(&mut s, "a1");
            command(&mut s, Command::AddToEnd { track: song(name) });
            command(
                &mut s,
                Command::AppendAutoplay {
                    track: song("a3"),
                    related: false,
                },
            );
            command(
                &mut s,
                Command::PlayNow {
                    track: song(name),
                    origin: Origin::Pick,
                },
            );
            assert_eq!(shown(&s), format!("{name}* | "));
            event(&mut s, ended.clone());
            let left = shown(&s);
            undo(&mut s, UndoScope::Global);
            assert_eq!(shown(&s), left, "{ended:?}");
            assert!(!left.contains('a'), "{left}");
        }
    }
}

/// Autoplay's Apple songs are out of reach while the sign-in is gone, and a new start clears them like the others.
#[test]
fn autoplay_songs_set_aside_do_not_come_back_after_a_new_start() {
    for start in [false, true] {
        let mut s = session();
        command(
            &mut s,
            Command::PlayNow {
                track: song("l1"),
                origin: Origin::Pick,
            },
        );
        add(&mut s, "a1");
        command(
            &mut s,
            Command::AppendAutoplay {
                track: song("a2"),
                related: false,
            },
        );
        event(&mut s, AccountEvent::AppleExpired);
        let refused = s.handle(Input::Command(Command::AppendAutoplay {
            track: song("a3"),
            related: false,
        }));
        assert_eq!(shown(&s), "l1* | ", "{refused:?}");
        if start {
            command(
                &mut s,
                Command::PlayNow {
                    track: song("l2"),
                    origin: Origin::Pick,
                },
            );
        }
        event(&mut s, AccountEvent::AppleConfirmed);
        assert_eq!(shown(&s), if start { "l2* | a1" } else { "l1* | a1 a2" });
    }
}
