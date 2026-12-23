//! ID3v2.3 chapter tags around the committed test tones, built while the test runs.
//! The scan tests and the decoder tests of `banana-audio` both include this file.

use std::fs;
use std::path::Path;

/// Deep enough that a tag reader which follows every level runs out of a test thread's stack.
const DEEP: usize = 5_000;

fn frame(id: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    out.extend_from_slice(&u32::try_from(data.len()).unwrap().to_be_bytes());
    out.extend_from_slice(&[0, 0]);
    out.extend_from_slice(data);
    out
}

/// `depth` frames of one kind, each inside the one before it. `head` is what comes before the frames inside.
fn nested(id: &[u8; 4], head: &[u8], depth: usize, innermost: &[u8]) -> Vec<u8> {
    let step = 10 + head.len();
    let mut out = Vec::new();
    for level in 0..depth {
        let size = head.len() + (depth - 1 - level) * step + innermost.len();
        out.extend_from_slice(id);
        out.extend_from_slice(&u32::try_from(size).unwrap().to_be_bytes());
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(head);
    }
    out.extend_from_slice(innermost);
    out
}

/// An element name, start and end time, and no byte offsets.
const CHAPTER: &[u8] = &[
    b'c', 0, 0, 0, 0, 0, 0, 0, 3, 232, 255, 255, 255, 255, 255, 255, 255, 255,
];
/// An element name, the "top level, ordered" flags, and one entry.
const CONTENTS: &[u8] = &[b't', 0, 3, 1, b'c', 0];

/// A title followed by `chapters`, as a whole tag.
fn tag(chapters: &[u8]) -> Vec<u8> {
    let mut body = frame(b"TIT2", b"\0Good title");
    body.extend_from_slice(chapters);
    let mut out = b"ID3\x03\0\0".to_vec();
    out.extend([21, 14, 7, 0].map(|shift| ((body.len() >> shift) & 127) as u8));
    out.extend_from_slice(&body);
    out
}

/// One ordinary chapter with a name of its own.
pub fn one_chapter() -> Vec<u8> {
    tag(&nested(b"CHAP", CHAPTER, 1, &frame(b"TIT2", b"\0Intro")))
}

/// Tags whose chapter frames, or tables of contents, sit inside each other.
pub fn nested_tags() -> [(&'static str, Vec<u8>); 2] {
    [
        ("chapters", tag(&nested(b"CHAP", CHAPTER, DEEP, &[]))),
        ("contents", tag(&nested(b"CTOC", CONTENTS, DEEP, &[]))),
    ]
}

/// Writes `tag` into an MP3, a WAV and a FLAC in `folder` and returns the three file names.
/// `tones` is the folder with the committed test tones.
pub fn write_songs(tones: &Path, folder: &Path, name: &str, tag: &[u8]) -> [String; 3] {
    let read = |file: &str| fs::read(tones.join(file)).unwrap();

    let mp3 = read("tone.mp3");
    // The tone's own tag goes, so that ours is the first one.
    let own = match mp3.strip_prefix(b"ID3") {
        Some(rest) => {
            10 + rest[3..7]
                .iter()
                .fold(0, |size, &byte| size << 7 | usize::from(byte))
        }
        None => 0,
    };
    let mp3 = [tag, &mp3[own..]].concat();

    // In a WAV file the tag is a chunk of its own.
    let mut wav = read("tone.wav");
    wav.resize(wav.len().next_multiple_of(2), 0);
    wav.extend_from_slice(b"id3 ");
    wav.extend_from_slice(&u32::try_from(tag.len()).unwrap().to_le_bytes());
    wav.extend_from_slice(tag);
    wav.resize(wav.len().next_multiple_of(2), 0);
    let riff = u32::try_from(wav.len() - 8).unwrap();
    wav[4..8].copy_from_slice(&riff.to_le_bytes());

    let flac = [tag, &read("tone.flac")].concat();

    [("mp3", mp3), ("wav", wav), ("flac", flac)].map(|(extension, bytes)| {
        let file = format!("{name}.{extension}");
        fs::write(folder.join(&file), bytes).unwrap();
        file
    })
}
