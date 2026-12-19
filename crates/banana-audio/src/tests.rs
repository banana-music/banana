use super::*;
use banana_core::ids::{CatalogId, EntryId, TrackIdentity};
use banana_core::player::{PlayerWindow, UnavailableReason, WindowRev, WindowSlot};
use banana_core::track::{PlainText, TrackMeta};
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicUsize;
use std::time::Instant;

const RATE: u32 = 48_000;
static TEMP_ID: AtomicUsize = AtomicUsize::new(0);

struct Fixtures(PathBuf);

impl Fixtures {
    fn new() -> Self {
        let base = std::env::temp_dir();
        loop {
            let n = TEMP_ID.fetch_add(1, Ordering::Relaxed);
            let path = base.join(format!("banana-audio-{}-{n}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(err) => panic!("cannot create audio test folder: {err}"),
            }
        }
    }

    fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }
}

impl Drop for Fixtures {
    fn drop(&mut self) {
        // Worker shutdown is asynchronous. A decoder may still be closing a file.
        for _ in 0..50 {
            if fs::remove_dir_all(&self.0).is_ok() {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
    }
}

struct Paths(HashMap<LocalId, PathBuf>);

impl PathResolver for Paths {
    fn resolve(&self, id: &LocalId) -> Option<PathBuf> {
        self.0.get(id).cloned()
    }
}

fn id(entry: u64) -> LocalId {
    LocalId::from_bytes(u128::from(entry).to_be_bytes())
}

fn resolver(entries: impl IntoIterator<Item = (u64, PathBuf)>) -> Arc<Paths> {
    Arc::new(Paths(
        entries
            .into_iter()
            .map(|(entry, path)| (id(entry), path))
            .collect(),
    ))
}

fn slot(entry: u64) -> WindowSlot {
    WindowSlot {
        entry: EntryId::from_raw(entry),
        track: TrackMeta {
            identity: TrackIdentity::Local(id(entry)),
            library_id: None,
            title: PlainText::sanitize("Generated tone"),
            artist: PlainText::sanitize(""),
            album: None,
            duration_ms: None,
        },
    }
}

fn wav(rate: u32, frames: u32, sample: impl Fn(u32) -> i16) -> Vec<u8> {
    let size = frames * 2;
    let mut bytes = Vec::with_capacity((44 + size) as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + size).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16_u32.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&(rate * 2).to_le_bytes());
    bytes.extend_from_slice(&2_u16.to_le_bytes());
    bytes.extend_from_slice(&16_u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&size.to_le_bytes());
    for frame in 0..frames {
        bytes.extend_from_slice(&sample(frame).to_le_bytes());
    }
    bytes
}

fn wait(mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !check() {
        assert!(Instant::now() < deadline, "timed out waiting for playback");
        thread::sleep(Duration::from_millis(2));
    }
}

struct Harness {
    engine: NativeEngine,
    clock: ManualClock,
    reports: Vec<PlayerReport>,
    elapsed_ms: u64,
}

impl Harness {
    fn new(entries: impl IntoIterator<Item = (u64, PathBuf)>) -> Self {
        let clock = ManualClock::default();
        let engine = NativeEngine::new(
            resolver(entries),
            SinkFactory::Null {
                rate: RATE,
                channels: 1,
                clock: clock.clone(),
            },
        );
        let mut result = Self {
            engine,
            clock,
            reports: Vec::new(),
            elapsed_ms: 0,
        };
        result.until(|reports| reports.contains(&PlayerReport::Ready));
        result
    }

    #[track_caller]
    fn until(&mut self, check: impl Fn(&[PlayerReport]) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            self.reports.extend(self.engine.drain_reports());
            if check(&self.reports) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "playback reports: {:?}",
                self.reports
            );
            thread::sleep(Duration::from_millis(2));
        }
    }

    fn send(&mut self, command: PlayerCommand) {
        self.engine.apply(&command).unwrap();
    }

    fn load(
        &mut self,
        rev: u64,
        current: WindowSlot,
        next: [Option<WindowSlot>; 2],
        playing: bool,
    ) {
        self.send(PlayerCommand::LoadWindow(PlayerWindow {
            rev: WindowRev(rev),
            current: Some(current),
            next,
            playing,
            position_ms: 0,
        }));
    }

    fn primed(&self) {
        wait(|| self.engine.controls.playing.load(Ordering::Acquire));
    }

    fn advance(&mut self, milliseconds: u64) {
        for chunk in (0..milliseconds).step_by(10) {
            let ms = (milliseconds - chunk).min(10);
            self.elapsed_ms += ms;
            self.clock.advance(Duration::from_millis(ms));
            let frames = self.elapsed_ms * u64::from(RATE) / 1000;
            wait(|| self.clock.capture.lock().unwrap().1 >= frames);
        }
        self.reports.extend(self.engine.drain_reports());
    }
}

#[test]
fn probes_all_slots_and_reports_precise_rejection_reasons() {
    use UnavailableReason::{DecodeFailed, FileMissing, UnsupportedFormat};

    let files = Fixtures::new();
    let good = files.write("valid.wav", &wav(RATE, 1024, |_| 1000));
    let invalid = files.write("invalid.wav", b"not a media file");
    let opus = files.write("blocked.opus", &wav(RATE, 1024, |_| 1000));
    // Three valid six-channel AAC headers. The demuxer recognizes them, but
    // Symphonia's AAC decoder only initializes for mono or stereo.
    let mut adts = vec![0xff, 0xf1, 0x51, 0x80, 0x02, 0xff, 0xfc];
    adts.resize(23, 0);
    let undecodable = files.write("six-channels.aac", &adts.repeat(3));

    let mut harness = Harness::new([
        (1, good),
        (2, files.0.join("missing.wav")),
        (4, invalid),
        (5, opus),
        (6, undecodable),
    ]);
    assert_eq!(harness.engine.kind(), EngineKind::Native);
    harness.load(1, slot(1), [Some(slot(2)), Some(slot(3))], false);
    harness.until(|reports| {
        reports.contains(&PlayerReport::Accepted {
            rev: WindowRev(1),
            entry: slot(1).entry,
        }) && [2, 3].into_iter().all(|n| {
            reports.contains(&PlayerReport::Rejected {
                rev: WindowRev(1),
                entry: slot(n).entry,
                reason: FileMissing,
            })
        })
    });
    harness.load(2, slot(4), [Some(slot(5)), Some(slot(6))], false);
    harness.until(|reports| {
        reports
            .iter()
            .filter(|report| {
                matches!(
                    report,
                    PlayerReport::Rejected {
                        rev: WindowRev(2),
                        ..
                    }
                )
            })
            .count()
            == 3
    });
    for (entry, reason) in [
        (4, UnsupportedFormat),
        (5, UnsupportedFormat),
        (6, DecodeFailed),
    ] {
        assert!(
            harness.reports.contains(&PlayerReport::Rejected {
                rev: WindowRev(2),
                entry: slot(entry).entry,
                reason,
            }),
            "{:?}",
            harness.reports
        );
    }
    let mut catalog = slot(7);
    catalog.track.identity = TrackIdentity::Catalog(CatalogId::new("apple").unwrap());
    harness.load(3, catalog, [None, None], false);
    harness.until(|reports| {
        reports.contains(&PlayerReport::Rejected {
            rev: WindowRev(3),
            entry: slot(7).entry,
            reason: UnsupportedFormat,
        })
    });
}

#[test]
fn seek_flushes_audio_pause_holds_and_play_resumes() {
    let files = Fixtures::new();
    let path = files.write(
        "seek.wav",
        &wav(RATE, RATE * 2, |n| if n < RATE / 2 { 8192 } else { 16384 }),
    );
    let mut harness = Harness::new([(1, path)]);
    let entry = slot(1).entry;
    harness.load(1, slot(1), [None, None], true);
    harness.primed();
    harness.advance(300);
    harness.until(|reports| {
        reports.iter().any(|r|
        matches!(r, PlayerReport::Position { entry: e, position_ms: 250..=300 } if *e == entry)
    )
    });

    harness.send(PlayerCommand::Pause);
    harness.until(|reports| {
        reports.iter().any(|r|
        matches!(r, PlayerReport::Paused { entry: e, position_ms: 299..=300 } if *e == entry)
    )
    });
    harness.reports.clear();
    harness.advance(300);
    assert!(
        harness.clock.capture.lock().unwrap().0[14_400..]
            .iter()
            .all(|s| *s == 0.0)
    );
    assert!(
        !harness
            .reports
            .iter()
            .any(|r| matches!(r, PlayerReport::Position { .. }))
    );

    harness.send(PlayerCommand::Seek { position_ms: 500 });
    harness.until(|reports| {
        reports.iter().any(|r|
        matches!(r, PlayerReport::Position { entry: e, position_ms: 480..=520 } if *e == entry)
    )
    });
    harness.send(PlayerCommand::Play);
    harness.primed();
    harness.advance(300);
    assert!(
        harness.clock.capture.lock().unwrap().0[28_800..]
            .iter()
            .all(|s| (*s - 0.5).abs() < 0.001)
    );
    harness.until(|reports| {
        reports.iter().any(|r|
        matches!(r, PlayerReport::Position { entry: e, position_ms: 750..=800 } if *e == entry)
    )
    });

    harness.reports.clear();
    harness.send(PlayerCommand::ResetSession);
    harness.until(|reports| reports.contains(&PlayerReport::Ready));
    harness.advance(40);
    assert!(
        harness.clock.capture.lock().unwrap().0[43_200..]
            .iter()
            .all(|s| *s == 0.0)
    );
}

#[test]
fn gapless_handoff_and_resampler_duration_follow_output_frames() {
    let files = Fixtures::new();
    let first = files.write("first.wav", &wav(44_100, 44_100, |_| 8192));
    let second = files.write("second.wav", &wav(RATE, RATE, |_| 16384));
    let mut harness = Harness::new([(1, first), (2, second)]);
    harness.load(1, slot(1), [Some(slot(2)), None], true);
    harness.primed();
    harness.advance(1_040);
    let start = PlayerReport::Started {
        entry: slot(2).entry,
    };
    harness.until(|reports| reports.contains(&start));
    let end = PlayerReport::Ended {
        entry: slot(1).entry,
    };
    let index = harness.reports.iter().position(|r| *r == start).unwrap();
    assert_eq!(harness.reports[index - 1], end);
    {
        let capture = harness.clock.capture.lock().unwrap();
        let boundary = capture
            .0
            .iter()
            .position(|sample| (*sample - 0.5).abs() < 0.001)
            .unwrap();
        assert!(
            (47_520..=48_480).contains(&boundary),
            "boundary frame {boundary}"
        );
        assert!(
            capture.0[boundary - 32..boundary + 32]
                .iter()
                .all(|s| s.abs() > 0.05)
        );
    }

    // A host revision confirming the handoff must preserve buffered position.
    harness.load(2, slot(2), [None, None], true);
    harness.until(|reports| {
        reports.contains(&PlayerReport::Accepted {
            rev: WindowRev(2),
            entry: slot(2).entry,
        })
    });
    harness.advance(510);
    harness.until(|reports| reports.iter().any(|r|
        matches!(r, PlayerReport::Position { entry, position_ms: 490..=550 } if *entry == slot(2).entry)
    ));
    assert_eq!(harness.reports.iter().filter(|r| **r == start).count(), 1);
}

#[test]
fn decoder_panic_recovers_once_and_second_panic_fails_the_entry() {
    let files = Fixtures::new();
    let path = files.write("panic.wav", &wav(RATE, RATE, |_| 8192));
    let mut harness = Harness::new([(1, path)]);
    harness.load(1, slot(1), [None, None], true);
    harness.primed();
    harness.engine.commands.send(EngineCmd::Panic).unwrap();
    harness.until(|reports| reports.contains(&PlayerReport::EngineRestarted));
    harness.load(2, slot(1), [None, None], true);
    harness.primed();
    harness.engine.commands.send(EngineCmd::Panic).unwrap();
    harness.until(|reports| {
        reports.contains(&PlayerReport::Failed {
            entry: slot(1).entry,
            reason: UnavailableReason::OutputUnavailable,
        })
    });
}

#[test]
fn reports_can_be_drained_while_resolution_is_blocked() {
    struct HeldPath {
        entered: Sender<()>,
        release: std::sync::Mutex<Receiver<()>>,
    }

    impl PathResolver for HeldPath {
        fn resolve(&self, _: &LocalId) -> Option<PathBuf> {
            self.entered.send(()).unwrap();
            let _ = self
                .release
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(2));
            None
        }
    }

    let (entered, in_resolver) = channel();
    let (release, unblock) = channel();
    let mut engine = NativeEngine::new(
        Arc::new(HeldPath {
            entered,
            release: std::sync::Mutex::new(unblock),
        }),
        SinkFactory::Null {
            rate: RATE,
            channels: 2,
            clock: ManualClock::default(),
        },
    );
    engine
        .apply(&PlayerCommand::LoadWindow(PlayerWindow {
            rev: WindowRev(1),
            current: Some(slot(1)),
            next: [None, None],
            playing: false,
            position_ms: 0,
        }))
        .unwrap();
    in_resolver.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(engine.drain_reports(), vec![PlayerReport::Ready]);
    assert!(engine.drain_reports().is_empty());
    engine.apply(&PlayerCommand::ResetSession).unwrap();
    release.send(()).unwrap();
    wait(|| engine.drain_reports().contains(&PlayerReport::Ready));
}

#[test]
fn cubic_volume_ramps_for_ten_milliseconds() {
    let files = Fixtures::new();
    let path = files.write("gain.wav", &wav(RATE, RATE, |_| 16384));
    let mut harness = Harness::new([(1, path)]);
    harness.load(1, slot(1), [None, None], true);
    harness.primed();
    harness.advance(20);
    harness.send(PlayerCommand::SetVolume {
        percent: 50,
        muted: false,
    });
    wait(|| harness.engine.controls.gain.load(Ordering::Acquire) == 0.125_f32.to_bits());
    harness.advance(20);
    let capture = harness.clock.capture.lock().unwrap();
    let ramp = &capture.0[960..1440];
    assert!(ramp[0] > 0.49 && ramp[239] > 0.25 && ramp[239] < 0.31);
    assert!((ramp[479] - 0.0625).abs() < 0.001);
    assert!((capture.0[1919] - 0.0625).abs() < 0.001);
    assert_eq!(worker::volume(100, true), 0.0);
}

#[test]
#[ignore = "requires a default audio output device"]
fn real_device_smoke() {
    let files = Fixtures::new();
    let path = files.write(
        "quiet.wav",
        &wav(RATE, RATE / 3, |n| {
            (1000.0 * (n as f32 * 220.0 * std::f32::consts::TAU / RATE as f32).sin()) as i16
        }),
    );
    run_real_device(&path);
}

fn run_real_device(path: &Path) {
    let mut engine = NativeEngine::new(resolver([(1, path.to_owned())]), SinkFactory::Cpal);
    let entry = slot(1).entry;
    engine
        .apply(&PlayerCommand::LoadWindow(PlayerWindow {
            rev: WindowRev(1),
            current: Some(slot(1)),
            next: [None, None],
            playing: true,
            position_ms: 0,
        }))
        .unwrap();
    let mut reports = Vec::new();
    wait(|| {
        reports.extend(engine.drain_reports());
        assert!(
            !reports.contains(&PlayerReport::Failed {
                entry,
                reason: UnavailableReason::OutputUnavailable,
            }),
            "default CPAL output could not be opened"
        );
        reports.contains(&PlayerReport::Ended { entry })
    });
    assert!(reports.contains(&PlayerReport::Started { entry }));
}

fn shared_fixtures() -> PathBuf {
    let root = std::env::var_os("BANANA_AUDIO_FIXTURES").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../banana-library/tests/fixtures"),
        PathBuf::from,
    );
    assert!(
        root.join("manifest.json").is_file(),
        "Missing audio fixture manifest at {}. Restore the committed fixtures or set BANANA_AUDIO_FIXTURES to a fixture checkout.",
        root.display()
    );
    root
}

#[test]
fn shared_formats_decode() {
    let root = shared_fixtures();
    for name in [
        "tone.flac",
        "untagged.flac",
        "tone.wav",
        "tone_48k_stereo.wav",
        "tone.mp3",
        "tone_aac.m4a",
        "tone_alac.m4a",
        "tone.ogg",
    ] {
        let path = root.join("good").join(name);
        let decoder =
            decode::Decoder::open(&path).unwrap_or_else(|reason| panic!("{name}: {reason:?}"));
        assert_fixture_audio(decoder, name);
    }
    assert!(matches!(
        decode::Decoder::open(&root.join("good/tone.opus")),
        Err(UnavailableReason::UnsupportedFormat)
    ));
}

#[test]
fn hostile_and_art_fixtures_have_expected_decoder_outcomes() {
    let root = shared_fixtures();
    let mut expected = std::collections::BTreeMap::from([
        ("hostile/truncated.flac", false),
        ("hostile/lying_apic.mp3", false),
        ("hostile/garbage.m4a", false),
        ("hostile/png_named.flac", false),
        ("hostile/zero.flac", false),
        ("hostile/long_title.flac", true),
        ("hostile/evil_genre.flac", true),
        ("art/cover64.png", false),
        ("art/cover64.jpg", false),
        ("art/too_wide.png", false),
    ]);

    for dir in ["hostile", "art"] {
        for file in fs::read_dir(root.join(dir)).unwrap() {
            let file = file.unwrap();
            let name = format!("{dir}/{}", file.file_name().to_string_lossy());
            let should_decode = expected
                .remove(name.as_str())
                .unwrap_or_else(|| panic!("Unclassified fixture: {name}"));
            match decode::Decoder::open(&file.path()) {
                Ok(decoder) => {
                    assert_fixture_audio(decoder, &name);
                    assert!(
                        should_decode,
                        "{name}: expected UnsupportedFormat, decoded audio"
                    );
                }
                Err(reason) => {
                    assert!(!should_decode, "{name}: expected audio, got {reason:?}");
                    assert_eq!(reason, UnavailableReason::UnsupportedFormat, "{name}");
                }
            }
        }
    }
    assert!(expected.is_empty(), "Missing fixtures: {expected:?}");
}

fn assert_fixture_audio(mut decoder: decode::Decoder, name: &str) {
    let output = output::Format {
        rate: RATE,
        channels: 2,
    };
    let mut samples = Vec::new();
    let mut frames = 0;
    let mut audible = false;
    for _ in 0..256 {
        let complete = decoder
            .read(output, &mut samples)
            .unwrap_or_else(|reason| panic!("{name}: {reason:?}"));
        assert!(samples.iter().all(|sample| sample.is_finite()), "{name}");
        frames += samples.len() / output.channels;
        assert!(frames <= 52_800, "{name}: exceeded frame budget");
        audible |= samples.iter().any(|sample| sample.abs() > 0.01);
        if complete {
            assert!(
                audible && frames >= 43_200,
                "{name}: {frames} frames, audible={audible}"
            );
            return;
        }
    }
    panic!("{name}: exceeded decode step budget");
}

#[test]
fn unavailable_output_is_reported_for_the_current_entry() {
    let files = Fixtures::new();
    let path = files.write("valid.wav", &wav(RATE, 1024, |_| 1000));
    let mut engine = NativeEngine::new(
        resolver([(1, path)]),
        SinkFactory::Null {
            rate: 0,
            channels: 2,
            clock: ManualClock::default(),
        },
    );
    engine
        .apply(&PlayerCommand::LoadWindow(PlayerWindow {
            rev: WindowRev(1),
            current: Some(slot(1)),
            next: [None, None],
            playing: true,
            position_ms: 0,
        }))
        .unwrap();
    wait(|| {
        engine.drain_reports().contains(&PlayerReport::Failed {
            entry: slot(1).entry,
            reason: UnavailableReason::OutputUnavailable,
        })
    });
    assert!(!engine.controls.playing.load(Ordering::Acquire));
}

#[test]
fn probing_source_rate_keeps_the_first_decoded_samples() {
    let fixture = Fixtures::new();
    let path = fixture.write("match.wav", &wav(44_100, 1024, |frame| frame as i16));
    let format = output::Format {
        rate: 44_100,
        channels: 2,
    };
    let mut probed = decode::Decoder::open(&path).unwrap();
    assert_eq!(probed.probe_rate().unwrap(), Some(44_100));
    assert_eq!(probed.probe_rate().unwrap(), Some(44_100));
    let mut plain = decode::Decoder::open(&path).unwrap();
    let (mut actual, mut expected) = (Vec::new(), Vec::new());
    assert_eq!(
        probed.read(format, &mut actual),
        plain.read(format, &mut expected)
    );
    assert!(!actual.is_empty());
    assert_eq!(actual, expected);
}
