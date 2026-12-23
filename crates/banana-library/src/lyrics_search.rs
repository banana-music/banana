//! The words of one local song's lyrics, kept in memory so a search can find the song by a line. Nothing is written.

use crate::read_lyrics;
use banana_core::lyrics::LyricsText;
use std::{fs, path::Path, time::SystemTime};

/// The most characters of a line that are shown beside a search result.
pub const MAX_SHOWN_CHARS: usize = 160;

/// Lower case, without the accents of Latin letters, apostrophes dropped and every other mark a single space. A search
/// and the lyrics are folded the same way, so "Don't stop" is found by "dont stop".
pub fn fold_words(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut gap = false;
    for c in text.chars().flat_map(char::to_lowercase) {
        // Apostrophes and combining accents join the letters around them.
        if matches!(c, '\'' | '\u{2019}' | '\u{300}'..='\u{36f}') {
            continue;
        }
        if !c.is_alphanumeric() {
            gap = !out.is_empty();
            continue;
        }
        if gap {
            out.push(' ');
            gap = false;
        }
        out.push(plain_letter(c));
    }
    out
}

fn plain_letter(c: char) -> char {
    match c {
        'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'ď' => 'd',
        'è'..='ë' | 'ē' | 'ė' | 'ę' | 'ě' => 'e',
        'ğ' => 'g',
        'ì'..='ï' | 'ī' | 'į' => 'i',
        'ł' | 'ľ' | 'ĺ' => 'l',
        'ñ' | 'ń' | 'ň' => 'n',
        'ò'..='ö' | 'ø' | 'ō' | 'ő' => 'o',
        'ŕ' | 'ř' => 'r',
        'ś' | 'š' | 'ş' => 's',
        'ť' | 'ţ' => 't',
        'ù'..='ü' | 'ū' | 'ů' | 'ű' | 'ų' => 'u',
        'ý' | 'ÿ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        other => other,
    }
}

/// What a search needs of one song's lyrics.
#[derive(Default)]
pub struct LyricWords {
    /// Every line's folded words, each word after a space.
    words: String,
    /// Where each line starts in `words`, and the line as it is shown.
    lines: Vec<(usize, Box<str>)>,
}

/// Prints none of the words, so they cannot reach a log.
impl std::fmt::Debug for LyricWords {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LyricWords")
            .field("lines", &self.lines.len())
            .finish()
    }
}

impl LyricWords {
    pub fn new<'a>(lines: impl IntoIterator<Item = &'a str>) -> Self {
        let mut found = Self::default();
        for line in lines {
            let folded = fold_words(line);
            if folded.is_empty() {
                continue;
            }
            let shown: String = line.trim().chars().take(MAX_SHOWN_CHARS).collect();
            found.lines.push((found.words.len(), shown.into()));
            found.words.push(' ');
            found.words.push_str(&folded);
        }
        found
    }

    /// The lyrics of the song at `path`; empty when it has none. Reads the disk.
    pub fn read(path: &Path) -> Self {
        match read_lyrics(path).map(|lyrics| lyrics.text) {
            Some(LyricsText::Synced(lines)) => Self::new(lines.iter().map(|l| l.text.as_str())),
            Some(LyricsText::Plain(lines)) => Self::new(lines.iter().map(String::as_str)),
            None => Self::default(),
        }
    }

    /// The line holding `phrase`, which may run over into the lines after it. `phrase` is [`fold_words`] of what was
    /// typed: its words must follow each other, and the last one may still be half typed.
    pub fn line_with(&self, phrase: &str) -> Option<&str> {
        if phrase.is_empty() {
            return None;
        }
        // Scripts written without spaces are matched anywhere in a line.
        let unspaced = !phrase.contains(' ') && phrase.chars().any(|c| c >= '\u{2e80}');
        let at = if unspaced {
            self.words.find(phrase)?
        } else {
            self.words.find(&format!(" {phrase}"))? + 1
        };
        // The line that holds the middle of the match.
        let middle = at + phrase.len() / 2;
        let after = self.lines.partition_point(|(start, _)| *start <= middle);
        self.lines.get(after.checked_sub(1)?).map(|(_, l)| &**l)
    }
}

/// Changes when the song or the `.lrc` file beside it does, so only those are read again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LyricStamp([Option<(u64, SystemTime)>; 2]);

pub fn lyric_stamp(song: &Path) -> LyricStamp {
    let of = |path: &Path| {
        let found = fs::metadata(path).ok()?;
        Some((found.len(), found.modified().ok()?))
    };
    LyricStamp([of(song), of(&song.with_extension("lrc"))])
}
