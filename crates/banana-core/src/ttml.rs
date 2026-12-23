//! Lyrics as Apple Music sends them: TTML, an XML text with a time for each line and often for each word. It is untrusted.
//! This reads the few elements such a text is made of and not XML in general. A text it does not understand, or one over a
//! limit, gives no lyrics, and a word whose time makes no sense gives no word times for its line. No I/O.

use crate::lyrics::{
    LyricLine, LyricWord, LyricsText, MAX_LINE_CHARS, MAX_LYRIC_LINES, MAX_LYRICS_BYTES,
    MAX_TIME_MS, plain_lines,
};

/// The most words one song and one line may have times for.
const MAX_WORDS: usize = 5_000;
const MAX_LINE_WORDS: usize = 200;
/// The most spans inside each other.
const MAX_DEPTH: usize = 8;

/// The lines of a TTML text. None when there is nothing to show or the text cannot be read.
pub fn parse(text: &str) -> Option<LyricsText> {
    if text.len() > MAX_LYRICS_BYTES {
        return None;
    }
    let mut reader = Reader { rest: text };
    let mut body = false;
    let mut line: Option<Line> = None;
    let mut spans: Vec<Span> = Vec::new();
    let mut lines: Vec<(Option<u32>, LyricLine)> = Vec::new();
    let mut words_left = MAX_WORDS;
    while let Some(token) = reader.next()? {
        match token {
            Token::Open { name: "body", .. } => body = true,
            Token::Close("body") => break,
            // The head holds names and translations.
            _ if !body => {}
            Token::Open { name: "p", tag } => {
                if line.is_some() {
                    return None;
                }
                line = Some(Line::new(tag.time("begin")?));
            }
            Token::Close("p") => {
                let (begin, done) = line.take()?.finish(&mut words_left);
                if !spans.is_empty() {
                    return None;
                }
                if lines.len() < MAX_LYRIC_LINES {
                    lines.push((begin, done));
                }
            }
            Token::Open { name: "span", tag } if line.is_some() => {
                if spans.len() == MAX_DEPTH {
                    return None;
                }
                let above = spans.last().copied().unwrap_or_default();
                let role = tag.value("role")?.unwrap_or_default();
                spans.push(Span {
                    begin: tag.time("begin")?.or(above.begin),
                    end: tag.time("end")?.or(above.end),
                    background: above.background || role == "x-bg",
                    // A translation or a transcription inside the line.
                    hidden: above.hidden || (role.starts_with("x-") && role != "x-bg"),
                    started: false,
                });
            }
            Token::Close("span") if line.is_some() => {
                spans.pop()?;
            }
            Token::Open { name: "br", .. } => {
                if let Some(line) = &mut line {
                    line.space = true;
                }
            }
            Token::Text(text) => {
                if let Some(line) = &mut line
                    && !spans.last().is_some_and(|span| span.hidden)
                {
                    line.push(&unescape(text)?, spans.last_mut());
                }
            }
            // The end of a part of the song: a gap between plain lines.
            Token::Close("div")
                if lines.len() < MAX_LYRIC_LINES
                    && lines.iter().all(|(begin, _)| begin.is_none()) =>
            {
                lines.push((None, LyricLine::default()));
            }
            Token::Open { .. } | Token::Close(_) => {}
        }
    }
    let sung = || lines.iter().filter(|(_, line)| !line.text.is_empty());
    sung().next()?;
    if sung().any(|(begin, _)| begin.is_none()) {
        return plain_lines(lines.into_iter().map(|(_, line)| line.text).collect());
    }
    let mut lines: Vec<LyricLine> = lines
        .into_iter()
        .filter_map(|(begin, line)| begin.map(|_| line))
        .collect();
    // Stable: lines that share a time keep their order.
    lines.sort_by_key(|line| line.at_ms);
    Some(LyricsText::Synced(lines))
}

/// A `<span>` around the text being read, with what it takes over from the ones around it.
#[derive(Clone, Copy, Default)]
struct Span {
    begin: Option<u32>,
    end: Option<u32>,
    background: bool,
    hidden: bool,
    /// Its word is on the list already.
    started: bool,
}

/// A line while it is read.
struct Line {
    begin: Option<u32>,
    text: String,
    chars: usize,
    /// The length of the text in UTF-16 units.
    units: u32,
    /// A space is due before the next letter.
    space: bool,
    words: Vec<LyricWord>,
    /// The words are not in order, so none of them is used.
    muddled: bool,
}

impl Line {
    fn new(begin: Option<u32>) -> Self {
        Self {
            begin,
            text: String::new(),
            chars: 0,
            units: 0,
            space: false,
            words: Vec::new(),
            muddled: false,
        }
    }

    fn push(&mut self, text: &str, mut span: Option<&mut Span>) {
        for c in text.chars() {
            if c.is_whitespace() {
                self.space = !self.text.is_empty();
                continue;
            }
            if c.is_control() || c == '\u{feff}' {
                continue;
            }
            if self.chars + usize::from(self.space) >= MAX_LINE_CHARS {
                return;
            }
            if std::mem::take(&mut self.space) {
                self.put(' ');
            }
            if let Some(span) = span.as_deref_mut()
                && !std::mem::replace(&mut span.started, true)
            {
                self.start_word(span);
            }
            self.put(c);
        }
    }

    fn put(&mut self, c: char) {
        self.text.push(c);
        self.chars += 1;
        self.units += c.len_utf16() as u32;
    }

    fn start_word(&mut self, span: &Span) {
        let Some(at_ms) = span.begin else { return };
        if self.words.last().is_some_and(|last| at_ms < last.at_ms) {
            // A second voice may begin before the first one is done. It then fills along with the word before it.
            self.muddled |= !span.background;
            return;
        }
        self.words.push(LyricWord {
            from: self.units,
            at_ms,
            end_ms: span.end.filter(|end| *end >= at_ms),
        });
    }

    /// The line and the time it starts, which is that of its first word when the words have times.
    fn finish(mut self, words_left: &mut usize) -> (Option<u32>, LyricLine) {
        // Without a time for its first word the start of the line would be a guess.
        let whole = self.words.first().is_some_and(|word| word.from == 0);
        let first = self.words.first().map(|word| word.at_ms).filter(|_| whole);
        if self.muddled || !whole || self.words.len() > MAX_LINE_WORDS.min(*words_left) {
            self.words.clear();
        }
        *words_left -= self.words.len();
        let begin = if self.words.is_empty() {
            self.begin.or(first)
        } else {
            first
        };
        let line = LyricLine {
            at_ms: begin.unwrap_or_default(),
            text: self.text,
            words: self.words,
        };
        (begin, line)
    }
}

enum Token<'a> {
    /// The name is without its prefix. `<x/>` is an `Open` and has no `Close`, except for the elements read above, which are
    /// never empty in Apple's text.
    Open {
        name: &'a str,
        tag: Tag<'a>,
    },
    Close(&'a str),
    Text(&'a str),
}

struct Reader<'a> {
    rest: &'a str,
}

impl<'a> Reader<'a> {
    /// The next token, `Some(None)` at the end and `None` when the text makes no sense.
    #[allow(clippy::option_option)]
    fn next(&mut self) -> Option<Option<Token<'a>>> {
        loop {
            if self.rest.is_empty() {
                return Some(None);
            }
            let Some(inside) = self.rest.strip_prefix('<') else {
                let (text, rest) = self
                    .rest
                    .split_at(self.rest.find('<').unwrap_or(self.rest.len()));
                self.rest = rest;
                return Some(Some(Token::Text(text)));
            };
            if let Some(comment) = inside.strip_prefix("!--") {
                self.rest = comment.split_once("-->")?.1;
                continue;
            }
            if let Some(instruction) = inside.strip_prefix('?') {
                self.rest = instruction.split_once("?>")?.1;
                continue;
            }
            // A document type could define entities. Apple sends none.
            if inside.starts_with('!') {
                return None;
            }
            let mut quote = None;
            let end = inside.find(|c| match quote {
                Some(open) => {
                    if c == open {
                        quote = None;
                    }
                    false
                }
                None => {
                    if matches!(c, '"' | '\'') {
                        quote = Some(c);
                    }
                    c == '>'
                }
            })?;
            let tag = &inside[..end];
            self.rest = &inside[end + 1..];
            if let Some(name) = tag.strip_prefix('/') {
                return Some(Some(Token::Close(local(name.trim_end()))));
            }
            let tag = tag.strip_suffix('/').unwrap_or(tag);
            let (name, attributes) =
                tag.split_at(tag.find(char::is_whitespace).unwrap_or(tag.len()));
            return Some(Some(Token::Open {
                name: local(name),
                tag: Tag(attributes),
            }));
        }
    }
}

/// A name without its prefix.
fn local(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |(_, local)| local)
}

/// The attributes of an element.
struct Tag<'a>(&'a str);

impl<'a> Tag<'a> {
    /// The value of an attribute, `Some(None)` when it is not there and `None` when the attributes make no sense.
    #[allow(clippy::option_option)]
    fn value(&self, wanted: &str) -> Option<Option<&'a str>> {
        let mut rest = self.0.trim_start();
        while !rest.is_empty() {
            let (name, after) = rest.split_once('=')?;
            let after = after.trim_start();
            let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            let (value, after) = after[1..].split_once(quote)?;
            if local(name.trim_end()) == wanted {
                return Some(Some(value));
            }
            rest = after.trim_start();
        }
        Some(None)
    }

    #[allow(clippy::option_option)]
    fn time(&self, name: &str) -> Option<Option<u32>> {
        match self.value(name)? {
            Some(value) => milliseconds(value).map(Some),
            None => Some(None),
        }
    }
}

/// `ss`, `ss.fff`, `mm:ss.fff` or `hh:mm:ss.fff`, with or without an `s` at the end.
fn milliseconds(time: &str) -> Option<u32> {
    let time = time.trim();
    let time = time.strip_suffix('s').unwrap_or(time);
    let (whole, fraction) = time.split_once('.').unwrap_or((time, "0"));
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let mut seconds = 0u32;
    for (at, part) in whole.split(':').enumerate() {
        if at == 3 || part.len() > 6 || !digits(part) {
            return None;
        }
        seconds = seconds.checked_mul(60)?.checked_add(part.parse().ok()?)?;
    }
    if !digits(fraction) {
        return None;
    }
    let millis = fraction
        .bytes()
        .chain([b'0'; 2])
        .take(3)
        .fold(0, |sum, digit| sum * 10 + u32::from(digit - b'0'));
    seconds
        .checked_mul(1_000)?
        .checked_add(millis)
        .filter(|ms| *ms <= MAX_TIME_MS)
}

/// The text with XML's own entities put in. None for any other entity.
fn unescape(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('&') {
        out.push_str(before);
        let (entity, after) = after.split_once(';')?;
        out.push(match entity {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let number = entity.strip_prefix('#')?;
                let code = match number.strip_prefix('x') {
                    Some(hex) => u32::from_str_radix(hex, 16),
                    None => number.parse(),
                };
                char::from_u32(code.ok()?)?
            }
        });
        rest = after;
    }
    out.push_str(rest);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(body: &str) -> String {
        format!(
            r#"<?xml version="1.0"?><tt xmlns="http://www.w3.org/ns/ttml" xmlns:itunes="http://music.apple.com/lyric-ttml-internal" xmlns:ttm="http://www.w3.org/ns/ttml#metadata" itunes:timing="Word" xml:lang="pt"><head><metadata><ttm:agent type="person" xml:id="v1"/><iTunesMetadata><translations><translation xml:lang="en"><text for="L1">not a line</text></translation></translations></iTunesMetadata></metadata></head><body dur="1:00.000">{body}</body></tt>"#
        )
    }

    fn synced(body: &str) -> Vec<LyricLine> {
        match parse(&song(body)) {
            Some(LyricsText::Synced(lines)) => lines,
            other => panic!("expected synced lines, got {other:?}"),
        }
    }

    fn word(from: u32, at_ms: u32, end_ms: u32) -> LyricWord {
        LyricWord {
            from,
            at_ms,
            end_ms: Some(end_ms),
        }
    }

    #[test]
    fn words_and_syllables_keep_their_times_and_places() {
        // "Kettle" is sung in two parts, and the note sign takes two UTF-16 units.
        let lines = synced(
            r#"<div><p begin="1.5" end="4" itunes:key="L1" ttm:agent="v1"><span begin="1.5" end="2">🎵My</span> <span begin="2.1" end="2.5">ket</span><span begin="2.5" end="3">tle</span></p><p begin="1:02.25" end="1:04"><span begin="1:02.25" end="1:03">boils</span></p></div>"#,
        );
        assert_eq!(lines[0].text, "🎵My kettle");
        assert_eq!(lines[0].at_ms, 1_500);
        assert_eq!(
            lines[0].words,
            [
                word(0, 1_500, 2_000),
                word(5, 2_100, 2_500),
                word(8, 2_500, 3_000)
            ]
        );
        assert_eq!((lines[1].at_ms, lines[1].words.len()), (62_250, 1));
        assert_eq!(lines.len(), 2);
    }

    #[test]
    fn empty_parts_count_as_lines_too() {
        let parts = |count: usize| song(&format!("{}<p>made up</p>", "<div></div>".repeat(count)));
        assert!(parse(&parts(100)).is_some());
        assert_eq!(parse(&parts(MAX_LYRIC_LINES)), None);
    }

    #[test]
    fn lines_without_word_times_are_read_too() {
        let lines = synced(
            r#"<div><p begin="10.123" end="12">Salt &amp; steam<br/>in &#x201C;here&#8221;</p></div><div><p begin="5" end="6">first</p></div>"#,
        );
        assert_eq!(lines[0].text, "first");
        assert_eq!(
            (lines[1].at_ms, lines[1].text.as_str()),
            (10_123, "Salt & steam in “here”")
        );
        assert!(lines.iter().all(|line| line.words.is_empty()));
        // Without any times it is plain text, with a gap between its parts.
        let plain = parse(&song(
            "<div><p>one</p><p>two</p></div><div><p>three</p></div>",
        ));
        assert_eq!(
            plain,
            Some(LyricsText::Plain(
                ["one", "two", "", "three"].map(str::to_owned).to_vec()
            ))
        );
    }

    #[test]
    fn a_second_voice_joins_the_line_and_a_translation_does_not() {
        let lines = synced(
            r#"<p begin="1" end="4"><span begin="1" end="2">one</span> <span begin="3" end="4">two</span> <span ttm:role="x-bg"><span begin="2" end="2.5">(ooh)</span> <span begin="3.5" end="4">(aah)</span></span><span ttm:role="x-translation">um</span></p>"#,
        );
        assert_eq!(lines[0].text, "one two (ooh) (aah)");
        assert_eq!(
            lines[0].words,
            [
                word(0, 1_000, 2_000),
                word(4, 3_000, 4_000),
                word(14, 3_500, 4_000)
            ]
        );
    }

    #[test]
    fn word_times_that_make_no_sense_leave_the_line() {
        for line in [
            // Out of order, and a line whose start has no time.
            r#"<p begin="1" end="4"><span begin="3" end="4">one</span> <span begin="2" end="3">two</span></p>"#,
            r#"<p begin="1" end="4">one <span begin="2" end="3">two</span></p>"#,
        ] {
            let lines = synced(line);
            assert_eq!((lines[0].at_ms, lines[0].text.as_str()), (1_000, "one two"));
            assert!(lines[0].words.is_empty());
        }
        let many = r#"<span begin="1" end="2">a</span>"#.repeat(MAX_LINE_WORDS + 1);
        let lines = synced(&format!(r#"<p begin="1" end="4">{many}</p>"#));
        assert!(lines[0].words.is_empty() && lines[0].text.len() == MAX_LINE_WORDS + 1);
    }

    #[test]
    fn a_text_that_makes_no_sense_gives_nothing() {
        for text in [
            String::new(),
            "not found".into(),
            song(""),
            song("<div><p begin=\"1\"> </p></div>"),
            song("<p begin=\"soon\">a</p>"),
            song("<p begin=\"99:99:99:99\">a</p>"),
            song("<p begin=\"999999:0\">a</p>"),
            song("<p begin=1>a</p>"),
            song("<p begin=\"1\">a &entity; b</p>"),
            song("<p begin=\"1\">a & b</p>"),
            song("<p begin=\"1\"><p begin=\"2\">a</p></p>"),
            song("<p begin=\"1\"><span>a</p>"),
            song("<p begin=\"1\">a</span></p>"),
            song("<p begin=\"1\">a<!-- never closed </p>"),
            song(&format!(
                "<p begin=\"1\">{}a</p>",
                "<span>".repeat(MAX_DEPTH + 1)
            )),
            format!(
                "<!DOCTYPE tt [<!ENTITY a \"b\">]>{}",
                song("<p begin=\"1\">a</p>")
            ),
            format!(
                "{}{}",
                song("<p begin=\"1\">a</p>"),
                " ".repeat(MAX_LYRICS_BYTES)
            ),
        ] {
            assert_eq!(parse(&text), None, "{}", &text[..text.len().min(40)]);
        }
    }

    #[test]
    fn lines_and_their_length_are_capped() {
        let many = r#"<p begin="1" end="2">a</p>"#.repeat(MAX_LYRIC_LINES + 5);
        assert_eq!(synced(&many).len(), MAX_LYRIC_LINES);
        let long = format!(
            r#"<p begin="1" end="2">{}</p>"#,
            "é".repeat(MAX_LINE_CHARS + 5)
        );
        assert_eq!(synced(&long)[0].text.chars().count(), MAX_LINE_CHARS);
    }
}
