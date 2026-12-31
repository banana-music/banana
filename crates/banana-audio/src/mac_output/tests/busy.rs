//! An output that another app holds for itself. macOS opens a stream on it and says nothing, so Banana asks who holds it.
//! Nothing here opens an output of the Mac the tests run on.

use super::*;
use crate::output::{LiveStream, Render, default_output_busy, open_free};
use crate::tests::{Fixtures, RATE, resolver, slot, wait, wav};
use crate::{NativeEngine, SinkFactory};
use banana_core::player::{
    PlayerCommand, PlayerReport, PlayerWindow, UnavailableReason, WindowRev,
};
use banana_playback::PlaybackEngine;
use std::sync::mpsc::{Receiver, channel};

const SPEAKERS: u32 = DEVICE + 1;

/// [`NAME`], which the listener chose, and the speakers, which are the system default. Both are free.
fn two_outputs(scratch: &Scratch) -> (Arc<Fake>, Controls) {
    let fake = Fake::new(scratch);
    let speakers = FakeDevice {
        name: "coreaudio:Speakers".into(),
        format: physical(48_000, 32, 24, false),
        holder: NOBODY,
        offers: Vec::new(),
        refuses: Vec::new(),
        snatched: false,
        silent: 0,
        silent_once_taken: 0,
    };
    let mut state = fake.state.lock().unwrap();
    state.devices.insert(SPEAKERS, speakers);
    state.default = SPEAKERS;
    drop(state);
    let mut controls = Controls::default();
    controls.mac.hal = fake.clone();
    (fake, controls)
}

fn hold(fake: &Fake, device: u32, holder: i32) {
    let mut state = fake.state.lock().unwrap();
    state.devices.get_mut(&device).unwrap().holder = holder;
}

/// Which outputs are opened for the chosen device, and whether the song then plays on the system default instead.
fn opened(controls: &Controls, allow_fallback: bool) -> (Vec<Option<String>>, Option<bool>) {
    let mut asked = Vec::new();
    let stream = open_free(Some(NAME), allow_fallback, controls, |id| {
        asked.push(id.map(str::to_owned));
        let (stream, pipe, _) = LiveStream::fake(RATE, &Arc::new(Controls::default()));
        Some((stream, pipe))
    });
    (asked, stream.map(|(stream, _)| stream.fallback))
}

#[test]
fn a_chosen_output_that_another_app_holds_does_not_open_and_the_default_plays() {
    let scratch = Scratch::new();
    let (fake, controls) = two_outputs(&scratch);
    let chosen = vec![Some(NAME.to_owned())];
    assert_eq!(opened(&controls, true), (chosen, Some(false)));

    hold(&fake, DEVICE, ANOTHER_APP);
    assert_eq!(opened(&controls, true), (vec![None], Some(true)));
    // A switch while a song plays has no fallback: the song stays where it is.
    assert_eq!(opened(&controls, false), (vec![], None));
    assert!(!default_output_busy(&controls), "the default is free");
    assert!(fake.done().is_empty(), "nothing is taken or changed");
}

#[test]
fn no_output_opens_when_another_app_holds_the_default_too() {
    let scratch = Scratch::new();
    let (fake, controls) = two_outputs(&scratch);
    hold(&fake, DEVICE, ANOTHER_APP);
    hold(&fake, SPEAKERS, ANOTHER_APP);
    assert_eq!(opened(&controls, true), (vec![], None));
    assert!(default_output_busy(&controls));
}

#[test]
fn an_output_whose_holder_macos_does_not_name_opens_as_before() {
    let scratch = Scratch::new();
    let (fake, controls) = two_outputs(&scratch);
    for device in fake.state.lock().unwrap().devices.values_mut() {
        device.holder = ANOTHER_APP;
        device.silent = usize::MAX;
    }
    let chosen = vec![Some(NAME.to_owned())];
    assert_eq!(opened(&controls, true), (chosen, Some(false)));
    assert!(!default_output_busy(&controls));
}

#[test]
fn an_output_that_banana_holds_itself_is_not_another_apps() {
    let scratch = Scratch::new();
    let (fake, controls) = two_outputs(&scratch);
    hold(&fake, DEVICE, own());
    hold(&fake, SPEAKERS, own());
    let chosen = vec![Some(NAME.to_owned())];
    assert_eq!(opened(&controls, true), (chosen, Some(false)));
    assert!(!default_output_busy(&controls));
}

#[test]
fn a_stream_notices_an_app_that_takes_its_output_later() {
    let scratch = Scratch::new();
    let (fake, controls) = two_outputs(&scratch);
    for (id, device) in [(Some(NAME), DEVICE), (None, SPEAKERS)] {
        let watch = Watch::new(&controls, id).unwrap();
        let after = |wait: Duration| {
            watch.asked.set(Instant::now() - wait);
            watch.taken()
        };
        assert!(!after(ASK_HOLDER));
        for (holder, silent) in [(own(), 0), (ANOTHER_APP, usize::MAX)] {
            hold(&fake, device, holder);
            let mut state = fake.state.lock().unwrap();
            state.devices.get_mut(&device).unwrap().silent = silent;
            drop(state);
            assert!(!after(ASK_HOLDER) && !after(ASK_HOLDER), "{holder}");
        }
        let mut state = fake.state.lock().unwrap();
        state.devices.get_mut(&device).unwrap().silent = 0;
        drop(state);
        assert!(!watch.taken(), "it asks once a second");
        assert!(!after(ASK_HOLDER), "one answer can be of the moment before");
        assert!(!watch.taken(), "it asks again a little later");
        assert!(after(ASK_TAKER));
        hold(&fake, device, NOBODY);
        assert!(!after(ASK_TAKER));
    }

    // macOS makes another device the default when an app takes this one, and the stream goes along.
    let watch = Watch::new(&controls, None).unwrap();
    hold(&fake, SPEAKERS, ANOTHER_APP);
    watch.asked.set(Instant::now() - ASK_HOLDER);
    assert!(!watch.taken());
    fake.state.lock().unwrap().default = DEVICE;
    watch.asked.set(Instant::now() - ASK_TAKER);
    assert!(!watch.taken());

    assert!(Watch::new(&controls, Some("coreaudio:Gone")).is_none());
}

/// Paused for a while, the device is stopped and may be anyone's. The stream asks again when it plays.
#[test]
fn a_resting_stream_does_not_mind_who_holds_its_output() {
    let scratch = Scratch::new();
    let (fake, controls) = two_outputs(&scratch);
    let (mut stream, _pipe) = open_free(Some(NAME), true, &controls, |_| {
        let (stream, pipe, _) = LiveStream::fake(RATE, &Arc::new(Controls::default()));
        Some((stream.opened(true), pipe))
    })
    .unwrap();
    hold(&fake, DEVICE, ANOTHER_APP);
    let a_second_later = |stream: &LiveStream| {
        let watch = stream.watch.as_ref().unwrap();
        watch.asked.set(Instant::now() - ASK_HOLDER);
        stream.failed()
    };
    assert!(!a_second_later(&stream) && !a_second_later(&stream));
    stream.rest(false);
    assert!(!a_second_later(&stream) && a_second_later(&stream));
}

fn window(rev: u64) -> PlayerCommand {
    PlayerCommand::LoadWindow(PlayerWindow {
        rev: WindowRev(rev),
        current: Some(slot(1)),
        next: [None, None],
        playing: true,
        position_ms: 0,
    })
}

/// Plays a song of `seconds` with [`NAME`] chosen, and tells which output is opened, each time one is.
fn play(
    files: &Fixtures,
    controls: Controls,
    seconds: u32,
) -> (NativeEngine, Receiver<(Option<String>, Render)>) {
    let song = files.write("held.wav", &wav(RATE, RATE * seconds, |_| 1000));
    let mut engine = NativeEngine::start(resolver([(1, song)]), SinkFactory::Cpal, controls);
    let (send, opened) = channel();
    {
        let mut settings = engine.output_settings.as_ref().unwrap().lock().unwrap();
        settings.preferred = Some(NAME.into());
        settings.test_output = Some(Arc::new(move |request, controls| {
            let (stream, pipe, render) = LiveStream::fake(request.source_rate, controls);
            send.send((request.device.clone(), render)).unwrap();
            Some((stream, pipe))
        }));
    }
    engine.apply(&window(1)).unwrap();
    (engine, opened)
}

fn falls_back(engine: &NativeEngine) -> bool {
    let path = engine.native_output().unwrap().path;
    path.is_some_and(|path| path.used_system_fallback)
}

/// The whole way of a song: the chosen output is held, then the default too, and at last both are free again.
#[test]
fn a_song_moves_to_the_default_and_then_says_that_another_app_holds_the_output() {
    let scratch = Scratch::new();
    let (fake, controls) = two_outputs(&scratch);
    hold(&fake, DEVICE, ANOTHER_APP);
    let files = Fixtures::new();
    let (mut engine, opened) = play(&files, controls, 3);
    let (device, mut render) = opened.recv_timeout(crate::tests::PATIENCE).unwrap();
    assert_eq!(device, None);
    wait(|| engine.controls.playing.load(Ordering::Acquire));
    render.write(&mut vec![0.0_f32; RATE as usize / 4], Duration::ZERO);
    wait(|| falls_back(&engine));

    hold(&fake, SPEAKERS, ANOTHER_APP);
    let failed = PlayerReport::Failed {
        entry: slot(1).entry,
        reason: UnavailableReason::OutputBusy,
    };
    let mut reports = Vec::new();
    wait(|| {
        reports.extend(engine.drain_reports());
        reports.contains(&failed)
    });
    assert!(opened.try_recv().is_err(), "neither output was opened");

    hold(&fake, DEVICE, NOBODY);
    engine.apply(&window(2)).unwrap();
    let (device, _render) = opened.recv_timeout(crate::tests::PATIENCE).unwrap();
    assert_eq!(device.as_deref(), Some(NAME));
}

/// The stream on the default watches the default. One that watched the chosen output, which stays held, would end about every
/// second, and the output would open again and again.
#[test]
fn a_song_stays_on_the_default_while_another_app_holds_the_chosen_output() {
    let scratch = Scratch::new();
    let (fake, controls) = two_outputs(&scratch);
    hold(&fake, DEVICE, ANOTHER_APP);
    let files = Fixtures::new();
    let (engine, opened) = play(&files, controls, 6);
    let (device, mut render) = opened.recv_timeout(crate::tests::PATIENCE).unwrap();
    assert_eq!(device, None);
    wait(|| engine.controls.playing.load(Ordering::Acquire));

    // Three seconds of the song, as long as they last: enough for two answers in a row, twice over.
    for _ in 0..12 {
        render.write(&mut vec![0.0_f32; RATE as usize / 4], Duration::ZERO);
        std::thread::sleep(Duration::from_millis(250));
        let again = opened.try_recv().map(|(device, _)| device);
        assert!(again.is_err(), "it opened again: {again:?}");
    }
    assert!(falls_back(&engine));
    assert!(engine.controls.playing.load(Ordering::Acquire));
    assert!(fake.done().is_empty(), "nothing is taken or changed");
}
