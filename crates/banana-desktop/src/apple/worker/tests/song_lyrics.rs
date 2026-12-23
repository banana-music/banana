use super::*;
use banana_core::lyrics::{LyricsText, LyricsText::Synced};

const TTML: &str = r#"<tt xmlns:itunes="x" itunes:timing="Word"><body><div><p begin="1.5" end="3"><span begin="1.5" end="2">made</span> <span begin="2" end="3">up</span></p></div></body></tt>"#;

fn ask(entry: u64, song: &str) -> WorkerMsg {
    WorkerMsg::Requests(vec![AppleRequest::Lyrics {
        entry: EntryId::from_raw(entry),
        song: CatalogId::new(song).expect("an id"),
    }])
}

fn answers(out: &[WorkerOut]) -> Vec<(u64, Option<LyricsText>)> {
    events(out)
        .into_iter()
        .filter_map(|event| match event {
            AppleEvent::Lyrics { entry, lyrics } => Some((entry.get(), lyrics.clone())),
            _ => None,
        })
        .collect()
}

fn sent(rig: &Rig) -> Vec<String> {
    rig.link.0.lock().unwrap().lyrics_sent.clone()
}

/// Asks for one song and returns its answer.
fn lyrics(rig: &mut Rig, entry: u64, song: &str) -> (Option<LyricsText>, Vec<WorkerOut>) {
    let mut out = rig.send(ask(entry, song));
    if answers(&out).is_empty() {
        out.extend(rig.until(|seen| !answers(seen).is_empty()));
    }
    let answers = answers(&out);
    assert_eq!(answers.len(), 1, "one answer for one question");
    assert_eq!(answers[0].0, entry);
    (answers[0].1.clone(), out)
}

fn script(rig: &Rig, replies: impl IntoIterator<Item = Result<Value, u16>>) {
    rig.link.0.lock().unwrap().lyrics_replies.extend(replies);
}

#[test]
fn a_song_is_asked_about_once_and_its_words_keep_their_times() {
    let mut rig = signed_in_rig(&[]);
    script(&rig, [Ok(json!({"ttml": TTML})), Ok(json!({"ttml": null}))]);
    let (Some(Synced(lines)), _) = lyrics(&mut rig, 7, "901") else {
        panic!("expected timed lines");
    };
    assert_eq!((lines[0].at_ms, lines[0].words.len()), (1_500, 2));
    assert_eq!(lyrics(&mut rig, 8, "902").0, None);
    // Both answers are kept, also the one that says there are none.
    assert!(lyrics(&mut rig, 9, "901").0.is_some());
    assert_eq!(lyrics(&mut rig, 10, "902").0, None);
    assert_eq!(
        sent(&rig),
        [
            format!("{FAKE_STOREFRONT}/901"),
            format!("{FAKE_STOREFRONT}/902")
        ]
    );
}

#[test]
fn a_refusal_is_quiet_and_stops_the_questions_for_a_while() {
    for status in [401, 403, 429] {
        let mut rig = signed_in_rig(&[]);
        script(&rig, [Err(status)]);
        let (none, out) = lyrics(&mut rig, 1, "901");
        assert_eq!(none, None);
        // The log names neither the song nor the answer.
        assert!(
            logs(&out)
                .iter()
                .any(|line| line.starts_with("apple lyrics failed"))
        );
        assert!(!logs(&out).iter().any(|line| line.contains("901")));
        assert_eq!(lyrics(&mut rig, 2, "902").0, None);
        assert_eq!(sent(&rig).len(), 1, "{status}");
    }
    // A failure in passing is not remembered: the next question goes out.
    let mut rig = signed_in_rig(&[]);
    script(&rig, [Err(500), Ok(json!({"ttml": TTML}))]);
    assert_eq!(lyrics(&mut rig, 1, "901").0, None);
    assert!(lyrics(&mut rig, 2, "901").0.is_some());
}

#[test]
fn an_answer_that_makes_no_sense_is_a_song_without_lyrics() {
    for data in [
        json!({}),
        json!({"ttml": 7}),
        json!({"ttml": "<p"}),
        json!([]),
        json!(null),
    ] {
        let mut rig = signed_in_rig(&[]);
        script(&rig, [Ok(data)]);
        assert_eq!(lyrics(&mut rig, 1, "901").0, None);
    }
}

#[test]
fn nothing_is_sent_without_a_sign_in_and_a_sign_out_answers_what_waits() {
    let mut rig = new_rig(&[]);
    assert_eq!(lyrics(&mut rig, 1, "901").0, None);
    assert!(sent(&rig).is_empty());

    let mut rig = signed_in_rig(&[]);
    rig.link.0.lock().unwrap().lyrics_silent = true;
    rig.send(ask(2, "901"));
    let link = rig.link.clone();
    rig.until(|_| !link.0.lock().unwrap().lyrics_sent.is_empty());
    rig.send(auth(AuthState::SignedOut));
    let out = rig.until(|seen| !answers(seen).is_empty());
    assert_eq!(answers(&out), [(2, None)]);
}

#[test]
fn a_question_taken_back_while_it_waits_is_never_sent() {
    let mut rig = signed_in_rig(&[]);
    script(&rig, [Ok(json!({"ttml": TTML}))]);
    let storefront = rig.worker.storefront.take();
    rig.send(ask(1, "901"));
    let mut out = Vec::new();
    rig.worker.poll(&mut out);
    assert!(sent(&rig).is_empty(), "it waits for the storefront");
    rig.send(WorkerMsg::Requests(vec![AppleRequest::CancelLyrics]));
    rig.worker.storefront = storefront;
    rig.worker.poll(&mut out);
    assert!(sent(&rig).is_empty() && answers(&out).is_empty());
    // The next question goes out as usual.
    assert!(lyrics(&mut rig, 2, "902").0.is_some());
}

#[test]
fn a_newer_song_takes_the_place_of_the_one_before() {
    let mut rig = signed_in_rig(&[]);
    rig.link.0.lock().unwrap().lyrics_silent = true;
    rig.send(ask(1, "901"));
    rig.link.0.lock().unwrap().lyrics_silent = false;
    script(&rig, [Ok(json!({"ttml": TTML}))]);
    assert!(lyrics(&mut rig, 2, "902").0.is_some());
}
