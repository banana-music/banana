use super::*;
use banana_core::session::{
    AccountEvent, Command, Effect, Input, QueueSnapshot, Session, SessionConfig,
};
use banana_core::track::{PlainText, TrackMeta};
use banana_core::{account::AccountMatch, ids::CatalogId, queue::Origin};

fn id(raw: u64) -> EntryId {
    EntryId::from_raw(raw)
}

fn slot(entry: u64, name: &str) -> WindowSlot {
    WindowSlot {
        entry: id(entry),
        track: TrackMeta {
            identity: TrackIdentity::Catalog(CatalogId::new(name).unwrap()),
            library_id: None,
            title: PlainText::sanitize(name),
            artist: PlainText::sanitize("artist"),
            album: None,
            duration_ms: Some(10_000),
        },
    }
}

fn load(
    fake: &mut FakePlaybackEngine,
    rev: u64,
    playing: bool,
    position_ms: u32,
    next: [Option<WindowSlot>; 2],
) {
    fake.apply(&PlayerCommand::LoadWindow(PlayerWindow {
        rev: WindowRev(rev),
        current: Some(slot(1, "A")),
        next,
        playing,
        position_ms,
    }))
    .unwrap();
}

#[test]
fn delayed_confirmation_and_late_rejection_are_ordered() {
    let mut fake = FakePlaybackEngine::new(FakeScript {
        reject: [(slot(2, "B").track.identity, UnavailableReason::Restricted)].into(),
        late_reject_ms: Some(750),
        ..FakeScript::default()
    });
    assert_eq!(fake.kind(), EngineKind::Fake);
    assert_eq!(fake.drain_reports(), [PlayerReport::Ready]);
    load(
        &mut fake,
        1,
        false,
        0,
        [Some(slot(2, "B")), Some(slot(3, "C"))],
    );
    fake.advance(199);
    assert!(fake.drain_reports().is_empty());
    fake.advance(1);
    assert_eq!(
        fake.drain_reports(),
        [
            PlayerReport::Accepted {
                rev: WindowRev(1),
                entry: id(1)
            },
            PlayerReport::Accepted {
                rev: WindowRev(1),
                entry: id(3)
            },
        ]
    );
    fake.advance(549);
    assert!(fake.drain_reports().is_empty());
    fake.advance(1);
    assert_eq!(
        fake.drain_reports(),
        [PlayerReport::Rejected {
            rev: WindowRev(1),
            entry: id(2),
            reason: UnavailableReason::Restricted,
        }]
    );
}

#[test]
fn handoff_at_exact_boundary_ignores_replacement_but_earlier_changes_work() {
    for (position, expected) in [(4999, id(3)), (5000, id(2))] {
        let mut fake = FakePlaybackEngine::new(FakeScript::default());
        load(&mut fake, 1, true, 0, [Some(slot(2, "B")), None]);
        fake.advance(position);
        assert_eq!(
            fake.state().buffered_next,
            (position == 5000).then_some(id(2))
        );
        load(&mut fake, 2, true, position, [Some(slot(3, "C")), None]);
        fake.drain_reports();
        fake.advance(10_000 - position);
        assert!(fake.drain_reports().ends_with(&[
            PlayerReport::Ended { entry: id(1) },
            PlayerReport::Started { entry: expected },
        ]));
        assert_eq!(fake.state().current, Some(expected));
    }
}

#[test]
fn seek_is_counted_once_pause_freezes_time_and_crash_drops_pending_state() {
    let mut fake = FakePlaybackEngine::new(FakeScript::default());
    assert_eq!(fake.apply(&PlayerCommand::Play), Err(EngineError::NotReady));
    load(&mut fake, 1, true, 0, [None, None]);
    fake.apply(&PlayerCommand::Seek { position_ms: 500 })
        .unwrap();
    fake.apply(&PlayerCommand::Pause).unwrap();
    fake.advance(50);
    assert_eq!(fake.state().position_ms, 500);
    assert_eq!(fake.state().seeks_applied, 1);
    fake.crash();
    assert_eq!(fake.drain_reports(), [PlayerReport::EngineRestarted]);
    assert_eq!(fake.apply(&PlayerCommand::Play), Err(EngineError::Crashed));
    assert!(fake.state().crashed);
    assert_eq!(fake.state().current, None);
    fake.advance(1000);
    assert!(fake.drain_reports().is_empty());
    load(&mut fake, 2, false, 500, [None, None]);
    assert!(!fake.state().crashed);
    assert!(!fake.state().playing);
    assert_eq!(fake.state().position_ms, 500);
}

fn send(session: &mut Session, fake: &mut FakePlaybackEngine, input: Input) -> Vec<Effect> {
    let effects = session.handle(input);
    for effect in &effects {
        if let Effect::Player(command) = effect {
            fake.apply(command).unwrap();
        }
    }
    effects
}

fn pump(session: &mut Session, fake: &mut FakePlaybackEngine) -> Vec<Effect> {
    let mut effects = Vec::new();
    for _ in 0..8 {
        let reports = fake.drain_reports();
        if reports.is_empty() {
            return effects;
        }
        for report in reports {
            effects.extend(send(session, fake, Input::Player(report)));
        }
    }
    panic!("session and fake did not settle")
}

#[test]
fn core_and_fake_reconcile_buffered_handoff_and_rebuild_after_crash() {
    let mut session = Session::new(SessionConfig::default());
    let mut fake = FakePlaybackEngine::new(FakeScript::default());
    send(
        &mut session,
        &mut fake,
        Input::Account(AccountEvent::Reauthorized {
            result: AccountMatch::Confirmed,
        }),
    );
    send(
        &mut session,
        &mut fake,
        Input::Command(Command::PlayNow {
            track: slot(1, "A").track,
            origin: Origin::Pick,
        }),
    );
    send(
        &mut session,
        &mut fake,
        Input::Command(Command::PlayNext {
            track: slot(2, "B").track,
        }),
    );
    pump(&mut session, &mut fake);
    fake.advance(5000);
    pump(&mut session, &mut fake);
    let buffered = fake.state().buffered_next.unwrap();
    send(
        &mut session,
        &mut fake,
        Input::Command(Command::PlayNext {
            track: slot(3, "C").track,
        }),
    );
    send(
        &mut session,
        &mut fake,
        Input::Command(Command::Remove { entry: buffered }),
    );
    fake.advance(5000);
    let effects = pump(&mut session, &mut fake);
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::Notice(notice) if
                notice.kind.text() == "Now playing B. The queue was updated to match."
            ))
    );
    let QueueSnapshot::Open {
        current: Some(current),
        picks,
        ..
    } = session.snapshot()
    else {
        panic!("expected open session with a current song");
    };
    assert_eq!(current.entry.id, buffered);
    assert_eq!(picks[0].entry.track.title.as_str(), "C");
    fake.advance(1000);
    pump(&mut session, &mut fake);
    fake.crash();
    pump(&mut session, &mut fake);
    assert_eq!(fake.state().current, Some(buffered));
    assert_eq!(fake.state().position_ms, 1000);
    assert!(!fake.state().playing);
}

#[test]
fn repeat_one_reloads_the_same_occurrence_even_when_fake_buffered_the_next_pick() {
    let mut session = Session::new(SessionConfig::default());
    let mut fake = FakePlaybackEngine::new(FakeScript::default());
    send(
        &mut session,
        &mut fake,
        Input::Account(AccountEvent::Reauthorized {
            result: AccountMatch::Confirmed,
        }),
    );
    send(
        &mut session,
        &mut fake,
        Input::Command(Command::PlayNow {
            track: slot(1, "A").track,
            origin: Origin::Pick,
        }),
    );
    send(
        &mut session,
        &mut fake,
        Input::Command(Command::PlayNext {
            track: slot(2, "B").track,
        }),
    );
    send(
        &mut session,
        &mut fake,
        Input::Command(Command::SetRepeat {
            mode: banana_core::queue::RepeatMode::One,
        }),
    );
    pump(&mut session, &mut fake);
    fake.advance(10_000);
    pump(&mut session, &mut fake);
    assert_eq!(fake.state().current, Some(id(1)));
    assert_eq!(fake.state().position_ms, 0);
    assert_eq!(fake.state().seeks_applied, 1);
    assert!(matches!(session.snapshot(), QueueSnapshot::Open {
        picks, has_history: false, playing: true, ..
    } if picks.len() == 1 && picks[0].entry.id == id(2)));
}
