//! The time of each word, from a Lyricsfile (<https://lrclib.net/lyricsfile>), the YAML that LRCLIB sends beside a song's
//! timed lines. It is untrusted. The format is small and always laid out the same way, so this reads exactly that layout
//! and not YAML in general: anything else in the file, or a file over a limit, gives no word times at all.
//!
//! LRCLIB's timed lines and its Lyricsfile are often two versions made by different people. The lines are the ones Banana
//! shows, so a word time is only taken where both agree on the words and nearly on the time.

use crate::lyrics::{LyricLine, LyricWord, MAX_LYRIC_LINES, MAX_LYRICS_BYTES, MAX_TIME_MS};

/// The most words one song and one line may have.
const MAX_WORDS: usize = 5_000;
const MAX_LINE_WORDS: usize = 200;
/// How far apart a line may start in the two versions.
const MAX_APART_MS: u32 = 500;
/// How far the file's own song length may be from the song's, as LRCLIB matches a song.
const MAX_LENGTH_APART_MS: u32 = 2_000;

#[derive(Debug, Default, PartialEq, Eq)]
struct Word {
    text: String,
    start: Option<u32>,
    end: Option<u32>,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Line {
    text: String,
    start: Option<u32>,
    end: Option<u32>,
    words: Vec<Word>,
}

/// Gives the lines the times of their words. They stay as they are unless `file` can be read, is for a song of
/// `duration_ms`, and agrees with at least two thirds of them. A line that got word times starts when its first word does.
pub fn add_words(lines: &mut [LyricLine], file: &str, duration_ms: u32) {
    let Some(timed) = read(file, duration_ms) else {
        return;
    };
    // Worked out once: every line may have to be compared with every other.
    let sung: Vec<String> = timed
        .iter()
        .map(|line| {
            let words = line.words.iter().flat_map(|word| letters(&word.text));
            words.map(|(c, _)| c).collect()
        })
        .collect();
    let mut found: Vec<Vec<LyricWord>> = Vec::with_capacity(lines.len());
    let mut next = 0;
    for line in lines.iter() {
        let mut words = Vec::new();
        let wanted = letters(&line.text);
        if !wanted.is_empty() {
            let same: String = wanted.iter().map(|(c, _)| c).collect();
            // Both lists run forward in time, so nothing before the last match is looked at again.
            for (at, other) in timed.iter().enumerate().skip(next) {
                let start = other.start.unwrap_or_default();
                if start > line.at_ms.saturating_add(MAX_APART_MS) {
                    break;
                }
                if start.saturating_add(MAX_APART_MS) >= line.at_ms
                    && sung[at] == same
                    && let Some(placed) = place(&wanted, &line.text, other)
                {
                    words = placed;
                    next = at + 1;
                    break;
                }
            }
        }
        found.push(words);
    }
    let all = lines.iter().filter(|line| !letters(&line.text).is_empty());
    let agreed = found.iter().filter(|words| !words.is_empty()).count();
    if agreed == 0 || agreed * 3 < all.count() * 2 {
        return;
    }
    // Lines that share a time, such as a line and its translation, move together. None may pass the line before or after.
    let mut from = 0;
    let mut before = None;
    while from < lines.len() {
        let at = lines[from].at_ms;
        let to = from + lines[from..].partition_point(|line| line.at_ms == at);
        let start = found[from..to].iter().find_map(|words| words.first());
        let start = start.map(|word| word.at_ms).filter(|&start| {
            // The file's line may be close by and its first word still far off.
            start.abs_diff(at) <= MAX_APART_MS
                && before.is_none_or(|before| start > before)
                && lines.get(to).is_none_or(|after| start < after.at_ms)
        });
        if let Some(start) = start {
            for (line, words) in lines[from..to].iter_mut().zip(&mut found[from..to]) {
                line.at_ms = start;
                line.words = std::mem::take(words);
            }
        }
        before = Some(lines[from].at_ms);
        from = to;
    }
}

/// The letters and digits of a text in lower case, each with the byte it stands at.
fn letters(text: &str) -> Vec<(char, usize)> {
    text.char_indices()
        .filter(|(_, c)| c.is_alphanumeric())
        .flat_map(|(at, c)| c.to_lowercase().map(move |c| (c, at)))
        .collect()
}

/// The words of `timed` as places in `text`, when both have the same letters. Case, spaces and punctuation may differ.
fn place(wanted: &[(char, usize)], text: &str, timed: &Line) -> Option<Vec<LyricWord>> {
    let mut words: Vec<LyricWord> = Vec::with_capacity(timed.words.len());
    let mut done = 0;
    for word in &timed.words {
        let own = letters(&word.text);
        if own.is_empty() {
            // A dash or a note sign has no place of its own.
            continue;
        }
        let here = wanted.get(done..done + own.len())?;
        if !here.iter().zip(&own).all(|((a, _), (b, _))| a == b) {
            return None;
        }
        // An opening quote or bracket belongs to the word behind it.
        let before = text[..here[0].1]
            .trim_end_matches(|c: char| !c.is_whitespace() && !c.is_alphanumeric());
        let from = if words.is_empty() || before.ends_with(char::is_whitespace) {
            before.len()
        } else {
            here[0].1
        };
        words.push(LyricWord {
            from: text[..from].encode_utf16().count() as u32,
            at_ms: word.start?,
            end_ms: word.end,
        });
        done += own.len();
    }
    if done != wanted.len() {
        return None;
    }
    words.first_mut()?.from = 0;
    // The line says when its last word ends. A line that ends as that word starts says nothing.
    let last = words.last_mut()?;
    last.end_ms = last.end_ms.or(timed.end).filter(|&end| end > last.at_ms);
    Some(words)
}

/// The file's lines, or `None` when anything in it is not as expected.
fn read(file: &str, duration_ms: u32) -> Option<Vec<Line>> {
    if file.len() > MAX_LYRICS_BYTES {
        return None;
    }
    let mut section = "";
    let mut lines: Vec<Line> = Vec::new();
    let mut count = 0;
    // How far the entries of the two lists stand in, set by the first of each.
    let (mut line_in, mut word_in) = (None, None);
    for raw in file.lines() {
        let row = raw.trim_start_matches(' ');
        if row.trim_end().is_empty() {
            continue;
        }
        let indent = raw.len() - row.len();
        if indent == 0 && !row.starts_with("- ") {
            (section, _) = row.split_once(':')?;
            continue;
        }
        if section == "metadata" && indent == 2 {
            let (key, value) = row.split_once(':')?;
            match key {
                // Whether LRCLIB's lines have the shift in them is not said.
                "offset_ms" if value.trim() != "0" => return None,
                "duration_ms" if time(value)?.abs_diff(duration_ms) > MAX_LENGTH_APART_MS => {
                    return None;
                }
                _ => {}
            }
        }
        if section != "lines" {
            continue;
        }
        let (starts, row) = match row.strip_prefix("- ") {
            Some(row) => (true, row),
            None => (false, row),
        };
        let (key, value) = row.split_once(':')?;
        if !value.is_empty() && !value.starts_with(' ') {
            return None;
        }
        let value = value.trim();
        // An entry's keys stand two further in than its dash.
        let place = if starts {
            indent
        } else {
            indent.checked_sub(2)?
        };
        if starts && place == *line_in.get_or_insert(place) {
            if lines.len() == MAX_LYRIC_LINES {
                return None;
            }
            lines.push(Line::default());
            word_in = None;
        } else if starts {
            let known = *word_in.get_or_insert(place);
            let line = lines.last_mut()?;
            count += 1;
            if place != known
                || place <= line_in?
                || line.words.len() == MAX_LINE_WORDS
                || count > MAX_WORDS
            {
                return None;
            }
            line.words.push(Word::default());
        }
        let line = lines.last_mut()?;
        if Some(place) == line_in {
            match key {
                "text" => line.text = scalar(value)?,
                "start_ms" => line.start = Some(time(value)?),
                "end_ms" => line.end = Some(time(value)?),
                "words" if value.is_empty() || value == "[]" => {}
                _ => return None,
            }
        } else if Some(place) == word_in {
            let word = line.words.last_mut()?;
            match key {
                "text" => word.text = scalar(value)?,
                "start_ms" => word.start = Some(time(value)?),
                "end_ms" => word.end = Some(time(value)?),
                _ => return None,
            }
        } else {
            return None;
        }
    }
    let good = in_order(lines.iter().map(|line| line.start))
        && lines.iter().all(|line| {
            in_order(line.words.iter().map(|word| word.start))
                && line
                    .words
                    .first()
                    .is_none_or(|word| word.start >= line.start)
                && line
                    .words
                    .iter()
                    .all(|word| word.end.is_none_or(|end| Some(end) >= word.start))
        });
    good.then_some(lines)
}

/// Whether every time is there and none is before the one in front of it.
fn in_order(times: impl Iterator<Item = Option<u32>>) -> bool {
    let mut before = 0;
    for time in times {
        match time {
            Some(time) if time >= before => before = time,
            _ => return false,
        }
    }
    true
}

fn time(value: &str) -> Option<u32> {
    let value = value.trim();
    (!value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()))
        .then(|| value.parse().ok())
        .flatten()
        .filter(|ms| *ms <= MAX_TIME_MS)
}

/// A text on one line: bare, in single quotes or in double quotes.
fn scalar(value: &str) -> Option<String> {
    if let Some(rest) = value.strip_prefix('\'') {
        let inner = rest.strip_suffix('\'')?;
        // Inside, a quote is written twice.
        return inner
            .split("''")
            .all(|part| !part.contains('\''))
            .then(|| inner.replace("''", "'"));
    }
    if let Some(rest) = value.strip_prefix('"') {
        return unescape(rest.strip_suffix('"')?);
    }
    let special = value.starts_with(|c: char| "[]{}&*!|>%@`#,?".contains(c));
    (!special && !value.contains(": ") && !value.contains(" #")).then(|| value.to_owned())
}

fn unescape(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '"' {
            return None;
        }
        if c != '\\' {
            out.push(c);
            continue;
        }
        let digits = match chars.next()? {
            c @ ('"' | '\\' | '/') => {
                out.push(c);
                continue;
            }
            't' | 'n' | 'r' | '_' => {
                out.push(' ');
                continue;
            }
            'x' => 2,
            'u' => 4,
            'U' => 8,
            _ => return None,
        };
        let code = chars.as_str().get(..digits)?;
        if !code.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        out.push(char::from_u32(u32::from_str_radix(code, 16).ok()?)?);
        chars = chars.as_str()[digits..].chars();
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made up lines, laid out as LRCLIB sends them.
    const FILE: &str = "version: '1.0'
metadata:
  title: Paper boats
  duration_ms: 90000
  instrumental: false
lines:
- text: Paper boats, go
  start_ms: 1200
  end_ms: 3000
  words:
  - text: 'Paper '
    start_ms: 1200
  - text: 'boats, '
    start_ms: 1500
  - text: go
    start_ms: 2600
- text: '\"Don''t'' you\" sink'
  start_ms: 5000
  end_ms: 5000
  words:
  - text: \"\\\"don't' \"
    start_ms: 5000
    end_ms: 5300
  - text: 'YOU\" '
    start_ms: 5900
  - text: '- '
    start_ms: 6000
  - text: sink
    start_ms: 6100
- text: Tin roof
  start_ms: 9000
  end_ms: 9900
plain: |-
  Paper boats, go
  lines:
";

    fn line(at_ms: u32, text: &str) -> LyricLine {
        LyricLine {
            at_ms,
            text: text.into(),
            words: Vec::new(),
        }
    }

    fn song() -> Vec<LyricLine> {
        vec![
            line(1_000, "Paper boats, go"),
            line(4_000, ""),
            line(5_200, "“Don’t” you sink"),
            line(9_000, "Tin roof"),
        ]
    }

    fn with(file: &str) -> Vec<LyricLine> {
        let mut lines = song();
        add_words(&mut lines, file, 90_000);
        lines
    }

    fn word(from: u32, at_ms: u32, end_ms: Option<u32>) -> LyricWord {
        LyricWord {
            from,
            at_ms,
            end_ms,
        }
    }

    #[test]
    fn words_get_their_place_in_the_line_that_is_shown() {
        let lines = with(FILE);
        assert_eq!(lines[0].at_ms, 1_200, "the line starts with its first word");
        assert_eq!(
            lines[0].words,
            [
                word(0, 1_200, None),
                word(6, 1_500, None),
                word(13, 2_600, Some(3_000)),
            ]
        );
        // Quotes and case differ, the dash is nobody's, and a line that ends where its last word starts says nothing.
        assert_eq!(lines[2].at_ms, 5_000);
        assert_eq!(lines[2].text, "“Don’t” you sink");
        assert_eq!(
            lines[2].words,
            [
                word(0, 5_000, Some(5_300)),
                word(8, 5_900, None),
                word(12, 6_100, None),
            ]
        );
        assert_eq!(
            (lines[1].clone(), lines[3].clone()),
            (line(4_000, ""), line(9_000, "Tin roof"))
        );
    }

    #[test]
    fn places_count_as_the_page_counts() {
        let mut lines = vec![line(0, "🚀 夜空に 飛ぶ (go)")];
        let file = "lines:\n  - text: x\n    start_ms: 10\n    words:\n      - text: 夜空\n        start_ms: 10\n      - text: 'に '\n        start_ms: 20\n      - text: '飛ぶ '\n        start_ms: 30\n      - text: go\n        start_ms: 40\n";
        add_words(&mut lines, file, 0);
        let from: Vec<u32> = lines[0].words.iter().map(|word| word.from).collect();
        // The emoji counts twice, and the bracket goes with its word.
        assert_eq!(from, [0, 5, 7, 10]);
    }

    #[test]
    fn a_file_that_does_not_agree_with_the_lines_changes_nothing() {
        let elsewhere = FILE
            .replace("_ms: ", "_ms: 1")
            .replace("duration_ms: 190000", "duration_ms: 90000");
        let other_words = FILE.replace("go", "stay").replace("sink", "swim");
        let one_line_off = FILE
            .replace("5000", "7000")
            .replace("5300", "7300")
            .replace("5900", "7300")
            .replace("6000", "7300")
            .replace("6100", "7300");
        for file in [elsewhere, other_words, one_line_off] {
            assert_eq!(with(&file), song());
        }
        let mut lines = song();
        add_words(&mut lines, FILE, 93_000);
        assert_eq!(lines, song(), "another length");
        assert_eq!(
            with(&FILE.replace("  instrumental", "  offset_ms: 200\n  instrumental")),
            song()
        );
    }

    #[test]
    fn a_line_and_its_translation_move_together_and_never_past_another_line() {
        let mut lines = vec![
            line(1_000, "Paper boats, go"),
            line(1_000, "Papierboote, los"),
        ];
        add_words(&mut lines, FILE, 90_000);
        assert_eq!(lines[0].at_ms, 1_000, "one of two lines is not enough");
        lines.push(line(5_000, "\"Don't\" you sink"));
        add_words(&mut lines, FILE, 90_000);
        assert_eq!((lines[0].at_ms, lines[1].at_ms), (1_200, 1_200));
        assert!(!lines[0].words.is_empty() && lines[1].words.is_empty());

        let mut lines = song();
        lines[1].at_ms = 1_100;
        add_words(&mut lines, FILE, 90_000);
        assert_eq!(
            lines[0],
            line(1_000, "Paper boats, go"),
            "it would start after the next line"
        );
        assert!(!lines[2].words.is_empty());
    }

    #[test]
    fn a_line_never_moves_further_than_the_two_versions_may_be_apart() {
        let late = FILE
            .replace("    start_ms: 1200", "    start_ms: 1501")
            .replace("    start_ms: 1500", "    start_ms: 1700");
        let lines = with(&late);
        assert_eq!(lines[0], line(1_000, "Paper boats, go"));
        assert!(!lines[2].words.is_empty());
    }

    #[test]
    fn a_repeated_line_takes_the_words_of_its_own_time() {
        let entry = |at: u32| {
            format!(
                "- text: la\n  start_ms: {at}\n  end_ms: {}\n  words:\n  - text: la\n    start_ms: {at}\n",
                at + 90
            )
        };
        let file = format!("lines:\n{}{}{}", entry(1_000), entry(1_400), entry(1_800));
        let mut lines = vec![line(1_010, "la"), line(1_410, "la"), line(1_810, "la")];
        add_words(&mut lines, &file, 0);
        let at: Vec<u32> = lines.iter().map(|line| line.words[0].at_ms).collect();
        assert_eq!(at, [1_000, 1_400, 1_800]);
    }

    #[test]
    fn anything_unexpected_gives_no_word_times() {
        assert_ne!(with(FILE), song());
        for (from, to) in [
            ("start_ms: 1500", "start_ms: -1500"),
            ("start_ms: 1500", "start_ms: 1500.5"),
            ("start_ms: 1500", "start_ms: 99999999999999999999"),
            ("start_ms: 1500", "start_ms: 90000000"),
            ("start_ms: 1500", "start_ms: 1100"),
            ("start_ms: 1500", "start_ms: 2700"),
            ("start_ms: 1500", "colour: red"),
            ("start_ms: 1500", "start_ms"),
            ("    start_ms: 1500\n", ""),
            ("    start_ms: 1500", "   start_ms: 1500"),
            ("end_ms: 5300", "end_ms: 4000"),
            ("  start_ms: 9000", "  start_ms: 4000"),
            ("text: go", "text: &go go"),
            ("text: go", "text: |-"),
            ("text: go", "text: 'go"),
            ("text: go", "text: 'g'o'"),
            ("text: go", "text: \"g\\qo\""),
            ("text: go", "text: \"\\ud800go\""),
            ("lines:", "lines: &a"),
        ] {
            let file = FILE.replacen(from, to, 1);
            assert_ne!(file, FILE, "{from}");
            if from != "lines:" {
                assert_eq!(with(&file), song(), "{to}");
            }
        }
        assert_eq!(with(""), song());
        assert_eq!(with("lines: []"), song());
    }

    #[test]
    fn a_file_over_a_limit_is_not_read() {
        let entry = "- text: a\n  start_ms: 1\n";
        let word = "  - text: a\n    start_ms: 1\n";
        let lines = |n: usize| format!("lines:\n{}", entry.repeat(n));
        let words = |per_line: usize, n: usize| {
            format!(
                "lines:\n{}",
                format!("{entry}  words:\n{}", word.repeat(per_line)).repeat(n)
            )
        };
        assert_eq!(
            read(&lines(MAX_LYRIC_LINES), 0).map(|l| l.len()),
            Some(MAX_LYRIC_LINES)
        );
        assert_eq!(read(&lines(MAX_LYRIC_LINES + 1), 0), None);
        assert!(read(&words(MAX_LINE_WORDS, 1), 0).is_some());
        assert_eq!(read(&words(MAX_LINE_WORDS + 1, 1), 0), None);
        assert!(read(&words(100, MAX_WORDS / 100), 0).is_some());
        assert_eq!(read(&words(100, MAX_WORDS / 100 + 1), 0), None);
        assert_eq!(
            read(&format!("{FILE}  {}", "x".repeat(MAX_LYRICS_BYTES)), 90_000),
            None
        );
    }
}
