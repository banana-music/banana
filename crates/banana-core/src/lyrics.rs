//! Lyrics for one song, from any source, and the reader for LRC text. All of it is untrusted: a file in one of the
//! user's folders or a tag inside a song. Sizes and line counts are capped, and `Debug` never prints a line, so lyrics
//! cannot reach a log. No I/O.

use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::{
    BIG5, EUC_JP, EUC_KR, Encoding, GB18030, GBK, IBM866, KOI8_U, SHIFT_JIS, WINDOWS_1251,
};
use serde::Serialize;
use std::fmt;

/// The most bytes of one lyrics file or tag that are read. A longer one is ignored.
pub const MAX_LYRICS_BYTES: usize = 256 * 1024;
/// The most lines one song keeps.
pub const MAX_LYRIC_LINES: usize = 2_000;
/// The most characters one line keeps.
pub const MAX_LINE_CHARS: usize = 500;
/// The most bytes of one input line that are looked at.
const MAX_INPUT_LINE_BYTES: usize = 4_096;
/// The most times one line of an LRC file can repeat.
const MAX_STAMPS: usize = 100;
pub(crate) const MAX_TIME_MS: u32 = 24 * 60 * 60 * 1000;
/// The largest `[offset:]` that is believed, either way.
const MAX_OFFSET_MS: i64 = 10 * 60 * 1000;

/// Where the lyrics came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LyricsSource {
    /// A `.lrc` file beside the song.
    File,
    /// A tag inside the song file.
    Tags,
    /// LRCLIB, when the listener turned online lyrics on.
    Lrclib,
    /// Apple Music, for one of its songs that LRCLIB has nothing for.
    AppleMusic,
}

/// One line with the time it starts. An empty line is an instrumental gap.
#[derive(Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricLine {
    pub at_ms: u32,
    pub text: String,
    /// When each word is sung, when that is known. Empty otherwise: a time is never guessed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<LyricWord>,
}

/// One word of a line, or a part of one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricWord {
    /// Where it starts in the line's text, in UTF-16 units, as the page counts. It reaches to the next one.
    pub from: u32,
    pub at_ms: u32,
    /// When it ends, if the source says so.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_ms: Option<u32>,
}

/// Lines with start times, or plain text the page only scrolls.
#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LyricsText {
    Synced(Vec<LyricLine>),
    Plain(Vec<String>),
}

#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct Lyrics {
    pub source: LyricsSource,
    #[serde(flatten)]
    pub text: LyricsText,
}

/// The most characters kept of a line a catalog search matched.
pub const MAX_SNIPPET_CHARS: usize = 160;

/// The line of a song's lyrics that a catalog search matched. `Debug` prints none of it, so it cannot reach a log.
#[derive(Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct LyricSnippet(String);

impl LyricSnippet {
    /// The text on one line and cut to [`MAX_SNIPPET_CHARS`]; None when nothing is left.
    pub fn new(text: &str) -> Option<Self> {
        let line: String = text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_SNIPPET_CHARS)
            .collect();
        (!line.is_empty()).then_some(Self(line))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for LyricSnippet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LyricSnippet")
    }
}

/// What a song is called, for looking its lyrics up online. `Debug` prints none of it, so it cannot reach a log.
#[derive(Clone, PartialEq, Eq)]
pub struct SongNames {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
}

impl fmt::Debug for SongNames {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SongNames")
    }
}

impl fmt::Debug for LyricLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LyricLine")
            .field("at_ms", &self.at_ms)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for LyricsText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Synced(lines) => write!(f, "Synced({} lines)", lines.len()),
            Self::Plain(lines) => write!(f, "Plain({} lines)", lines.len()),
        }
    }
}

impl fmt::Debug for Lyrics {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Lyrics")
            .field("source", &self.source)
            .field("text", &self.text)
            .finish()
    }
}

/// The older Chinese, Japanese, Korean and Cyrillic encodings. A guess of anything else is not taken: the detector can
/// mistake a short Western European file for a Central European one.
const OTHER_SCRIPTS: [&Encoding; 9] = [
    GBK,
    GB18030,
    BIG5,
    SHIFT_JIS,
    EUC_JP,
    EUC_KR,
    WINDOWS_1251,
    KOI8_U,
    IBM866,
];

/// The text of a lyrics file: UTF-8 or UTF-16, with or without a byte order mark. Bytes that are not UTF-8 are read in an
/// older Chinese, Japanese, Korean or Cyrillic encoding when they look like one, and otherwise as Windows-1252, the usual
/// encoding of older files. A file that is mostly valid UTF-8 with a few broken bytes stays UTF-8.
pub fn decode(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return utf16(rest, u16::from_le_bytes);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return utf16(rest, u16::from_be_bytes);
    }
    // Text in a Latin script saved as UTF-16 without a mark has a zero in every other byte.
    match bytes {
        [_, 0, _, 0, ..] => return utf16(bytes, u16::from_le_bytes),
        [0, _, 0, _, ..] => return utf16(bytes, u16::from_be_bytes),
        _ => {}
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_owned();
    }
    let (mut good, mut bad) = (0usize, 0usize);
    for chunk in bytes.utf8_chunks() {
        good += chunk.valid().chars().filter(|c| !c.is_ascii()).count();
        bad += usize::from(!chunk.invalid().is_empty());
    }
    if good > bad {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    other_script(bytes).unwrap_or_else(|| bytes.iter().map(|&byte| windows_1252(byte)).collect())
}

fn other_script(bytes: &[u8]) -> Option<String> {
    let mut detector = EncodingDetector::new(Iso2022JpDetection::Deny);
    detector.feed(bytes, true);
    let guess = detector.guess(None, Utf8Detection::Deny);
    if !OTHER_SCRIPTS.contains(&guess) {
        return None;
    }
    let (text, broken) = guess.decode_without_bom_handling(bytes);
    (!broken).then(|| text.into_owned())
}

fn utf16(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> String {
    let units = bytes.chunks_exact(2).map(|pair| unit([pair[0], pair[1]]));
    char::decode_utf16(units)
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

fn windows_1252(byte: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '\u{2013}', '\u{2014}', '˜', '™', 'š', '›',
        'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    match byte {
        0x80..=0x9F => HIGH[usize::from(byte - 0x80)],
        _ => char::from(byte),
    }
}

/// Reads LRC text. Lines with time tags make synced lyrics; text without any makes plain lyrics. None when there is
/// nothing to show or the text is too long.
pub fn parse(text: &str) -> Option<LyricsText> {
    if text.len() > MAX_LYRICS_BYTES {
        return None;
    }
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut timed: Vec<(u32, String)> = Vec::new();
    let mut plain: Vec<String> = Vec::new();
    let mut offset = 0i64;
    for line in text.split('\n') {
        let mut rest = cut_bytes(line, MAX_INPUT_LINE_BYTES).trim();
        let mut stamps = Vec::new();
        let mut metadata = false;
        while let Some((tag, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            let tag = tag.trim();
            if tag.starts_with(|c: char| c.is_ascii_digit()) {
                // A time tag. One that makes no sense is dropped on its own.
                if let Some(at) = timestamp(tag)
                    && stamps.len() < MAX_STAMPS
                {
                    stamps.push(at);
                }
            } else if stamps.is_empty()
                && let Some(value) = id_tag(tag)
            {
                if let Some(value) = value.offset {
                    offset = value;
                }
                metadata = true;
                break;
            } else {
                // Something like [Chorus] is part of the lyrics.
                break;
            }
            rest = after.trim_start();
        }
        if metadata {
            continue;
        }
        let words = clean(rest);
        if stamps.is_empty() {
            if plain.len() < MAX_LYRIC_LINES {
                plain.push(words);
            }
        } else {
            for at in stamps {
                if timed.len() < MAX_LYRIC_LINES {
                    timed.push((at, words.clone()));
                }
            }
        }
    }
    if timed.is_empty() {
        return plain_lines(plain);
    }
    // A positive offset shows the lines sooner.
    synced(timed.into_iter().map(|(at, words)| {
        let at = (i64::from(at) - offset).clamp(0, i64::from(MAX_TIME_MS));
        (at as u32, words)
    }))
}

/// Synced lyrics from timed lines in any order: cleaned, capped and sorted by time. None when no line has a word.
pub fn synced(lines: impl IntoIterator<Item = (u32, String)>) -> Option<LyricsText> {
    let mut lines: Vec<LyricLine> = lines
        .into_iter()
        .take(MAX_LYRIC_LINES)
        .map(|(at, text)| LyricLine {
            at_ms: at.min(MAX_TIME_MS),
            text: clean(&text),
            words: Vec::new(),
        })
        .collect();
    // Stable: lines that share a time, such as a line and its translation, keep their order.
    lines.sort_by_key(|line| line.at_ms);
    lines
        .iter()
        .any(|line| !line.text.is_empty())
        .then_some(LyricsText::Synced(lines))
}

/// Plain lyrics: no blank lines at either end and never two in a row.
pub(crate) fn plain_lines(lines: Vec<String>) -> Option<LyricsText> {
    let mut kept: Vec<String> = Vec::new();
    for line in lines {
        if !line.is_empty() || kept.last().is_some_and(|last| !last.is_empty()) {
            kept.push(line);
        }
    }
    if kept.last().is_some_and(String::is_empty) {
        kept.pop();
    }
    (!kept.is_empty()).then_some(LyricsText::Plain(kept))
}

struct IdTag {
    offset: Option<i64>,
}

/// The LRC header tags, such as `[ar:...]` and `[offset:250]`. Other bracketed text is not one.
fn id_tag(tag: &str) -> Option<IdTag> {
    const KEYS: [&str; 13] = [
        "ar", "al", "ti", "au", "by", "re", "ve", "la", "length", "offset", "tool", "id", "hash",
    ];
    if tag.starts_with('#') {
        return Some(IdTag { offset: None });
    }
    let (key, value) = tag.split_once(':')?;
    let key = key.trim().to_ascii_lowercase();
    if !KEYS.contains(&key.as_str()) {
        return None;
    }
    let offset = (key == "offset")
        .then(|| value.trim().parse::<i64>().ok())
        .flatten()
        .filter(|ms| (-MAX_OFFSET_MS..=MAX_OFFSET_MS).contains(ms));
    Some(IdTag { offset })
}

/// `mm:ss`, `mm:ss.f`, `mm:ss.ff`, `mm:ss.fff` or `mm:ss:ff`, in milliseconds.
fn timestamp(tag: &str) -> Option<u32> {
    fn number(digits: &str, most: usize) -> Option<u32> {
        ((1..=most).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit()))
            .then(|| digits.parse().ok())
            .flatten()
    }
    let (minutes, rest) = tag.split_once(':')?;
    let (seconds, fraction) = match rest.split_once(['.', ':']) {
        Some((seconds, fraction)) => (seconds, Some(fraction)),
        None => (rest, None),
    };
    let minutes = number(minutes, 4)?;
    let seconds = number(seconds, 2).filter(|s| *s < 60)?;
    let millis = match fraction {
        Some(fraction) => {
            let value = number(fraction, 3)?;
            value * 10u32.pow(3 - fraction.len() as u32)
        }
        None => 0,
    };
    let total = minutes * 60_000 + seconds * 1_000 + millis;
    (total <= MAX_TIME_MS).then_some(total)
}

/// One line of words: word-level time tags such as `<00:12.50>` or `[00:12.50]` removed, control characters dropped, runs of space
/// joined and the length capped.
fn clean(line: &str) -> String {
    let mut out = String::new();
    let mut chars = 0;
    let mut space = false;
    let mut rest = cut_bytes(line, MAX_INPUT_LINE_BYTES);
    while let Some(c) = rest.chars().next() {
        if (c == '<' || c == '[')
            && let Some((tag, after)) = rest[1..].split_once(if c == '<' { '>' } else { ']' })
            && timestamp(tag.trim()).is_some()
        {
            rest = after;
            continue;
        }
        rest = &rest[c.len_utf8()..];
        if c.is_whitespace() {
            space = !out.is_empty();
            continue;
        }
        if c.is_control() || c == '\u{feff}' {
            continue;
        }
        if chars + usize::from(space) >= MAX_LINE_CHARS {
            break;
        }
        if space {
            out.push(' ');
            chars += 1;
            space = false;
        }
        out.push(c);
        chars += 1;
    }
    out
}

fn cut_bytes(text: &str, most: usize) -> &str {
    let mut end = text.len().min(most);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timed(text: &str) -> Vec<(u32, String)> {
        match parse(text) {
            Some(LyricsText::Synced(lines)) => {
                lines.into_iter().map(|l| (l.at_ms, l.text)).collect()
            }
            other => panic!("expected synced lyrics, got {other:?}"),
        }
    }

    fn plain(text: &str) -> Vec<String> {
        match parse(text) {
            Some(LyricsText::Plain(lines)) => lines,
            other => panic!("expected plain lyrics, got {other:?}"),
        }
    }

    fn at(ms: u32, text: &str) -> (u32, String) {
        (ms, text.to_owned())
    }

    #[test]
    fn reads_every_time_format_and_skips_the_header_tags() {
        let lines = timed(
            "[ar:Someone]\n[ti:A song]\n[length: 03:00]\n[#:a note]\n[00:01]one\n[00:02.5] two\n[00:03.25]three\n\
             [00:04.125]four\n[01:00:50]five\n[100:00.00]six",
        );
        assert_eq!(
            lines,
            [
                at(1_000, "one"),
                at(2_500, "two"),
                at(3_250, "three"),
                at(4_125, "four"),
                at(60_500, "five"),
                at(6_000_000, "six"),
            ]
        );
    }

    #[test]
    fn repeats_a_line_at_each_of_its_times_and_sorts_by_time() {
        let lines = timed("[00:20.00][00:05.00]again\n[00:10.00]middle\n[00:10.00]same time");
        assert_eq!(
            lines,
            [
                at(5_000, "again"),
                at(10_000, "middle"),
                at(10_000, "same time"),
                at(20_000, "again"),
            ]
        );
    }

    #[test]
    fn an_offset_moves_every_line_and_never_below_zero() {
        assert_eq!(
            timed("[offset:+500]\n[00:00.20]a\n[00:02.00]b"),
            [at(0, "a"), at(1_500, "b")]
        );
        assert_eq!(timed("[00:02.00]b\n[offset:-500]"), [at(2_500, "b")]);
        // Nonsense offsets are ignored.
        assert_eq!(timed("[offset:soon]\n[00:02.00]b"), [at(2_000, "b")]);
        assert_eq!(timed("[offset:99999999999]\n[00:02.00]b"), [at(2_000, "b")]);
    }

    #[test]
    fn drops_bad_times_and_keeps_the_good_ones() {
        assert_eq!(
            timed("[00:99.00]never\n[00:aa]never\n[99999:00]never\n[00:75][00:01.00]kept"),
            [at(1_000, "kept")]
        );
    }

    #[test]
    fn empty_timed_lines_are_gaps_and_lyrics_with_only_gaps_are_none() {
        assert_eq!(
            timed("[00:01.00]words\n[00:09.00]\n[00:20.00]more"),
            [at(1_000, "words"), at(9_000, ""), at(20_000, "more")]
        );
        assert_eq!(parse("[00:01.00]\n[00:02.00]   "), None);
        assert_eq!(parse("[ar:Someone]\n\n"), None);
        assert_eq!(parse(""), None);
    }

    #[test]
    fn strips_word_level_tags_and_keeps_other_brackets() {
        assert_eq!(
            timed("[00:01.00]<00:01.00> Paper <00:01.40>boats <3 <b>"),
            [at(1_000, "Paper boats <3 <b>")]
        );
        assert_eq!(
            timed("[00:01.00][Chorus: all] sing"),
            [at(1_000, "[Chorus: all] sing")]
        );
    }

    #[test]
    fn text_without_times_is_plain_with_tidy_blank_lines() {
        assert_eq!(
            plain("\n\n[ti:x]\nfirst line\r\n\r\n\r\n[Chorus]\rlast\tline\n\n"),
            ["first line", "", "[Chorus]", "last line"]
        );
    }

    #[test]
    fn caps_lines_line_length_and_total_size() {
        let many = "[00:01.00]x\n".repeat(MAX_LYRIC_LINES + 50);
        assert_eq!(timed(&many).len(), MAX_LYRIC_LINES);
        let repeats = "[00:01.00]".repeat(MAX_STAMPS + 20) + "x";
        assert_eq!(timed(&repeats).len(), MAX_STAMPS);
        let long = "é".repeat(MAX_LINE_CHARS + 100);
        assert_eq!(plain(&long)[0].chars().count(), MAX_LINE_CHARS);
        assert_eq!(parse(&"a".repeat(MAX_LYRICS_BYTES + 1)), None);
        // A line of unclosed brackets is bounded work and plain text.
        assert_eq!(
            plain(&"<".repeat(100_000))[0].chars().count(),
            MAX_LINE_CHARS
        );
    }

    #[test]
    fn control_characters_never_reach_the_page() {
        assert_eq!(plain("be\u{0}ll\u{7} \u{1b}[31mred"), ["bell [31mred"]);
    }

    #[test]
    fn reads_older_chinese_japanese_korean_and_russian_files() {
        for (encoding, words) in [
            (
                GBK,
                [
                    "纸做的小船在夜里慢慢回家",
                    "窗外的灯还没有熄灭",
                    "我们数着屋顶上的星星",
                ],
            ),
            (
                BIG5,
                [
                    "紙做的小船在夜裡慢慢回家",
                    "窗外的燈還沒有熄滅",
                    "我們數著屋頂上的星星",
                ],
            ),
            (
                SHIFT_JIS,
                [
                    "紙の小さな舟が夜に帰っていく",
                    "窓の外の灯りはまだ消えない",
                    "私たちは屋根の星を数える",
                ],
            ),
            (
                EUC_JP,
                [
                    "紙の小さな舟が夜に帰っていく",
                    "窓の外の灯りはまだ消えない",
                    "私たちは屋根の星を数える",
                ],
            ),
            (
                EUC_KR,
                [
                    "종이로 만든 작은 배가 밤에 돌아간다",
                    "창밖의 불빛은 아직 꺼지지 않았다",
                    "우리는 지붕 위의 별을 센다",
                ],
            ),
            (
                WINDOWS_1251,
                [
                    "Бумажные лодки плывут домой ночью",
                    "За окном ещё горит фонарь",
                    "Мы считаем звёзды над крышей",
                ],
            ),
            (
                KOI8_U,
                [
                    "Бумажные лодки плывут домой ночью",
                    "За окном ещё горит фонарь",
                    "Мы считаем звёзды над крышей",
                ],
            ),
        ] {
            let file = format!(
                "[ti:test]\n[00:01.00]{}\n[00:05.00]{}\n[00:09.00]{}\n",
                words[0], words[1], words[2]
            );
            let (bytes, _, lost) = encoding.encode(&file);
            assert!(!lost, "{}", encoding.name());
            assert_eq!(decode(&bytes), file, "{}", encoding.name());
        }
    }

    #[test]
    fn older_western_european_files_are_still_read_as_windows_1252() {
        for file in [
            "[00:01.00]Os barcos de papel voltam à noite\n[00:05.00]A lâmpada não se apagou\n",
            "[00:01.00]Los niños cuentan las estrellas en el balcón\n[00:05.00]Mañana también\n",
            "[00:01.00]Les bateaux s'en vont là-bas, où l'été dort\n[00:05.00]Déjà très tôt\n",
            "[00:01.00]Die Schiffe träumen über den Dächern\n[00:05.00]Schön grün und süß\n",
            "[00:01.00]Små båtar räknar stjärnor på ön\n[00:05.00]Fönstret är öppet\n",
            "[00:01.00]Meet me at the café\n",
            "naïve",
            "Olá",
            "Só você",
        ] {
            let (bytes, _, _) = encoding_rs::WINDOWS_1252.encode(file);
            assert_eq!(decode(&bytes), file);
        }
    }

    #[test]
    fn time_codes_inside_a_line_are_not_words() {
        let lines = timed(
            "[00:01.00]Paper [00:01.50]boats [00:02.00]go[00:02.40]\n[00:03.00][Chorus] at [2 am]",
        );
        assert_eq!(
            lines,
            [at(1_000, "Paper boats go"), at(3_000, "[Chorus] at [2 am]")]
        );
        assert_eq!(plain("Paper [00:01.50]boats"), ["Paper boats"]);
    }

    #[test]
    fn decodes_utf8_utf16_and_older_single_byte_files() {
        assert_eq!(decode(b"\xEF\xBB\xBFcaf\xC3\xA9"), "café");
        assert_eq!(decode(b"\xFF\xFEo\x00k\x00"), "ok");
        assert_eq!(decode(b"\xFE\xFF\x00o\x00k"), "ok");
        assert_eq!(decode(b"o\x00k\x00"), "ok");
        assert_eq!(decode(b"\x00o\x00k"), "ok");
        assert_eq!(decode(b"caf\xE9 \x93hi\x94"), "café “hi”");
        // One broken byte in a UTF-8 file does not turn the rest into Windows-1252.
        assert_eq!(decode(b"\xC3\xA9\xC3\xA9 \xFF"), "éé \u{fffd}");
        assert_eq!(
            timed(&decode(b"\xEF\xBB\xBF[00:01.00]bom")),
            [at(1_000, "bom")]
        );
    }

    #[test]
    fn debug_output_names_counts_only() {
        let lyrics = Lyrics {
            source: LyricsSource::File,
            text: parse("[00:01.00]secret words").expect("lyrics"),
        };
        let printed = format!("{lyrics:?}");
        assert!(printed.contains("Synced(1 lines)"));
        assert!(!printed.contains("secret"));
    }

    #[test]
    fn serializes_for_the_page() {
        let synced = Lyrics {
            source: LyricsSource::File,
            text: parse("[00:01.50]a").expect("lyrics"),
        };
        assert_eq!(
            serde_json::to_string(&synced).expect("json"),
            r#"{"source":"file","synced":[{"atMs":1500,"text":"a"}]}"#
        );
        let plain = Lyrics {
            source: LyricsSource::Tags,
            text: parse("a\nb").expect("lyrics"),
        };
        assert_eq!(
            serde_json::to_string(&plain).expect("json"),
            r#"{"source":"tags","plain":["a","b"]}"#
        );
    }
}
