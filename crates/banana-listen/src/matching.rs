//! Finding the host's song among the guest's own songs.
//!
//! Each side has its own file, so names are compared after folding case, punctuation and "feat." parts, and the lengths
//! must agree within [`LENGTH_SLACK_MS`] when both are known. Local files carry no ISRC that Banana reads today, and the
//! services that do (only Apple Music) are not shared in this step.

use crate::wire::Song;

/// How far two copies of a song may differ in length: encoders pad or trim the ends a little.
pub const LENGTH_SLACK_MS: u32 = 3_000;

/// One of the guest's own songs, as far as matching needs it.
#[derive(Clone, Copy, Debug)]
pub struct Candidate<'a> {
    pub title: &'a str,
    pub artist: &'a str,
    pub album: Option<&'a str>,
    pub duration_ms: Option<u32>,
}

/// Lower case letters and digits, one space between words.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for c in text.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            if space && !out.is_empty() {
                out.push(' ');
            }
            space = false;
            out.push(c);
        } else {
            space = true;
        }
    }
    out
}

/// The title without a bracketed "feat." part: "Song (feat. X)" and "Song [ft. X]" are "song".
fn fold_title(title: &str) -> String {
    let mut kept = String::with_capacity(title.len());
    let mut rest = title;
    while let Some(open) = rest.find(['(', '[']) {
        let close = if rest[open..].starts_with('(') {
            ')'
        } else {
            ']'
        };
        let Some(end) = rest[open..].find(close) else {
            break;
        };
        let inner = fold(&rest[open + 1..open + end]);
        kept.push_str(&rest[..open]);
        if !(inner.starts_with("feat ") || inner.starts_with("ft ") || inner.starts_with("with ")) {
            kept.push_str(&rest[open..=open + end]);
        }
        rest = &rest[open + end + 1..];
    }
    kept.push_str(rest);
    fold(&kept)
}

/// The first artist named: "A feat. B", "A & B", "A, B" and "A; B" all start with "a".
fn first_artist(artist: &str) -> String {
    let folded = fold(artist);
    let mut words = Vec::new();
    for word in folded.split(' ') {
        if !words.is_empty() && matches!(word, "feat" | "ft" | "featuring" | "with" | "x" | "and") {
            break;
        }
        words.push(word);
    }
    let lead = words.join(" ");
    // "&", "," and ";" were folded to spaces, so cut the original at them instead.
    let cut = artist
        .split(['&', ',', ';', '/'])
        .next()
        .map(fold)
        .unwrap_or_default();
    if !cut.is_empty() && cut.len() < lead.len() {
        cut
    } else {
        lead
    }
}

fn lengths_agree(a: Option<u32>, b: Option<u32>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.abs_diff(b) <= LENGTH_SLACK_MS,
        _ => true,
    }
}

/// The best of `songs` for `wanted`, or `None` when none is the same song. Among equals: the same album first, then the
/// closest length.
pub fn best_match<'a, T>(
    wanted: &Song,
    songs: impl IntoIterator<Item = (T, Candidate<'a>)>,
) -> Option<T> {
    let title = fold_title(&wanted.title);
    let artist = first_artist(&wanted.artist);
    let album = wanted.album.as_deref().map(fold);
    if title.is_empty() {
        return None;
    }
    let mut best: Option<((bool, u32), T)> = None;
    for (item, song) in songs {
        if fold_title(song.title) != title
            || first_artist(song.artist) != artist
            || !lengths_agree(wanted.duration_ms, song.duration_ms)
        {
            continue;
        }
        let other_album = song.album.map(fold);
        let rank = (
            album.is_some() && other_album == album,
            u32::MAX
                - wanted
                    .duration_ms
                    .zip(song.duration_ms)
                    .map_or(LENGTH_SLACK_MS, |(a, b)| a.abs_diff(b)),
        );
        if best.as_ref().is_none_or(|(kept, _)| rank > *kept) {
            best = Some((rank, item));
        }
    }
    best.map(|(_, item)| item)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(title: &str, artist: &str, album: Option<&str>, ms: Option<u32>) -> Song {
        Song::bounded(title, artist, album, ms)
    }

    fn candidate<'a>(
        title: &'a str,
        artist: &'a str,
        album: Option<&'a str>,
        ms: Option<u32>,
    ) -> Candidate<'a> {
        Candidate {
            title,
            artist,
            album,
            duration_ms: ms,
        }
    }

    #[test]
    fn names_match_across_case_punctuation_and_feat_parts() {
        let wanted = song(
            "Long Tone (feat. Someone)",
            "Test Artist feat. Someone",
            None,
            Some(600_000),
        );
        let library = [
            (1, candidate("Other", "Test Artist", None, Some(600_000))),
            (
                2,
                candidate("long tone", "TEST ARTIST", None, Some(601_500)),
            ),
        ];
        assert_eq!(best_match(&wanted, library), Some(2));
        let wanted = song("Tone", "A & B", None, None);
        assert_eq!(
            best_match(&wanted, [(9, candidate("Tone!", "a, b", None, Some(1)))]),
            Some(9)
        );
    }

    #[test]
    fn a_different_length_or_artist_is_another_song() {
        let wanted = song("Tone", "Test Artist", None, Some(200_000));
        assert_eq!(
            best_match(
                &wanted,
                [(1, candidate("Tone", "Test Artist", None, Some(210_000)))]
            ),
            None
        );
        assert_eq!(
            best_match(
                &wanted,
                [(1, candidate("Tone", "Other Artist", None, Some(200_000)))]
            ),
            None
        );
        assert_eq!(
            best_match(
                &wanted,
                [(
                    1,
                    candidate("Tone (Live)", "Test Artist", None, Some(200_000))
                )]
            ),
            None
        );
        assert_eq!(best_match::<u8>(&wanted, []), None);
    }

    #[test]
    fn the_same_album_then_the_closest_length_wins() {
        let wanted = song("Tone", "Test Artist", Some("Album B"), Some(200_000));
        let library = [
            (
                1,
                candidate("Tone", "Test Artist", Some("Album A"), Some(200_000)),
            ),
            (
                2,
                candidate("Tone", "Test Artist", Some("album b"), Some(202_000)),
            ),
            (
                3,
                candidate("Tone", "Test Artist", Some("Album B"), Some(201_000)),
            ),
        ];
        assert_eq!(best_match(&wanted, library), Some(3));
    }

    #[test]
    fn folding_keeps_letters_of_every_script() {
        assert_eq!(fold("  Ça   va?! "), "ça va");
        assert_eq!(fold("東京 (Tokyo)"), "東京 tokyo");
    }
}
