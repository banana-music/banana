//! Opus files from the demuxer to the samples. The files are described in `tests/fixtures/README.md`.

use super::*;
use crate::decode::Decoder;
use crate::loudness::measure_file;

const SWEEP: &[u8] = include_bytes!("../../tests/fixtures/sweep.opus");
const SURROUND: &[u8] = include_bytes!("../../tests/fixtures/surround.opus");
const FRAMES: usize = 144_000;
/// What the file's encoder put in front of the sound.
const PADDING: usize = 312;

/// The left and right sample the sweep was made from.
fn source(frame: usize) -> [f32; 2] {
    let t = frame as f64 / f64::from(RATE);
    let turn = std::f64::consts::TAU;
    [
        (0.5 * (turn * (200.0 * t + 225.0 * t * t)).sin()) as f32,
        (0.25 * (turn * 500.0 * t).sin()) as f32,
    ]
}

/// Everything the decoder still has, as stereo frames.
fn rest(decoder: &mut Decoder) -> Result<Vec<[f32; 2]>, UnavailableReason> {
    let format = output::Format {
        rate: RATE,
        channels: 2,
    };
    let (mut frames, mut block) = (Vec::new(), Vec::new());
    for _ in 0..100_000 {
        let done = decoder.read(format, &mut block)?;
        frames.extend(block.chunks_exact(2).map(|frame| [frame[0], frame[1]]));
        if done {
            return Ok(frames);
        }
    }
    panic!("the file never ends");
}

/// The mean and the largest distance from the source, whose frame `from` should be the first one.
fn distance(frames: &[[f32; 2]], from: usize) -> (f32, f32) {
    let (mut sum, mut worst) = (0.0_f32, 0.0_f32);
    for (i, frame) in frames.iter().enumerate() {
        let wanted = source(from + i);
        for (got, wanted) in frame.iter().zip(wanted) {
            let off = (got - wanted).abs();
            sum += off * off;
            worst = worst.max(off);
        }
    }
    ((sum / (frames.len().max(1) * 2) as f32).sqrt(), worst)
}

fn pages(file: &[u8]) -> Vec<Vec<u8>> {
    let (mut pages, mut at) = (Vec::new(), 0);
    while at < file.len() {
        let segments = usize::from(file[at + 26]);
        let body: usize = file[at + 27..at + 27 + segments]
            .iter()
            .map(|&n| usize::from(n))
            .sum();
        let end = at + 27 + segments + body;
        pages.push(file[at..end].to_vec());
        at = end;
    }
    pages
}

/// Puts the pages together again, each with a checksum that fits what is in it now.
fn file(pages: &[Vec<u8>]) -> Vec<u8> {
    let mut file = Vec::new();
    for page in pages {
        let mut page = page.clone();
        page[22..26].fill(0);
        let crc = page.iter().fold(0_u32, |crc, &byte| {
            (0..8).fold(crc ^ (u32::from(byte) << 24), |crc, _| {
                (crc << 1) ^ if crc >> 31 == 1 { 0x04c1_1db7 } else { 0 }
            })
        });
        page[22..26].copy_from_slice(&crc.to_le_bytes());
        file.extend_from_slice(&page);
    }
    file
}

/// The sweep with another padding, header gain and tags.
fn sweep(padding: usize, gain: i16, comments: &[&str]) -> Vec<u8> {
    let mut pages = pages(SWEEP);
    pages[0][38..40].copy_from_slice(&(padding as u16).to_le_bytes());
    pages[0][44..46].copy_from_slice(&gain.to_le_bytes());
    let mut tags = b"OpusTags\x04\0\0\0test".to_vec();
    tags.extend_from_slice(&(comments.len() as u32).to_le_bytes());
    for comment in comments {
        tags.extend_from_slice(&(comment.len() as u32).to_le_bytes());
        tags.extend_from_slice(comment.as_bytes());
    }
    assert!(tags.len() < 255);
    pages[1].truncate(26);
    pages[1].extend_from_slice(&[1, tags.len() as u8]);
    pages[1].extend_from_slice(&tags);
    file(&pages)
}

#[test]
fn a_song_has_its_exact_length_and_no_padding_is_heard() {
    let files = Fixtures::new();
    let frames = rest(&mut Decoder::open(&files.write("a.opus", SWEEP)).unwrap()).unwrap();
    assert_eq!(frames.len(), FRAMES);
    let (mean, worst) = distance(&frames, 0);
    assert!(mean < 0.02 && worst < 0.15, "{mean} {worst}");

    // More padding than the first packet holds.
    let path = files.write("long.opus", &sweep(3_840, 0, &[]));
    let frames = rest(&mut Decoder::open(&path).unwrap()).unwrap();
    assert_eq!(frames.len(), FRAMES + PADDING - 3_840);
    let (mean, worst) = distance(&frames, 3_840 - PADDING);
    assert!(mean < 0.02 && worst < 0.15, "{mean} {worst}");
}

#[test]
fn a_seek_lands_on_the_sample_without_a_burst_of_noise() {
    let files = Fixtures::new();
    let path = files.write("a.opus", SWEEP);
    let mut decoder = Decoder::open(&path).unwrap();
    // Forwards, backwards, before anything was decoded, and into the last page.
    for position_ms in [1_337, 500, 0, 1, 2_000, 2_950, 2_999, 20] {
        decoder.seek(position_ms).unwrap();
        let frames = rest(&mut decoder).unwrap();
        let from = position_ms as usize * 48;
        assert_eq!(frames.len(), FRAMES - from, "{position_ms} ms");
        let (mean, worst) = distance(&frames, from);
        assert!(
            mean < 0.03 && worst < 0.15,
            "{position_ms} ms: {mean} {worst}"
        );
    }
}

#[test]
fn the_header_gain_and_the_r128_tags_each_count_once() {
    let files = Fixtures::new();
    let plain = files.write("plain.opus", &sweep(PADDING, 0, &[]));
    // 1541 / 256 is 6.02 dB: half the level.
    let half = files.write(
        "half.opus",
        &sweep(
            PADDING,
            -1_541,
            &["r128_track_gain=-2560", "R128_ALBUM_GAIN=-1280"],
        ),
    );
    let mut decoder = Decoder::open(&half).unwrap();
    let norm = decoder.tags().norm().unwrap();
    assert_eq!(norm.source, LoudnessSource::Tags);
    assert!((norm.track - 0.562_341).abs() < 1e-4, "{}", norm.track);
    assert!((norm.album - 1.0).abs() < 1e-4, "{}", norm.album);
    let frames = rest(&mut decoder).unwrap();
    let doubled: Vec<_> = frames.iter().map(|[l, r]| [l * 2.0, r * 2.0]).collect();
    let (mean, _) = distance(&doubled, 0);
    assert!(mean < 0.02, "{mean}");

    // A song without a loudness tag is measured, with its header gain in it.
    assert_eq!(Decoder::open(&plain).unwrap().tags().norm(), None);
    let lufs = |path: &Path| measure_file(path, &|| false).unwrap().lufs;
    let step = lufs(&plain) - lufs(&half);
    assert!((step - 6.02).abs() < 0.05, "{step}");
}

#[test]
fn surround_and_mixed_files_are_refused_as_unsupported() {
    let files = Fixtures::new();
    let mut two = pages(SWEEP);
    let mut other = two[0].clone();
    other[14] ^= 1;
    two.insert(1, other);
    for (name, bytes) in [("5.1.opus", SURROUND.to_vec()), ("two.opus", file(&two))] {
        assert_eq!(
            Decoder::open(&files.write(name, &bytes)).err(),
            Some(UnavailableReason::UnsupportedFormat),
            "{name}"
        );
    }
}

/// Decodes what there is, also after a seek. Whatever the file holds, this ends, and with samples that are numbers.
fn survives(path: &Path) -> usize {
    let mut heard = 0;
    for position_ms in [0, 700] {
        let Ok(mut decoder) = Decoder::open(path) else {
            return 0;
        };
        if position_ms > 0 && decoder.seek(position_ms).is_err() {
            continue;
        }
        if let Ok(frames) = rest(&mut decoder) {
            assert!(frames.iter().flatten().all(|sample| sample.is_finite()));
            heard = heard.max(frames.len());
        }
    }
    heard
}

#[test]
fn a_cut_off_file_plays_up_to_the_cut_or_fails() {
    let files = Fixtures::new();
    for (length, wanted) in [
        (SWEEP.len() - 1, 143_688),
        (30_000, 95_688),
        (11_114, 47_688),
        (11_113, 0),
        (121, 0),
        (60, 0),
        (0, 0),
    ] {
        let path = files.write("cut.opus", &SWEEP[..length]);
        assert_eq!(survives(&path), wanted, "{length} bytes");
    }
}

#[test]
fn damaged_files_end_cleanly() {
    let files = Fixtures::new();
    let tone = fs::read(shared_fixtures().join("good/tone.opus")).unwrap();
    let whole = pages(&tone);
    let mut seed = 0x2545_f491_u32;
    let mut random = move |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as usize % below
    };
    let mut played = 0;
    for round in 0..150 {
        let mut pages = whole.clone();
        for _ in 0..=random(8) {
            // Half the rounds damage the sound itself, the others any part of the file: headers, times, packet lengths.
            let page = if round % 2 == 0 {
                // The last page holds one packet, the one before it all the others.
                pages.len() - 2
            } else {
                random(pages.len())
            };
            let from = if round % 2 == 0 {
                27 + usize::from(pages[page][26])
            } else {
                5
            };
            let at = from + random(pages[page].len() - from);
            // The number of lengths stays, or the page could not be put together again.
            if at != 26 {
                pages[page][at] = random(256) as u8;
            }
        }
        let heard = survives(&files.write("bad.opus", &file(&pages)));
        assert!(heard < 60 * RATE as usize, "round {round}: {heard} frames");
        played += usize::from(heard > 0);
    }
    assert!(played > 50, "only {played} damaged files made any sound");
    // Without a fitting checksum the reader drops the page.
    let mut broken = SWEEP.to_vec();
    broken[20_000] ^= 0xff;
    assert!(survives(&files.write("sum.opus", &broken)) > 0);
}

#[test]
fn an_opus_song_runs_into_the_next_one_without_a_gap() {
    let files = Fixtures::new();
    let first = files.write("first.opus", SWEEP);
    let second = files.write("second.wav", &wav(RATE, RATE, |_| 16_384));
    let mut harness = Harness::new([(1, first), (2, second)]);
    harness.load(1, slot(1), [Some(slot(2)), None], true);
    harness.primed();
    harness.advance(3_040);
    let start = PlayerReport::Started {
        entry: slot(2).entry,
    };
    harness.until(|reports| reports.contains(&start));
    let capture = harness.clock.capture.lock().unwrap();
    let boundary = capture
        .0
        .iter()
        .position(|sample| (*sample - 0.5).abs() < 0.001)
        .unwrap();
    assert!(
        (FRAMES - 480..=FRAMES + 480).contains(&boundary),
        "boundary frame {boundary}"
    );
    // The mono output gets the mean of both channels, up to the very last frame.
    for back in 1..=960 {
        let [left, right] = source(FRAMES - back);
        let got = capture.0[boundary - back];
        assert!((got - (left + right) / 2.0).abs() < 0.1, "{back}: {got}");
    }
}
