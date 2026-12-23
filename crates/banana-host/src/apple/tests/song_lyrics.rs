//! Apple Music's own lyrics: only for its songs, only after LRCLIB has none, and only with a sign-in.

use super::*;
use banana_core::lyrics::{LyricLine, Lyrics, LyricsSource, LyricsText};
use banana_ipc::{LyricsOnline, SettingKey};

fn switch(router: &mut Router, key: SettingKey, value: bool) -> Vec<Outbound> {
    router.relay(Inbound::SetSetting { key, value })
}

/// Two Apple songs in the queue, the first one playing, with online lyrics on.
fn playing() -> (Router, EntryId) {
    let (mut router, _) = router();
    switch(&mut router, SettingKey::OnlineLyrics, true);
    let songs = [apple("1", "Paper Boats"), apple("2", "Second Boat")];
    found(&mut router, &songs);
    let [first, second] = songs;
    play_now(&mut router, first);
    command(&mut router, Command::AddToEnd { track: second });
    router.tick(0);
    let entry = current(&router);
    router.take_apple_requests();
    (router, entry)
}

fn current(router: &Router) -> EntryId {
    match router.snapshot() {
        QueueSnapshot::Open {
            current: Some(view),
            ..
        } => view.entry.id,
        other => panic!("nothing current: {other:?}"),
    }
}

fn asked(router: &mut Router) -> Vec<(EntryId, String)> {
    router
        .take_apple_requests()
        .into_iter()
        .filter_map(|request| match request {
            AppleRequest::Lyrics { entry, song } => Some((entry, song.as_str().to_owned())),
            _ => None,
        })
        .collect()
}

fn made_up() -> LyricsText {
    LyricsText::Synced(vec![LyricLine {
        at_ms: 1_000,
        text: "a made up line".into(),
        words: Vec::new(),
    }])
}

fn shown(messages: &[Outbound]) -> Option<(Option<LyricsSource>, Option<LyricsOnline>)> {
    messages.iter().find_map(|message| match message {
        Outbound::Lyrics { lyrics, online, .. } => {
            Some((lyrics.as_ref().map(|lyrics| lyrics.source), *online))
        }
        _ => None,
    })
}

#[test]
fn apple_is_asked_only_after_lrclib_has_none() {
    let (mut router, first) = playing();
    router.relay(Inbound::RequestLyrics { entry: first });
    let lookup = router.take_online_lyrics_request().expect("a lookup");
    assert_eq!(lookup.entry, first);
    assert!(asked(&mut router).is_empty());
    // Nothing is said yet, and asking again hears that Banana is still looking.
    assert!(router.finish_online_lyrics(first, Ok(None)).is_empty());
    assert_eq!(asked(&mut router), [(first, "1".to_owned())]);
    let still = router.relay(Inbound::RequestLyrics { entry: first });
    assert_eq!(shown(&still), Some((None, Some(LyricsOnline::Searching))));
    // The next song waits for this answer.
    router.tick(100);
    assert!(router.take_online_lyrics_request().is_none());
    let answer = router.apple_event(AppleEvent::Lyrics {
        entry: first,
        lyrics: Some(made_up()),
    });
    assert_eq!(shown(&answer), Some((Some(LyricsSource::AppleMusic), None)));

    let next = router.take_online_lyrics_request().expect("the next song");
    assert!(router.finish_online_lyrics(next.entry, Ok(None)).is_empty());
    assert_eq!(asked(&mut router), [(next.entry, "2".to_owned())]);
    router.apple_event(AppleEvent::Lyrics {
        entry: next.entry,
        lyrics: None,
    });
    command(&mut router, Command::Next);
    let none = router.relay(Inbound::RequestLyrics { entry: next.entry });
    assert_eq!(shown(&none), Some((None, None)));
}

#[test]
fn apple_is_not_asked_when_lrclib_answers_fails_or_nobody_is_signed_in() {
    let from_lrclib = Lyrics {
        source: LyricsSource::Lrclib,
        text: made_up(),
    };
    for outcome in [Ok(Some(from_lrclib)), Err(())] {
        let (mut router, first) = playing();
        router.take_online_lyrics_request().expect("a lookup");
        router.finish_online_lyrics(first, outcome);
        assert!(asked(&mut router).is_empty());
    }
    let (mut router, first) = playing();
    router.take_online_lyrics_request().expect("a lookup");
    router.apple_event(AppleEvent::Status {
        state: AppleState::SignedOut,
        reason: None,
    });
    router.finish_online_lyrics(first, Ok(None));
    assert!(asked(&mut router).is_empty());
}

#[test]
fn another_providers_song_is_never_asked_about() {
    let (mut router, _) = router();
    switch(&mut router, SettingKey::OnlineLyrics, true);
    play_now(&mut router, local(1));
    router.tick(0);
    let read = router.take_lyrics_request().expect("a read");
    let names = banana_core::lyrics::SongNames {
        title: "Paper Boats".into(),
        artist: "The Test Kettles".into(),
        album: None,
    };
    router.finish_lyrics(read.entry, None, Some(names));
    router.take_online_lyrics_request().expect("a lookup");
    router.finish_online_lyrics(read.entry, Ok(None));
    assert!(asked(&mut router).is_empty());
}

#[test]
fn turning_the_switch_off_forgets_apples_lyrics_and_ends_the_search() {
    let (mut router, first) = playing();
    router.relay(Inbound::RequestLyrics { entry: first });
    router.take_online_lyrics_request().expect("a lookup");
    router.finish_online_lyrics(first, Ok(None));
    let told = switch(&mut router, SettingKey::OnlineLyrics, false);
    assert_eq!(shown(&told), Some((None, None)));
    // The late answer changes nothing.
    let late = router.apple_event(AppleEvent::Lyrics {
        entry: first,
        lyrics: Some(made_up()),
    });
    assert!(late.is_empty());

    let (mut router, first) = playing();
    router.take_online_lyrics_request().expect("a lookup");
    router.finish_online_lyrics(first, Ok(None));
    router.apple_event(AppleEvent::Lyrics {
        entry: first,
        lyrics: Some(made_up()),
    });
    switch(&mut router, SettingKey::OnlineLyrics, false);
    let answer = router.relay(Inbound::RequestLyrics { entry: first });
    assert_eq!(shown(&answer), Some((None, None)));
}

#[test]
fn a_question_nobody_waits_for_is_taken_back() {
    let taken_back = |router: &mut Router| {
        let requests = router.take_apple_requests();
        assert!(
            !requests
                .iter()
                .any(|request| matches!(request, AppleRequest::Lyrics { .. }))
        );
        requests
            .iter()
            .filter(|request| matches!(request, AppleRequest::CancelLyrics))
            .count()
    };
    // The worker may have the question already, or not yet.
    for handed_over in [true, false] {
        for skip in [true, false] {
            let (mut router, first) = playing();
            router.take_online_lyrics_request().expect("a lookup");
            router.finish_online_lyrics(first, Ok(None));
            if handed_over {
                assert_eq!(asked(&mut router).len(), 1);
                assert_eq!(taken_back(&mut router), 0, "still waited for");
            }
            if skip {
                command(&mut router, Command::Next);
            } else {
                switch(&mut router, SettingKey::OnlineLyrics, false);
            }
            assert_eq!(taken_back(&mut router), 1, "{handed_over} {skip}");
            assert_eq!(taken_back(&mut router), 0, "once");
        }
    }
    // An answer ends the question, so there is nothing to take back.
    let (mut router, first) = playing();
    router.take_online_lyrics_request().expect("a lookup");
    router.finish_online_lyrics(first, Ok(None));
    assert_eq!(asked(&mut router).len(), 1);
    router.apple_event(AppleEvent::Lyrics {
        entry: first,
        lyrics: None,
    });
    switch(&mut router, SettingKey::OnlineLyrics, false);
    assert_eq!(taken_back(&mut router), 0);
}

#[test]
fn apples_lyrics_never_reach_the_discord_card() {
    let (mut router, first) = playing();
    router.enable_discord();
    switch(&mut router, SettingKey::Discord, true);
    router.relay(Inbound::SetDiscordCard(banana_ipc::DiscordCardChange {
        live_lyrics: Some(true),
        ..Default::default()
    }));
    assert!(router.card_wants_lyrics());
    router.take_online_lyrics_request().expect("a lookup");
    router.finish_online_lyrics(first, Ok(None));
    router.apple_event(AppleEvent::Lyrics {
        entry: first,
        lyrics: Some(made_up()),
    });
    assert_eq!(router.card_lyrics(), None);
}
