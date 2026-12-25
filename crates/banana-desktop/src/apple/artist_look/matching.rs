//! Whether an Apple Music artist is the Spotify or SoundCloud artist the page shows. Pure, so every rule is tested.
//!
//! The name must be the same, and songs that both services list must be the same songs. When that is not clear, the
//! answer is no: a page that looks as it does today is better than another artist's face on it. SoundCloud lets anybody
//! take a name and upload the artist's songs, so there only an account SoundCloud itself checked can match.

use banana_ipc::{ArtistLookAsk, LookSource};

/// Songs whose lengths differ by more than this are not the same recording.
const SAME_LENGTH_MS: u32 = 4_000;
/// At least this many songs of the page must be on Apple too. A page that lists fewer never matches.
pub const MIN_SHARED: usize = 2;
/// With two Apple artists of the name, one must share this many more songs than the other.
const CLEAR_LEAD: usize = 2;

/// One Apple Music artist that search found under the name, with its top songs.
#[derive(Debug)]
pub struct Candidate<'a> {
    pub name: &'a str,
    /// Title and length of each top song.
    pub songs: Vec<(&'a str, Option<u32>)>,
}

/// A song's title in lower case, with marks, punctuation and anything after a bracket or a ` - ` (feat., Remastered, Live)
/// left out, so that "Summertime Sadness (Remastered)" and "Summertime sadness" are the same.
pub fn plain(text: &str) -> String {
    let lower = text.to_lowercase();
    let cut = [" (", " [", " - ", " – ", " feat. ", " ft. ", " featuring "]
        .iter()
        .filter_map(|mark| lower.find(mark))
        .min()
        .unwrap_or(lower.len());
    letters(&lower[..cut])
}

/// Letters and digits in lower case without accents, `&` as "and", and one space for everything between them.
fn letters(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.to_lowercase().replace('&', " and ").chars() {
        let c = fold(c);
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.ends_with(' ') && !out.is_empty() {
            out.push(' ');
        }
    }
    out.trim_end().to_owned()
}

/// The letter without its accent, for the accents names and titles of these services often differ in.
fn fold(c: char) -> char {
    match c {
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        'ý' | 'ÿ' => 'y',
        other => other,
    }
}

/// The names are the same but for case, accents and punctuation. Nothing is cut off, unlike in a title: "Taylor Swift
/// (Tribute)" is somebody else.
pub fn same_name(a: &str, b: &str) -> bool {
    let (a, b) = (letters(a), letters(b));
    !a.is_empty() && a == b
}

/// A title without the artist's own name in front, as SoundCloud uploads have it ("Lana Del Rey - West Coast").
fn own_title<'a>(title: &'a str, artist: &str) -> &'a str {
    match title.split_once(" - ") {
        Some((before, after)) if same_name(before, artist) => after,
        _ => title,
    }
}

/// How many songs of the page are among the candidate's: the same title and about the same length. A song without a length
/// doesn't count, since many artists have an "Intro" or a "Home".
fn shared(ask: &ArtistLookAsk, candidate: &Candidate<'_>) -> usize {
    let theirs: Vec<(String, Option<u32>)> = candidate
        .songs
        .iter()
        .map(|(title, ms)| (plain(title), *ms))
        .collect();
    let mut seen: Vec<String> = Vec::new();
    ask.songs
        .iter()
        .filter(|song| {
            // On Spotify a " - " starts a version instead: "Black Sabbath - 2009 Remaster" is the song "Black Sabbath".
            let title = plain(match ask.source {
                LookSource::SoundCloud => own_title(&song.title, &ask.name),
                LookSource::Spotify => &song.title,
            });
            if title.is_empty() || seen.contains(&title) {
                return false;
            }
            let hit = theirs.iter().any(|(other, ms)| {
                *other == title
                    && song
                        .duration_ms
                        .zip(*ms)
                        .is_some_and(|(a, b)| a.abs_diff(b) <= SAME_LENGTH_MS)
            });
            seen.push(title);
            hit
        })
        .count()
}

/// Which of `candidates` is the page's artist, or `None` when no one clearly is.
pub fn pick(ask: &ArtistLookAsk, candidates: &[Candidate<'_>]) -> Option<usize> {
    if ask.source == LookSource::SoundCloud && !ask.verified {
        return None;
    }
    let mut scored: Vec<(usize, usize)> = candidates
        .iter()
        .enumerate()
        .filter(|(_, candidate)| same_name(&ask.name, candidate.name))
        .map(|(at, candidate)| (shared(ask, candidate), at))
        .filter(|(count, _)| *count >= MIN_SHARED)
        .collect();
    scored.sort_by_key(|b| std::cmp::Reverse(b.0));
    match scored.as_slice() {
        [] => None,
        [(_, only)] => Some(*only),
        [(first, at), (second, _), ..] => (first - second >= CLEAR_LEAD).then_some(*at),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use banana_ipc::LookSong;

    fn ask(
        source: LookSource,
        verified: bool,
        name: &str,
        songs: &[(&str, Option<u32>)],
    ) -> ArtistLookAsk {
        ArtistLookAsk {
            source,
            artist: match source {
                LookSource::Spotify => "spotify:artist:00FQb4jTyendYWaN8pK0wa".into(),
                LookSource::SoundCloud => "https://soundcloud.com/made-up".into(),
            },
            name: name.into(),
            songs: songs
                .iter()
                .map(|(title, ms)| LookSong {
                    title: (*title).into(),
                    duration_ms: *ms,
                })
                .collect(),
            verified,
        }
    }

    #[test]
    fn titles_and_names_compare_without_case_marks_or_versions() {
        assert_eq!(
            plain("Summertime Sadness (Remastered 2023)"),
            "summertime sadness"
        );
        assert_eq!(plain("Envolver - Live"), "envolver");
        assert_eq!(plain("Coração  Partido!"), "coracao partido");
        assert_eq!(plain("Simon & Garfunkel"), "simon and garfunkel");
        assert!(same_name("Marina Sena", "MARINA SENA"));
        assert!(!same_name("Anitta", "Anittaa"));
        assert!(!same_name("", ""));
        assert!(same_name("Beyoncé", "Beyonce"));
        assert!(same_name("Simon & Garfunkel", "Simon and Garfunkel"));
        for other in [
            "Taylor Swift (Tribute)",
            "Taylor Swift - Covers",
            "Taylor Swift feat. Somebody",
            "Taylor Swift [Karaoke]",
        ] {
            assert!(!same_name(other, "Taylor Swift"), "{other}");
        }
    }

    #[test]
    fn the_right_artist_shares_songs_and_a_stranger_of_the_name_does_not() {
        let spotify = ask(
            LookSource::Spotify,
            false,
            "Lana Del Rey",
            &[
                ("Summertime Sadness", Some(265_000)),
                ("Video Games", Some(281_000)),
                ("Young and Beautiful", Some(200_000)),
            ],
        );
        let real = Candidate {
            name: "Lana Del Rey",
            songs: vec![
                ("Video Games", Some(281_000)),
                ("Summertime Sadness", Some(264_000)),
            ],
        };
        let namesake = Candidate {
            name: "Lana Del Rey",
            songs: vec![("Another Song", Some(200_000))],
        };
        assert_eq!(pick(&spotify, &[namesake, real]), Some(1));
        // One shared song is not enough when the page lists more.
        let thin = Candidate {
            name: "Lana Del Rey",
            songs: vec![("Video Games", Some(281_000))],
        };
        assert_eq!(pick(&spotify, &[thin]), None);
        // The same title at another length is another recording.
        let cover = Candidate {
            name: "Lana Del Rey",
            songs: vec![
                ("Summertime Sadness", Some(180_000)),
                ("Video Games", Some(281_000)),
            ],
        };
        assert_eq!(pick(&spotify, &[cover]), None);
        // Titles alone say too little.
        let lengthless = Candidate {
            name: "Lana Del Rey",
            songs: vec![("Summertime Sadness", None), ("Video Games", None)],
        };
        assert_eq!(pick(&spotify, &[lengthless]), None);
    }

    #[test]
    fn the_artist_s_name_in_front_of_a_title_is_not_the_title() {
        let page = ask(
            LookSource::SoundCloud,
            true,
            "Lana Del Rey",
            &[
                ("Lana Del Rey - West Coast", Some(256_000)),
                ("LANA DEL REY - Ride", Some(289_000)),
            ],
        );
        let real = || Candidate {
            name: "Lana Del Rey",
            songs: vec![("West Coast", Some(256_760)), ("Ride", Some(289_080))],
        };
        assert_eq!(pick(&page, &[real()]), Some(0));
        // On Spotify what follows a " - " is a version, also of a song named after its artist.
        let remaster = ask(
            LookSource::Spotify,
            false,
            "Black Sabbath",
            &[
                ("Black Sabbath - 2009 Remaster", Some(380_000)),
                ("Paranoid - 2009 Remaster", Some(168_000)),
            ],
        );
        let sabbath = Candidate {
            name: "Black Sabbath",
            songs: vec![
                ("Black Sabbath", Some(380_000)),
                ("Paranoid", Some(168_000)),
            ],
        };
        assert_eq!(pick(&remaster, &[sabbath]), Some(0));
        // Songs that share only the name in front are no shared songs.
        let others = ask(
            LookSource::SoundCloud,
            true,
            "Lana Del Rey",
            &[
                ("Lana Del Rey - Some Remix", Some(200_000)),
                ("Lana Del Rey - Another", Some(200_000)),
            ],
        );
        assert_eq!(pick(&others, &[real()]), None);
        assert_eq!(
            own_title("Video Games - Remastered", "Lana Del Rey"),
            "Video Games - Remastered"
        );
    }

    #[test]
    fn a_page_with_one_song_never_matches() {
        let page = ask(
            LookSource::Spotify,
            false,
            "Taylor Swift",
            &[("Love Story", Some(235_000))],
        );
        let real = Candidate {
            name: "Taylor Swift",
            songs: vec![
                ("Love Story", Some(235_000)),
                ("Blank Space", Some(231_000)),
            ],
        };
        assert_eq!(pick(&page, &[real]), None);
        // The same title twice is still one song.
        let twice = ask(
            LookSource::Spotify,
            false,
            "Taylor Swift",
            &[
                ("Love Story", Some(200_000)),
                ("Love Story (Live)", Some(200_000)),
            ],
        );
        let real = Candidate {
            name: "Taylor Swift",
            songs: vec![
                ("Love Story", Some(200_000)),
                ("Blank Space", Some(200_000)),
            ],
        };
        assert_eq!(pick(&twice, &[real]), None);
    }

    #[test]
    fn two_artists_of_one_name_need_a_clear_lead_or_neither_is_shown() {
        let page = ask(
            LookSource::Spotify,
            false,
            "Anitta",
            &[
                ("Envolver", Some(200_000)),
                ("Girl From Rio", Some(200_000)),
                ("Downtown", Some(200_000)),
                ("Me Gusta", Some(200_000)),
            ],
        );
        let pop = Candidate {
            name: "Anitta",
            songs: vec![
                ("Envolver", Some(200_000)),
                ("Girl From Rio", Some(200_000)),
                ("Downtown", Some(200_000)),
                ("Me Gusta", Some(200_000)),
            ],
        };
        let other = Candidate {
            name: "Anitta",
            songs: vec![
                ("Envolver", Some(200_000)),
                ("Girl From Rio", Some(200_000)),
            ],
        };
        assert_eq!(pick(&page, &[other, pop]), Some(1));
        let close = Candidate {
            name: "Anitta",
            songs: vec![
                ("Envolver", Some(200_000)),
                ("Girl From Rio", Some(200_000)),
                ("Downtown", Some(200_000)),
            ],
        };
        let pop = Candidate {
            name: "Anitta",
            songs: vec![
                ("Envolver", Some(200_000)),
                ("Girl From Rio", Some(200_000)),
                ("Downtown", Some(200_000)),
                ("Me Gusta", Some(200_000)),
            ],
        };
        assert_eq!(pick(&page, &[close, pop]), None);
    }

    #[test]
    fn on_soundcloud_only_an_account_soundcloud_checked_can_match() {
        let songs = [
            ("Cruel Summer", Some(200_000)),
            ("Anti-Hero", Some(200_000)),
            ("Lover", Some(200_000)),
        ];
        let apple = || Candidate {
            name: "Taylor Swift",
            songs: vec![
                ("Cruel Summer", Some(200_000)),
                ("Anti-Hero", Some(200_000)),
                ("Lover", Some(200_000)),
            ],
        };
        // An uploader who took the name and the songs.
        assert_eq!(
            pick(
                &ask(LookSource::SoundCloud, false, "Taylor Swift", &songs),
                &[apple()]
            ),
            None
        );
        assert_eq!(
            pick(
                &ask(LookSource::SoundCloud, true, "Taylor Swift", &songs),
                &[apple()]
            ),
            Some(0)
        );
        // A page without songs says nothing about who it is.
        assert_eq!(
            pick(
                &ask(LookSource::Spotify, false, "Taylor Swift", &[]),
                &[apple()]
            ),
            None
        );
    }
}
