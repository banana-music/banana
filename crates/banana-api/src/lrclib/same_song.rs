//! Whether a search hit is the song that plays, and not another version of it or another song of the same name. When in
//! doubt it is not. Titles are compared without case, accents and punctuation. What a title has in brackets or after a dash
//! has to be on both sides, whatever it says, so a live take, a remix or a cover never gets another version's words. Only
//! notes that say nothing about the version are left out: a named guest, a remaster, a producer, "Official Video".

use icu_normalizer::{ComposingNormalizerBorrowed, DecomposingNormalizerBorrowed};
use std::collections::BTreeSet;

/// How far the lengths may be apart, in seconds. LRCLIB allows the same for its exact lookup.
const LENGTH_SLACK: f64 = 2.0;

/// The names of a song, taken apart. Never printed.
pub(super) struct Names {
    title: Title,
    /// The artists and guests, wherever they are named.
    people: BTreeSet<String>,
    first: String,
    album: String,
    /// The words for another version, such as "live", in the title or the album's name.
    versions: BTreeSet<&'static str>,
    /// The title says "with" somebody, which mostly marks another version of a song.
    with: bool,
}

struct Title {
    /// All of it, with brackets and dashes.
    whole: String,
    /// What is before the first bracket or dash.
    base: String,
    /// The notes that have to be on both sides.
    notes: BTreeSet<String>,
    guests: Vec<String>,
    with: bool,
}

/// How well a hit fits. A greater one fits better.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub(super) struct Fit {
    pub(super) same_people: bool,
    same_album: bool,
    closeness: f64,
}

impl Names {
    /// None when the title or the artist is only punctuation: nothing can be compared then.
    pub(super) fn new(title: &str, artist: &str, album: Option<&str>) -> Option<Self> {
        let album = album.unwrap_or_default();
        let mut versions = versions_in(title);
        versions.extend(versions_in(album));
        let title = Title::new(title);
        let mut credited = people_in(artist).into_iter();
        let first = credited.next()?;
        let people = credited
            .chain(title.guests.iter().cloned())
            .chain([first.clone()])
            .collect();
        (!title.base.is_empty()).then(|| Self {
            with: title.with,
            title,
            people,
            first,
            album: album_name(album),
            versions,
        })
    }

    /// A name has Japanese letters in it.
    pub(super) fn japanese(&self) -> bool {
        self.title.whole.chars().any(is_kana)
            || self.album.chars().any(is_kana)
            || self.people.iter().any(|name| name.chars().any(is_kana))
    }

    /// What LRCLIB is asked for: the title with only the notes that count, and the first artist.
    pub(super) fn query(&self) -> (String, &str) {
        let mut title = self.title.base.clone();
        for note in &self.title.notes {
            title.push(' ');
            title.push_str(note);
        }
        (title, &self.first)
    }

    /// `other` is the hit, `apart` the seconds between the two lengths.
    pub(super) fn fit(&self, other: &Self, apart: f64) -> Option<Fit> {
        let same_title = self.title.whole == other.title.whole
            || (self.title.base == other.title.base && self.title.notes == other.title.notes);
        let same_people = self.people == other.people;
        let same_album = albums_agree(&self.album, &other.album);
        // A guest named on one side only is often a careless tag, but it can be a version with another verse. The album
        // settles it.
        let nearly_same_people = same_album
            && !self.with
            && !other.with
            && other.people.contains(&self.first)
            && (self.people.is_subset(&other.people) || other.people.is_subset(&self.people));
        // A NaN fails this too.
        let close = apart.abs() <= LENGTH_SLACK;
        (same_title
            && (same_people || nearly_same_people)
            && self.versions == other.versions
            && close)
            .then(|| Fit {
                same_people,
                same_album,
                closeness: -apart.abs(),
            })
    }
}

impl Title {
    fn new(title: &str) -> Self {
        let (base, notes) = split_notes(title);
        let mut guests = Vec::new();
        let mut with = false;
        let mut kept = BTreeSet::new();
        // "Song feat. Guest" without brackets.
        let base = match find_guest_word(&base) {
            Some((at, rest)) => {
                guests.extend(people_in(&base[rest..]));
                base[..at].to_owned()
            }
            None => base,
        };
        for note in notes {
            let folded = fold(&note);
            if let Some((word, names)) = guests_in(&note) {
                guests.extend(people_in(names));
                with |= word == "with";
            } else if !says_nothing(&folded) && !PLAIN_VERSIONS.contains(&folded.as_str()) {
                kept.insert(folded);
            }
        }
        Self {
            whole: fold(title),
            base: fold(&base),
            notes: kept,
            guests,
            with,
        }
    }
}

pub(super) fn is_kana(c: char) -> bool {
    matches!(c, '\u{3041}'..='\u{309f}' | '\u{30a1}'..='\u{30fa}')
}

pub(super) fn is_hangul(c: char) -> bool {
    matches!(c, '\u{1100}'..='\u{11ff}' | '\u{ac00}'..='\u{d7a3}')
}

/// Lower case, without accents, apostrophes and punctuation, with single spaces.
fn fold(text: &str) -> String {
    let lower = text.to_lowercase();
    let plain = DecomposingNormalizerBorrowed::new_nfkd().normalize(&lower);
    let mut out = String::with_capacity(plain.len());
    for c in plain.chars() {
        match c {
            // Accents of Latin, Greek and Cyrillic letters. The marks of other scripts make another letter.
            '\u{300}'..='\u{36f}' | '\'' | '’' | '‘' | '`' => {}
            'ß' => out.push_str("ss"),
            '\u{3099}' | '\u{309a}' => out.push(c),
            c if c.is_alphanumeric() => out.push(c),
            _ => {
                if !out.is_empty() && !out.ends_with(' ') {
                    out.push(' ');
                }
            }
        }
    }
    out.truncate(out.trim_end().len());
    // Japanese and Korean letters are put together again: LRCLIB finds nothing for a title with them taken apart.
    ComposingNormalizerBorrowed::new_nfc()
        .normalize(&out)
        .into_owned()
}

/// The title before its first bracket or dash, and each part in brackets or after a dash.
fn split_notes(title: &str) -> (String, Vec<String>) {
    let mut base = String::new();
    let mut notes = Vec::new();
    let mut note = String::new();
    let mut depth = 0usize;
    for c in title.chars() {
        match c {
            '(' | '[' | '{' | '（' | '［' | '【' => {
                if depth > 0 {
                    note.push(' ');
                }
                depth += 1;
            }
            ')' | ']' | '}' | '）' | '］' | '】' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    notes.push(std::mem::take(&mut note));
                    base.push(' ');
                }
            }
            c if depth > 0 => note.push(c),
            c => base.push(c),
        }
    }
    // A bracket that is never closed.
    notes.push(note);
    let dashed = base.replace(" – ", " - ").replace(" — ", " - ");
    let mut parts = dashed.split(" - ").map(str::to_owned);
    let base = parts.next().unwrap_or_default();
    notes.extend(parts);
    notes.retain(|note| !fold(note).is_empty());
    (base, notes)
}

/// The words between two artists, folded.
const JOINING: [&str; 14] = [
    "feat",
    "ft",
    "featuring",
    "with",
    "and",
    "x",
    "vs",
    "e",
    "y",
    "et",
    "und",
    "con",
    "com",
    "mit",
];

/// The artists of a credit, folded, in their order.
fn people_in(credit: &str) -> Vec<String> {
    let mut people = Vec::new();
    for part in credit.split([',', '，', '&', '＆', ';', '/', '、', '+', '×', '|']) {
        let mut name = String::new();
        for word in part.split_whitespace() {
            if JOINING.contains(&fold(word).as_str()) {
                people.push(std::mem::take(&mut name));
            } else {
                name.push(' ');
                name.push_str(word);
            }
        }
        people.push(name);
    }
    people
        .iter()
        .map(|name| fold(name))
        .filter(|name| !name.is_empty())
        .collect()
}

/// The guests of a note such as "feat. Somebody", with the word before them. "Part 2" is not one, "part. Somebody" is.
fn guests_in(note: &str) -> Option<(&'static str, &str)> {
    let note = note.trim_start();
    let (word, rest) = note.split_at(note.find([' ', '.', ':'])?);
    let names = rest.trim_start_matches([' ', '.', ':']);
    let word = match fold(word).as_str() {
        "feat" | "ft" | "featuring" | "participacao" => "feat",
        "part" if rest.starts_with('.') && !starts_with_number(names) => "feat",
        "with" => "with",
        _ => return None,
    };
    let names = names.strip_prefix("especial ").unwrap_or(names);
    (!names.is_empty()).then_some((word, names))
}

fn starts_with_number(text: &str) -> bool {
    fold(text).split(' ').next().is_some_and(|word| {
        word.chars().all(|c| c.is_ascii_digit()) || word.chars().all(|c| "ivx".contains(c))
    })
}

/// Where "feat." starts in a title that names a guest without brackets, and where the guest's name does.
fn find_guest_word(base: &str) -> Option<(usize, usize)> {
    let mut at = 0;
    for word in base.split_inclusive(' ') {
        let next = at + word.len();
        if at > 0 && matches!(fold(word).as_str(), "feat" | "ft" | "featuring") {
            return Some((at, next));
        }
        at = next;
    }
    None
}

/// True for a folded note that says nothing about which version it is.
fn says_nothing(note: &str) -> bool {
    const REMASTER: [&str; 6] = [
        "remaster",
        "remastered",
        "remasterizado",
        "remasterizada",
        "remasterise",
        "remasterisee",
    ];
    const BESIDE_REMASTER: [&str; 4] = ["version", "versao", "digital", "digitally"];
    /// What an upload is called.
    const UPLOAD: [&str; 22] = [
        "official",
        "oficial",
        "officiel",
        "officielle",
        "offizielles",
        "music",
        "lyric",
        "lyrics",
        "letra",
        "video",
        "audio",
        "clipe",
        "clip",
        "videoclipe",
        "videoclip",
        "visualizer",
        "visualiser",
        "hd",
        "hq",
        "4k",
        "mv",
        "explicit",
    ];
    let words: Vec<&str> = note.split(' ').collect();
    let year = |word: &str| word.len() == 4 && word.chars().all(|c| c.is_ascii_digit());
    let remaster = words.iter().any(|word| REMASTER.contains(word))
        && words
            .iter()
            .all(|word| REMASTER.contains(word) || BESIDE_REMASTER.contains(word) || year(word));
    let producer = words.len() > 1 && matches!(words[0], "prod" | "produced");
    remaster || producer || words.iter().all(|word| UPLOAD.contains(word))
}

/// Folded notes that say no more than [`versions_in`] reads from them. They are compared there, because one side often
/// says it in the title and the other in the album's name.
const PLAIN_VERSIONS: [&str; 11] = [
    "live",
    "live version",
    "ao vivo",
    "en vivo",
    "en directo",
    "dal vivo",
    "acoustic",
    "acoustic version",
    "acustico",
    "versao acustica",
    "version acustica",
];

/// The words for another version than the studio one, each under one name for all languages.
fn versions_in(name: &str) -> BTreeSet<&'static str> {
    let name = fold(name);
    let mut found: BTreeSet<&'static str> =
        name.split(' ')
            .filter_map(|word| {
                Some(match word {
                    "live" | "vivo" | "directo" | "unplugged" | "concert" | "concierto"
                    | "konzert" => "live",
                    "acoustic" | "acustico" | "acustica" | "acoustique" | "akustik" | "piano" => {
                        "acoustic"
                    }
                    "session" | "sessions" => "session",
                    "remix" | "remixes" | "remixed" | "mashup" | "bootleg" => "remix",
                    "sped" | "slowed" | "nightcore" | "reverb" => "speed",
                    "karaoke" | "instrumental" | "instrumentals" | "playback" => "karaoke",
                    "cover" | "covers" | "tribute" | "tributo" => "cover",
                    "demo" | "demos" => "demo",
                    _ => return None,
                })
            })
            .collect();
    for (words, version) in [
        ("ライブ", "live"),
        ("ライヴ", "live"),
        ("라이브", "live"),
        ("カラオケ", "karaoke"),
        ("노래방", "karaoke"),
        ("リミックス", "remix"),
        ("리믹스", "remix"),
    ] {
        if name.contains(&fold(words)) {
            found.insert(version);
        }
    }
    found
}

/// The album's name without "(Deluxe)", " - Single" and the like. Empty when there is none.
fn album_name(album: &str) -> String {
    let base = fold(&split_notes(album).0);
    match base.as_str() {
        "null" | "unknown" | "unknown album" => String::new(),
        _ => base,
    }
}

/// The same name, or one of two words and more that the other goes on from, such as "vol. 1".
fn albums_agree(a: &str, b: &str) -> bool {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    !short.is_empty()
        && long
            .strip_prefix(short)
            .is_some_and(|rest| rest.is_empty() || (rest.starts_with(' ') && short.contains(' ')))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names((title, artist, album): (&str, &str, &str)) -> Names {
        Names::new(title, artist, Some(album)).expect("names")
    }

    fn fits(ours: (&str, &str, &str), hit: (&str, &str, &str)) -> bool {
        let there = names(ours).fit(&names(hit), 0.0).is_some();
        assert_eq!(
            there,
            names(hit).fit(&names(ours), 0.0).is_some(),
            "{ours:?} {hit:?}"
        );
        there
    }

    #[test]
    fn spelling_and_careless_tags_do_not_matter() {
        for (ours, hit) in [
            (
                ("Canção Dócil", "Zé Bule", ""),
                ("cancao docil", "ZE BULE", ""),
            ),
            (("Don't Boil", "Kettle", ""), ("Don’t Boil!", "Kettle", "")),
            (("湯気", "やかん", ""), ("湯気", "やかん", "")),
            // The guest is in the title here and in the credit there.
            (
                ("Steam (feat. Pot)", "Kettle", ""),
                ("Steam", "Kettle; Pot", ""),
            ),
            (
                ("Steam feat. Pot", "Kettle", ""),
                ("Steam [ft. Pot]", "Kettle", ""),
            ),
            (
                ("Vapor (part. Panela)", "Bule", ""),
                ("Vapor", "Bule e Panela", ""),
            ),
            (
                ("Steam", "MC Kettle, DJ Pot & Pan", ""),
                ("Steam", "DJ Pot, Pan, MC Kettle", ""),
            ),
            (
                ("Steam (Remastered 2011)", "Kettle", ""),
                ("Steam", "Kettle", ""),
            ),
            (
                ("Steam - 2011 Remaster", "Kettle", ""),
                ("Steam", "Kettle", ""),
            ),
            (
                ("Steam (Official Video)", "Kettle", ""),
                ("Steam", "Kettle", ""),
            ),
            (("Steam (prod. Pot)", "Kettle", ""), ("Steam", "Kettle", "")),
            // Live is said in the title here and by the album there.
            (
                ("Vapor (Ao Vivo)", "Bule", "Vapor - Single"),
                ("Vapor", "Bule", "Ao Vivo na Cozinha"),
            ),
            (
                ("Vapor - Ao Vivo", "Bule", ""),
                ("Vapor (Live)", "Bule", ""),
            ),
        ] {
            assert!(fits(ours, hit), "{ours:?} {hit:?}");
        }
    }

    #[test]
    fn another_version_never_fits() {
        let studio = ("Steam", "Kettle", "Kitchen");
        for note in [
            "Live",
            "Ao Vivo",
            "Ao Vivo em Recife",
            "Live at the Sink",
            "En Vivo",
            "Remix",
            "Pot Remix",
            "Sped Up",
            "Slowed + Reverb",
            "Acoustic",
            "Acústico",
            "Cover",
            "Karaoke Version",
            "Instrumental",
            "Demo",
            "Radio Edit",
            "Extended Mix",
            "Kettle's Version",
            "Clean",
            "Part 2",
            "Part. II",
            "Pt. 2",
            "Interlude",
            "Español",
            "From the Vault",
            "Remastered Live",
            "Official Remix",
            "2011",
            "With Strings",
        ] {
            for title in [
                format!("Steam ({note})"),
                format!("Steam - {note}"),
                format!("Steam [{note}"),
            ] {
                assert!(!fits(studio, (&title, "Kettle", "Pans")), "{title}");
            }
        }
        // A whole live or tribute album says it only in its name.
        for album in [
            "Ao Vivo na Cozinha",
            "Live in Rio",
            "Acústico",
            "A Tribute to Kettle",
            "台所ライブ",
            "주방 라이브",
        ] {
            assert!(!fits(studio, ("Steam", "Kettle", album)), "{album}");
        }
        assert!(!fits(
            ("Steam (Pot Remix)", "Kettle", ""),
            ("Steam (Pan Remix)", "Kettle", "")
        ));
        assert!(!fits(
            ("Vapor (Ao Vivo em Recife)", "Bule", ""),
            ("Vapor (Ao Vivo em Natal)", "Bule", "")
        ));
    }

    #[test]
    fn another_song_or_artist_never_fits() {
        let ours = ("Steam", "Kettle & Pot", "Kitchen");
        assert!(!fits(ours, ("Steam Engine", "Kettle & Pot", "Kitchen")));
        assert!(!fits(ours, ("Steam", "Teapot", "Kitchen")));
        // Two duos that share a name, and an artist whose name contains the other's.
        assert!(!fits(ours, ("Steam", "Kettle & Pan", "Kitchen")));
        assert!(!fits(
            ("Steam", "Kettle", "Kitchen"),
            ("Steam", "Kettle Boys", "Kitchen")
        ));
        // Marks that make another letter in Japanese.
        assert!(!fits(("がき", "やかん", ""), ("かき", "やかん", "")));
        assert!(names(ours).fit(&names(ours), 2.0).is_some());
        for apart in [2.1, -3.0, f64::NAN, f64::INFINITY] {
            assert!(names(ours).fit(&names(ours), apart).is_none());
        }
    }

    #[test]
    fn a_guest_named_on_one_side_only_needs_the_same_album() {
        let ours = ("Steam (feat. Pot)", "Kettle", "Kitchen - EP");
        assert!(fits(ours, ("Steam", "Kettle", "Kitchen (Deluxe)")));
        assert!(!fits(ours, ("Steam", "Kettle", "Steam - Single")));
        assert!(!fits(ours, ("Steam", "Kettle", "")));
        // "With" marks a version of its own, whatever the album.
        assert!(!fits(
            ("Steam (with Pot)", "Kettle", "Kitchen"),
            ("Steam", "Kettle", "Kitchen")
        ));
        assert!(fits(
            ("Steam (with Pot)", "Kettle", "Kitchen"),
            ("Steam", "Kettle, Pot", "Kitchen")
        ));
    }

    #[test]
    fn a_name_of_punctuation_only_is_not_searched_for() {
        assert!(Names::new("???", "Kettle", None).is_none());
        assert!(Names::new("(Steam)", "Kettle", None).is_none());
        assert!(Names::new("Steam", "***", None).is_none());
    }

    #[test]
    fn the_query_keeps_the_notes_that_count() {
        let query = |title: &str, artist: &str| {
            let names = Names::new(title, artist, None).expect("names");
            let (title, artist) = names.query();
            (title, artist.to_owned())
        };
        assert_eq!(
            query(
                "Vapor (part. Panela) - Ao Vivo em Recife",
                "MC Bule, DJ Panela & Pão"
            ),
            ("vapor ao vivo em recife".into(), "mc bule".into())
        );
        // Composed letters stay composed.
        for name in ["\u{30d6}\u{30fc}\u{30ac}", "\u{c8fc}\u{c804}\u{c790}"] {
            assert_eq!(query(name, name), (name.into(), name.into()));
        }
    }
}
