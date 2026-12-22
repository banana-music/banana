use super::*;

#[test]
fn upcoming_apple_items_are_confirmed_by_lookup_once() {
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    let out = engine.player(
        ms(0),
        window(
            3,
            None,
            [Some(slot(5, "n5")), Some(slot(6, "n6"))],
            false,
            0,
        ),
        &mut helper,
    );
    assert_eq!(
        out,
        [EngineOut::Lookup {
            rev: WindowRev(3),
            items: vec![(entry(5), "n5".into()), (entry(6), "n6".into())],
        }]
    );
    let again = engine.player(
        ms(10),
        window(
            4,
            None,
            [Some(slot(5, "n5")), Some(slot(6, "n6"))],
            false,
            0,
        ),
        &mut helper,
    );
    assert!(again.is_empty(), "no second lookup");
    assert_eq!(
        reports(&engine.confirmed(WindowRev(3), entry(5), CatalogAnswer::Playable)),
        [PlayerReport::Accepted {
            rev: WindowRev(3),
            entry: entry(5)
        }]
    );
    assert_eq!(
        reports(&engine.confirmed(WindowRev(3), entry(6), CatalogAnswer::Missing)),
        [PlayerReport::Rejected {
            rev: WindowRev(3),
            entry: entry(6),
            reason: UnavailableReason::NotInStorefront
        }]
    );
    assert!(
        engine
            .confirmed(WindowRev(3), entry(9), CatalogAnswer::Playable)
            .is_empty(),
        "not upcoming"
    );
    assert!(
        helper.take().is_empty(),
        "a lookup never touches the player"
    );
}

/// Sol finding 3: a lookup that failed is asked again later, a bounded number of times, and a newer window does not
/// skip the wait or forget the item.
#[test]
fn a_failed_lookup_is_retried_with_backoff_a_few_times() {
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    let upcoming = |rev| window(rev, None, [Some(slot(5, "n5")), None], false, 0);
    let lookup = |rev| {
        vec![EngineOut::Lookup {
            rev: WindowRev(rev),
            items: vec![(entry(5), "n5".into())],
        }]
    };
    assert_eq!(engine.player(ms(0), upcoming(1), &mut helper), lookup(1));
    // Still pending: a newer window does not ask twice.
    assert!(engine.player(ms(100), upcoming(2), &mut helper).is_empty());
    engine.lookup_failed(ms(1_000), &[entry(5)]);
    assert!(
        engine.tick(ms(2_900), &mut helper).is_empty(),
        "not before the backoff"
    );
    assert!(
        engine
            .player(ms(2_950), upcoming(3), &mut helper)
            .is_empty()
    );
    assert_eq!(engine.tick(ms(3_000), &mut helper), lookup(3));
    engine.lookup_failed(ms(3_500), &[entry(5)]);
    assert!(
        engine.tick(ms(7_400), &mut helper).is_empty(),
        "the backoff doubles"
    );
    assert_eq!(engine.tick(ms(7_500), &mut helper), lookup(3));
    // The third failure is the last: nothing more is asked.
    engine.lookup_failed(ms(8_000), &[entry(5)]);
    assert!(engine.tick(ms(60_000), &mut helper).is_empty());
    assert!(
        engine
            .player(ms(60_000), upcoming(4), &mut helper)
            .is_empty()
    );
    // A retry that is answered confirms the item as usual.
    let mut engine = AppleEngine::default();
    engine.player(ms(0), upcoming(1), &mut helper);
    engine.lookup_failed(ms(0), &[entry(5)]);
    assert_eq!(engine.tick(ms(2_000), &mut helper), lookup(1));
    assert_eq!(
        reports(&engine.confirmed(WindowRev(1), entry(5), CatalogAnswer::Playable)),
        [PlayerReport::Accepted {
            rev: WindowRev(1),
            entry: entry(5)
        }]
    );
    assert!(engine.tick(ms(60_000), &mut helper).is_empty());
}

#[test]
fn leaving_the_apple_item_pauses_it_and_stops_the_target() {
    let (mut engine, mut helper) = playing(0);
    engine.player(
        ms(5_000),
        window(2, None, [None, None], true, 0),
        &mut helper,
    );
    assert_eq!(helper.take(), ["pause", "target a1 0 stopped"]);
    let (mut engine, mut helper) = playing(0);
    engine.player(ms(5_000), PlayerCommand::ResetSession, &mut helper);
    assert_eq!(helper.take(), ["pause", "target a1 0 stopped"]);
    engine.player(ms(6_000), PlayerCommand::Play, &mut helper);
    assert!(helper.take().is_empty(), "nothing to play");
}

/// A try that met a restarting helper never reached Apple: it is asked again, however long the restart takes.
#[test]
fn a_lookup_that_met_a_restart_does_not_use_up_its_tries() {
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    let upcoming = window(1, None, [Some(slot(5, "n5")), None], false, 0);
    engine.player(ms(0), upcoming, &mut helper);
    engine.notice(ms(100), Notice::Status(Status::Recovering), &mut helper);
    let asked = |out: &[EngineOut]| out.iter().any(|o| matches!(o, EngineOut::Lookup { .. }));
    for n in 0..6 {
        engine.lookup_failed(ms(1_000 + n * 2_000), &[entry(5)]);
        assert!(
            asked(&engine.tick(ms(3_000 + n * 2_000), &mut helper)),
            "try {n}"
        );
    }
}

/// Only a song the storefront does not have is about the region. An answer Banana cannot read decides nothing.
#[test]
fn a_lookup_names_the_region_only_for_a_missing_song() {
    for (answer, reason) in [
        (
            CatalogAnswer::Missing,
            Some(UnavailableReason::NotInStorefront),
        ),
        (CatalogAnswer::NotPlayable, Some(UnavailableReason::Unknown)),
        (CatalogAnswer::Unclear, None),
    ] {
        let mut engine = AppleEngine::default();
        let mut helper = FakeHelper::default();
        let upcoming = |rev| window(rev, None, [Some(slot(5, "n5")), None], false, 0);
        engine.player(ms(0), upcoming(1), &mut helper);
        let out = engine.confirmed(WindowRev(1), entry(5), answer);
        let expected: Vec<_> = reason
            .map(|reason| PlayerReport::Rejected {
                rev: WindowRev(1),
                entry: entry(5),
                reason,
            })
            .into_iter()
            .collect();
        assert_eq!(reports(&out), expected, "{answer:?}");
        assert!(out.iter().any(|o| matches!(o, EngineOut::Log(_))));
        assert!(
            engine
                .player(ms(60_000), upcoming(2), &mut helper)
                .is_empty(),
            "{answer:?}: not asked again"
        );
    }
}
