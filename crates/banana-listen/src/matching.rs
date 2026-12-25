//! Finding the host's song among the guest's own songs.
//!
//! Each side has its own file, so names are compared after folding case, punctuation and "feat." parts, and the lengths
//! must agree within [`LENGTH_SLACK_MS`] when both are known. Local files carry no ISRC that Banana reads today.
//!
//! A song found on another service ([`pick_recording`]) must be the same recording: the same ISRC when both have one, else
//! the same name, versions, first artist and length. A live, remix, acoustic, sped-up or cover version never stands in
//! for the studio one, nor the other way round.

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

/// A song a service found for the host's song: what it names itself.
#[derive(Clone, Copy, Debug)]
pub struct Found<'a> {
    pub title: &'a str,
    pub artist: &'a str,
    pub album: Option<&'a str>,
    pub duration_ms: Option<u32>,
    /// In [`crate::wire::isrc`]'s form, when the service gave one.
    pub isrc: Option<&'a str>,
}

/// Words in a bracket or after a dash that make another recording of a song, each with the one name it counts as.
const VERSIONS: &[(&str, &str)] = &[
    ("live", "live"),
    ("unplugged", "live"),
    ("session", "live"),
    ("sessions", "live"),
    ("concert", "live"),
    ("remix", "remix"),
    ("rmx", "remix"),
    ("mix", "remix"),
    ("rework", "remix"),
    ("bootleg", "remix"),
    ("vip", "remix"),
    ("flip", "remix"),
    ("acoustic", "acoustic"),
    ("sped", "sped up"),
    ("speed", "sped up"),
    ("nightcore", "sped up"),
    ("slowed", "slowed"),
    ("reverb", "slowed"),
    ("cover", "cover"),
    ("instrumental", "instrumental"),
    ("karaoke", "instrumental"),
    ("demo", "demo"),
    ("edit", "edit"),
    ("extended", "extended"),
    ("reprise", "reprise"),
    ("orchestral", "orchestral"),
    ("piano", "piano"),
    ("stripped", "acoustic"),
    ("rerecorded", "rerecorded"),
    ("rehearsal", "demo"),
];

/// Words in a bracket or after a dash that name the same recording: a remaster, a mono or stereo cut, a release.
const SAME: &[&str] = &[
    "remaster",
    "remastered",
    "remasterd",
    "mono",
    "stereo",
    "single",
    "album",
    "deluxe",
    "explicit",
    "clean",
    "original",
    "bonus",
    "anniversary",
    "edition",
    "feat",
    "ft",
    "featuring",
    "with",
];

/// A title cut into the song's name and the versions it names: "Tone - Live at Home" and "Tone (Live)" are both "tone"
/// with "live"; "Tone (2011 Remaster)" is "tone" alone. A bracket or dash part that names neither stays in the name.
fn title_parts(title: &str) -> (String, Vec<&'static str>) {
    let mut name = String::with_capacity(title.len());
    let mut versions = Vec::new();
    let mut take = |part: &str, name: &mut String| {
        let folded = fold(part);
        // Dance labels call the first recording the "Original Mix".
        if matches!(folded.as_str(), "original mix" | "original version") {
            return;
        }
        let words: Vec<&str> = folded.split(' ').collect();
        let named: Vec<&'static str> = words
            .iter()
            .filter_map(|word| {
                VERSIONS
                    .iter()
                    .find(|(found, _)| found == word)
                    .map(|(_, as_)| *as_)
            })
            .collect();
        if !named.is_empty() {
            versions.extend(named);
        } else if !words.iter().any(|word| SAME.contains(word)) {
            name.push(' ');
            name.push_str(&folded);
        }
    };
    // Brackets first, then " - " parts of what is left.
    let mut rest = title;
    let mut outside = String::with_capacity(title.len());
    while let Some(open) = rest.find(['(', '[']) {
        let close = if rest[open..].starts_with('(') {
            ')'
        } else {
            ']'
        };
        let Some(end) = rest[open..].find(close) else {
            break;
        };
        outside.push_str(&rest[..open]);
        take(&rest[open + 1..open + end], &mut name);
        rest = &rest[open + end + 1..];
    }
    outside.push_str(rest);
    let mut dashes = outside.split(" - ");
    let head = fold(dashes.next().unwrap_or_default());
    for part in dashes {
        take(part, &mut name);
    }
    let name = fold(&format!("{head}{name}"));
    versions.sort_unstable();
    versions.dedup();
    (name, versions)
}

/// "Artist - Title", as uploads on SoundCloud often name themselves, is "Title" when the artist is that artist.
fn without_artist_prefix<'a>(title: &'a str, artist: &str) -> &'a str {
    title
        .split_once(" - ")
        .filter(|(lead, _)| {
            let lead = first_artist(lead);
            !lead.is_empty() && lead == first_artist(artist)
        })
        .map_or(title, |(_, rest)| rest)
}

/// Which of `found` is the host's recording, or `None` when no one is surely it.
///
/// - When both have an ISRC, it decides: equal is the recording, different is another one.
/// - Otherwise the song's name, its versions (live, remix, acoustic and the like), the first artist and the length within
///   [`LENGTH_SLACK_MS`] must all agree, and both lengths must be known.
/// - Several that pass must be one recording: the same ISRC on all, or one of them on the host's album. Otherwise none.
pub fn pick_recording<'a, T>(
    wanted: &Song,
    found: impl IntoIterator<Item = (T, Found<'a>)>,
) -> Option<T> {
    let (name, versions) = title_parts(&wanted.title);
    let artist = first_artist(&wanted.artist);
    let album = wanted.album.as_deref().map(fold);
    if name.is_empty() || artist.is_empty() {
        return None;
    }
    let mut passed = Vec::new();
    for (item, song) in found {
        let same_code = wanted.isrc.as_deref().zip(song.isrc).map(|(a, b)| a == b);
        let passes = match same_code {
            Some(same) => same,
            None => {
                let title = without_artist_prefix(song.title, &wanted.artist);
                title_parts(title) == (name.clone(), versions.clone())
                    && first_artist(song.artist) == artist
                    && wanted.duration_ms.is_some()
                    && song.duration_ms.is_some()
                    && lengths_agree(wanted.duration_ms, song.duration_ms)
            }
        };
        if passes {
            passed.push((item, song));
        }
    }
    match passed.len() {
        0 => return None,
        1 => return passed.pop().map(|(item, _)| item),
        _ => {}
    }
    // One recording under several releases carries one ISRC everywhere.
    let first_code = passed[0].1.isrc;
    if first_code.is_some() && passed.iter().all(|(_, song)| song.isrc == first_code) {
        return passed.into_iter().next().map(|(item, _)| item);
    }
    let mut on_album = passed
        .into_iter()
        .filter(|(_, song)| album.is_some() && song.album.map(fold) == album);
    match (on_album.next(), on_album.next()) {
        (Some((item, _)), None) => Some(item),
        _ => None,
    }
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

    fn found<'a>(title: &'a str, artist: &'a str, ms: u32, isrc: Option<&'a str>) -> Found<'a> {
        Found {
            title,
            artist,
            album: None,
            duration_ms: Some(ms),
            isrc,
        }
    }

    #[test]
    fn another_version_never_stands_in_for_the_recording() {
        let studio = song("Tone", "Test Artist", None, Some(200_000));
        for other in [
            "Tone (Live)",
            "Tone - Live at the Arena",
            "Tone (Acoustic)",
            "Tone - Acoustic Version",
            "Tone (Remix)",
            "Tone (Someone Remix)",
            "Tone (Sped Up)",
            "Tone - sped up + reverb",
            "Tone (Slowed)",
            "Tone (Nightcore)",
            "Tone (Cover)",
            "Tone (Instrumental)",
            "Tone (Radio Edit)",
            "Tone (Extended Mix)",
            "Tone - Demo",
            "Tone [Unplugged]",
        ] {
            assert_eq!(
                pick_recording(&studio, [(1, found(other, "Test Artist", 200_000, None))]),
                None,
                "{other}"
            );
            // Nor the studio one for that version.
            let version = song(other, "Test Artist", None, Some(200_000));
            assert_eq!(
                pick_recording(&version, [(1, found("Tone", "Test Artist", 200_000, None))]),
                None,
                "{other}"
            );
        }
        // The same version on both sides, named either way, is the same.
        let live = song("Tone (Live)", "Test Artist", None, Some(200_000));
        assert_eq!(
            pick_recording(
                &live,
                [(1, found("Tone - Live", "Test Artist", 201_000, None))]
            ),
            Some(1)
        );
    }

    #[test]
    fn a_remaster_feat_part_or_an_artist_prefix_is_still_the_recording() {
        let wanted = song("Tone (feat. Someone)", "Test Artist", None, Some(200_000));
        for same in [
            "Tone",
            "Tone - 2011 Remaster",
            "Tone (Remastered)",
            "Tone [feat. Someone]",
            "Test Artist - Tone",
            "Tone (Single Version)",
            "Tone (Original Mix)",
        ] {
            assert_eq!(
                pick_recording(&wanted, [(1, found(same, "Test Artist", 201_500, None))]),
                Some(1),
                "{same}"
            );
        }
        // A bracket that names neither stays in the name: another song.
        assert_eq!(
            pick_recording(
                &wanted,
                [(1, found("Tone (Part II)", "Test Artist", 200_000, None))]
            ),
            None
        );
    }

    #[test]
    fn an_isrc_decides_when_both_have_one_and_the_length_must_be_known_otherwise() {
        let mut wanted = song("Tone", "Test Artist", None, Some(200_000));
        wanted.isrc = Some("USRC11700001".into());
        // Another code is another recording, whatever its name says.
        assert_eq!(
            pick_recording(
                &wanted,
                [(
                    1,
                    found("Tone", "Test Artist", 200_000, Some("USRC11700002"))
                )]
            ),
            None
        );
        // The same code is the recording, also under a name the service wrote its own way.
        assert_eq!(
            pick_recording(
                &wanted,
                [(
                    1,
                    found(
                        "TONE!!",
                        "Test Artist & Friend",
                        230_000,
                        Some("USRC11700001")
                    )
                )]
            ),
            Some(1)
        );
        // No code on the found song: the names and length decide, and an unknown length is no match.
        assert_eq!(
            pick_recording(&wanted, [(1, found("Tone", "Test Artist", 202_000, None))]),
            Some(1)
        );
        let mut unknown = found("Tone", "Test Artist", 0, None);
        unknown.duration_ms = None;
        assert_eq!(pick_recording(&wanted, [(1, unknown)]), None);
    }

    #[test]
    fn several_that_pass_must_be_one_recording_or_none_is_taken() {
        let wanted = song("Tone", "Test Artist", Some("Album B"), Some(200_000));
        // The album and the single of one recording: one code, so either does.
        let same = [
            (
                1,
                found("Tone", "Test Artist", 200_000, Some("USRC11700001")),
            ),
            (
                2,
                found("Tone", "Test Artist", 200_500, Some("USRC11700001")),
            ),
        ];
        assert_eq!(pick_recording(&wanted, same), Some(1));
        // Two recordings that look alike: no guess, unless one is on the host's album.
        let unsure = [
            (1, found("Tone", "Test Artist", 200_000, None)),
            (2, found("Tone", "Test Artist", 201_000, None)),
        ];
        assert_eq!(pick_recording(&wanted, unsure), None);
        let mut on_album = found("Tone", "Test Artist", 201_000, None);
        on_album.album = Some("album b");
        let decided = [
            (1, found("Tone", "Test Artist", 200_000, None)),
            (2, on_album),
        ];
        assert_eq!(pick_recording(&wanted, decided), Some(2));
    }

    #[test]
    fn folding_keeps_letters_of_every_script() {
        assert_eq!(fold("  Ça   va?! "), "ça va");
        assert_eq!(fold("東京 (Tokyo)"), "東京 tokyo");
    }
}
