//! ID3v2 chapter tags around the committed test tones, built while the test runs.
//! The scan tests and the decoder tests of `banana-audio` both include this file.

// Each of them uses its own part of this file.
#![allow(dead_code)]

use std::fs;
use std::path::Path;

/// Deep enough that a tag reader which follows every level runs out of a test thread's stack.
const DEEP: usize = 5_000;

const CHAP: &[u8; 4] = b"CHAP";
const CTOC: &[u8; 4] = b"CTOC";

/// An element name, start and end time, and no byte offsets.
const CHAPTER: &[u8] = &[
    b'c', 0, 0, 0, 0, 0, 0, 0, 3, 232, 255, 255, 255, 255, 255, 255, 255, 255,
];
/// An element name, the "top level, ordered" flags, and one entry.
const CONTENTS: &[u8] = &[b't', 0, 3, 1, b'c', 0];

fn head(id: &[u8; 4]) -> &'static [u8] {
    if id == CHAP { CHAPTER } else { CONTENTS }
}

/// Seven bits to a byte, as ID3v2 writes a tag's size, and in 2.4 a frame's.
fn seven_bits(size: usize) -> [u8; 4] {
    [21, 14, 7, 0].map(|shift| ((size >> shift) & 127) as u8)
}

/// A frame header of ID3v2.3 or 2.4. `format` is the second flag byte.
fn header(version: u8, id: &[u8; 4], size: usize, format: u8) -> Vec<u8> {
    let size = if version == 4 {
        seven_bits(size)
    } else {
        u32::try_from(size).unwrap().to_be_bytes()
    };
    [id.as_slice(), &size, &[0, format]].concat()
}

fn frame(version: u8, id: &[u8; 4], data: &[u8]) -> Vec<u8> {
    [header(version, id, data.len(), 0), data.to_vec()].concat()
}

/// `depth` frames, each inside the one before it, taking their kinds from `kinds` in turn.
fn nested(version: u8, kinds: &[&[u8; 4]], depth: usize) -> Vec<u8> {
    let kind = |level: usize| kinds[level % kinds.len()];
    let mut inside: usize = (0..depth).map(|level| 10 + head(kind(level)).len()).sum();
    let mut out = Vec::new();
    for level in 0..depth {
        inside -= 10 + head(kind(level)).len();
        let size = head(kind(level)).len() + inside;
        out.extend(header(version, kind(level), size, 0));
        out.extend_from_slice(head(kind(level)));
    }
    out
}

/// A whole tag around `body`. `flags` is the tag header's flag byte.
fn tag(version: u8, flags: u8, body: &[u8]) -> Vec<u8> {
    let size = seven_bits(body.len());
    [&[b'I', b'D', b'3', version, 0, flags], &size[..], body].concat()
}

fn title(version: u8) -> Vec<u8> {
    frame(version, b"TIT2", b"\0Good title")
}

/// A 0 after every 255, which the reader takes out again.
fn unsynchronised(bytes: &[u8]) -> Vec<u8> {
    bytes
        .iter()
        .flat_map(|&byte| std::iter::once(byte).chain((byte == 255).then_some(0)))
        .collect()
}

/// A zlib stream that stores `bytes` as they are.
fn zlib(bytes: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let blocks = bytes.chunks(usize::from(u16::MAX));
    let last = blocks.len() - 1;
    for (index, block) in blocks.enumerate() {
        let length = u16::try_from(block.len()).unwrap();
        out.push(u8::from(index == last));
        out.extend_from_slice(&length.to_le_bytes());
        out.extend_from_slice(&(!length).to_le_bytes());
        out.extend_from_slice(block);
    }
    let (a, b) = bytes.iter().fold((1_u32, 0_u32), |(a, b), &byte| {
        let a = (a + u32::from(byte)) % 65_521;
        (a, (b + a) % 65_521)
    });
    out.extend_from_slice(&(b << 16 | a).to_be_bytes());
    out
}

/// One ordinary chapter and one ordinary table of contents, each with a name of its own.
pub fn ordinary() -> Vec<u8> {
    let name = frame(3, b"TIT2", b"\0Intro");
    let chapter = frame(3, CHAP, &[CHAPTER, &name].concat());
    let contents = frame(3, CTOC, &[CONTENTS, &name].concat());
    tag(3, 0, &[title(3), chapter, contents].concat())
}

/// A chapter two deep, and only then the song's title and artist. The outer chapter's own name follows the inner one.
pub fn names_after_a_nested_chapter() -> Vec<u8> {
    let inner = frame(3, CHAP, &[CHAPTER, &frame(3, b"TIT2", b"\0Inner")].concat());
    let name = frame(3, b"TIT2", b"\0Intro");
    let outer = frame(3, CHAP, &[CHAPTER, &inner, &name].concat());
    let artist = frame(3, b"TPE1", b"\0Good artist");
    tag(3, 0, &[outer, title(3), artist].concat())
}

/// Frames inside each other, followed by made-up lyrics.
pub fn nested_with_lyrics() -> Vec<u8> {
    let words = frame(3, b"USLT", b"\0eng\0paper kites over the yard");
    tag(3, 0, &[title(3), nested(3, &[CHAP], DEEP), words].concat())
}

/// Tables of contents side by side, none inside another, each naming the next one.
pub fn chained_contents(links: usize) -> Vec<u8> {
    let mut body = title(3);
    for link in 0..links {
        // The first one is the top level.
        let flags = if link == 0 { 3 } else { 1 };
        let data = [
            format!("{link:x}\0").as_bytes(),
            &[flags, 1],
            format!("{:x}\0", link + 1).as_bytes(),
        ]
        .concat();
        body.extend(frame(3, CTOC, &data));
    }
    tag(3, 0, &body)
}

/// A compressed title and then an ordinary artist, in ID3v2.3 or 2.4.
pub fn compressed_title(version: u8) -> Vec<u8> {
    let content = b"\0Packed title";
    let (size, format) = if version == 4 {
        (seven_bits(content.len()), 0x09)
    } else {
        (u32::try_from(content.len()).unwrap().to_be_bytes(), 0x80)
    };
    let data = [&size[..], &zlib(content)].concat();
    let title = [header(version, b"TIT2", data.len(), format), data].concat();
    let artist = frame(version, b"TPE1", b"\0Good artist");
    tag(version, 0, &[title, artist].concat())
}

/// A title that claims to unpack to `length` bytes, then an ordinary artist.
pub fn packed_title_from(length: usize, packed: &[u8]) -> Vec<u8> {
    let size = u32::try_from(length).unwrap().to_be_bytes();
    let data = [&size[..], packed].concat();
    let title = [header(3, b"TIT2", data.len(), 0x80), data].concat();
    let artist = frame(3, b"TPE1", b"\0Good artist");
    tag(3, 0, &[title, artist].concat())
}

/// One ID3v2.4 artist field holding `count` names.
pub fn many_artists(count: u32) -> Vec<u8> {
    let names: Vec<_> = (0..count).map(|number| format!("n{number}")).collect();
    let data = [b"\0".as_slice(), names.join("\0").as_bytes()].concat();
    tag(4, 0, &frame(4, b"TPE1", &data))
}

/// One compressed ID3v2.3 genre field holding `text`.
pub fn packed_genres(text: &str) -> Vec<u8> {
    let content = [b"\0".as_slice(), text.as_bytes()].concat();
    let size = u32::try_from(content.len()).unwrap().to_be_bytes();
    let data = [&size[..], &zlib(&content)].concat();
    tag(3, 0, &[header(3, b"TCON", data.len(), 0x80), data].concat())
}

/// `count` tags, each holding one field of its own.
pub fn one_tag_each(count: u32) -> Vec<Vec<u8>> {
    (0..count)
        .map(|number| {
            let data = format!("\0key {number}\0value {number}");
            tag(3, 0, &frame(3, b"TXXX", data.as_bytes()))
        })
        .collect()
}

/// An APE tag holding a title, far more items than a song has, and then an artist.
pub fn too_many_ape_items() -> Vec<u8> {
    let item = |key: &str, value: &str| {
        let size = u32::try_from(value.len()).unwrap().to_le_bytes();
        [&size[..], &[0; 4], key.as_bytes(), &[0], value.as_bytes()].concat()
    };
    let mut items = item("Title", "Good title");
    for number in 0..2_500 {
        items.extend(item(&format!("k{number}"), "v"));
    }
    items.extend(item("Artist", "Late artist"));
    let bytes = |value: usize| u32::try_from(value).unwrap().to_le_bytes();
    let edge = |flags: u32| {
        [
            b"APETAGEX".as_slice(),
            &bytes(2_000),
            &bytes(items.len() + 32),
            &bytes(2_502),
            &flags.to_le_bytes(),
            &[0; 8],
        ]
        .concat()
    };
    // Flags: there is a header, and which of the two this is.
    [edge(0xA000_0000), items.clone(), edge(0x8000_0000)].concat()
}

/// A RIFF LIST INFO chunk holding a subject, far more items than a song has, and then a source.
pub fn too_many_info_items() -> Vec<u8> {
    let item = |id: &[u8; 4], value: &str| {
        let mut data = [value.as_bytes(), &[0]].concat();
        let size = u32::try_from(data.len()).unwrap().to_le_bytes();
        data.resize(data.len().next_multiple_of(2), 0);
        [id.as_slice(), &size, &data].concat()
    };
    let mut body = b"INFO".to_vec();
    body.extend(item(b"ISBJ", "Good subject"));
    for number in 0..2_500 {
        body.extend(item(b"ICMT", &format!("note {number}")));
    }
    body.extend(item(b"ISRC", "Late source"));
    let size = u32::try_from(body.len()).unwrap().to_le_bytes();
    [b"LIST".as_slice(), &size, &body].concat()
}

/// A WAV file with `chunk` added after its own chunks.
pub fn write_wav_with(tones: &Path, path: &Path, chunk: &[u8]) {
    let mut wav = fs::read(tones.join("tone.wav")).unwrap();
    wav.resize(wav.len().next_multiple_of(2), 0);
    wav.extend_from_slice(chunk);
    wav.resize(wav.len().next_multiple_of(2), 0);
    let riff = u32::try_from(wav.len() - 8).unwrap();
    wav[4..8].copy_from_slice(&riff.to_le_bytes());
    fs::write(path, wav).unwrap();
}

/// Small frames that are all different.
fn fillers(numbers: std::ops::Range<u32>) -> Vec<u8> {
    numbers
        .flat_map(|number| {
            frame(
                3,
                b"PRIV",
                &[&b"test\0"[..], &number.to_be_bytes()].concat(),
            )
        })
        .collect()
}

/// A title, then far more frames than a song has, then an artist, spread over `tags` tags.
pub fn too_many_frames(tags: u32) -> Vec<Vec<u8>> {
    let each = 3_000 / tags;
    (0..tags)
        .map(|number| {
            let mut body = if number == 0 { title(3) } else { Vec::new() };
            body.extend(fillers(number * each..(number + 1) * each));
            if number + 1 == tags {
                body.extend(frame(3, b"TPE1", b"\0Late artist"));
            }
            tag(3, 0, &body)
        })
        .collect()
}

/// Writes the test WAV into `path` with each of `tags` as a chunk of its own.
pub fn write_wav(tones: &Path, path: &Path, tags: &[Vec<u8>]) {
    let mut wav = fs::read(tones.join("tone.wav")).unwrap();
    for tag in tags {
        wav.resize(wav.len().next_multiple_of(2), 0);
        wav.extend_from_slice(b"id3 ");
        wav.extend_from_slice(&u32::try_from(tag.len()).unwrap().to_le_bytes());
        wav.extend_from_slice(tag);
    }
    wav.resize(wav.len().next_multiple_of(2), 0);
    let riff = u32::try_from(wav.len() - 8).unwrap();
    wav[4..8].copy_from_slice(&riff.to_le_bytes());
    fs::write(path, wav).unwrap();
}

/// One chapter holding more frames than a chapter has, and only then the title and artist.
pub fn crowded_chapter() -> Vec<u8> {
    let chapter = frame(3, CHAP, &[CHAPTER, &fillers(0..500)].concat());
    let artist = frame(3, b"TPE1", b"\0Good artist");
    tag(3, 0, &[chapter, title(3), artist].concat())
}

/// Tags whose chapter frames or tables of contents sit inside each other, written the ways ID3v2 allows.
pub fn nested_tags() -> Vec<(&'static str, Vec<u8>)> {
    let plain = |version, kinds: &[&[u8; 4]]| {
        let body = [title(version), nested(version, kinds, DEEP)].concat();
        tag(version, 0, &body)
    };
    // The outermost chapter's content, with all the others in it.
    let content = |version| [CHAPTER, &nested(version, &[CHAP, CTOC], DEEP)].concat();
    let outer = |version, format, data: Vec<u8>| {
        let chapter = [header(version, CHAP, data.len(), format), data].concat();
        tag(version, 0, &[title(version), chapter].concat())
    };
    // Compressed: the size the content has when unpacked comes first.
    let packed = |version: u8| {
        let content = content(version);
        let (size, format) = if version == 4 {
            (seven_bits(content.len()), 0x09)
        } else {
            (u32::try_from(content.len()).unwrap().to_be_bytes(), 0x80)
        };
        outer(version, format, [&size[..], &zlib(&content)].concat())
    };
    // In 2.3 the whole tag is unsynchronised, in 2.4 one frame.
    let body = [title(3), nested(3, &[CHAP, CTOC], DEEP)].concat();
    vec![
        ("chapters", plain(3, &[CHAP])),
        ("contents", plain(3, &[CTOC])),
        ("chained", chained_contents(DEEP)),
        ("chained-long", chained_contents(100_000)),
        ("mixed", plain(3, &[CHAP, CTOC])),
        ("chapters-four", plain(4, &[CHAP])),
        ("contents-four", plain(4, &[CTOC, CHAP])),
        ("packed", packed(3)),
        ("packed-four", packed(4)),
        ("unsynced", tag(3, 0x80, &unsynchronised(&body))),
        ("unsynced-four", outer(4, 0x02, unsynchronised(&content(4)))),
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

    let flac = [tag, &read("untagged.flac")].concat();

    // In a WAV file the tag is a chunk of its own.
    let wav = format!("{name}.wav");
    write_wav(tones, &folder.join(&wav), &[tag.to_vec()]);

    let [mp3, flac] = [("mp3", mp3), ("flac", flac)].map(|(extension, bytes)| {
        let file = format!("{name}.{extension}");
        fs::write(folder.join(&file), bytes).unwrap();
        file
    });
    [mp3, wav, flac]
}
