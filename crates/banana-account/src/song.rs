//! A song as the website hears of it. Songs from the PC: title, artist, album and length, nothing else. Streamed songs may
//! add the service's public song id, so the site can link the exact song. Never a path, a file name, an account's own id
//! (such as an Apple library upload) or a link with a query.

use serde::{Deserialize, Serialize};

/// The most characters kept of a title, artist or album, as the site takes them. Longer text is cut, not refused.
pub const MAX_TEXT_CHARS: usize = 200;
/// Longer than any song: a length past this is not believed.
const MAX_LENGTH_MS: u32 = 24 * 60 * 60 * 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Pc,
    Apple,
    Spotify,
    Soundcloud,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub album: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub length_ms: Option<u32>,
    pub source: Source,
    /// The service's public song id. Never set for a song from the PC.
    #[serde(rename = "ref", skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
}

/// Plain text only: control characters go, runs of white space become one space, and the text is cut to its limit.
fn clean(text: &str) -> String {
    let mut out = String::new();
    let mut count = 0;
    for word in text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|w| !w.is_empty())
    {
        for c in (!out.is_empty())
            .then_some(' ')
            .into_iter()
            .chain(word.chars())
        {
            if count == MAX_TEXT_CHARS {
                return out;
            }
            out.push(c);
            count += 1;
        }
    }
    out
}

/// Whether `reference` is the public song id this service uses, in the one form Banana sends.
fn valid_reference(source: Source, reference: &str) -> bool {
    match source {
        Source::Pc => false,
        // Catalog ids are digits. Library uploads ("i." ids) belong to one account and never qualify.
        Source::Apple => {
            (1..=20).contains(&reference.len()) && reference.bytes().all(|b| b.is_ascii_digit())
        }
        Source::Spotify => {
            reference.len() == 22 && reference.bytes().all(|b| b.is_ascii_alphanumeric())
        }
        Source::Soundcloud => reference
            .strip_prefix("https://soundcloud.com/")
            .is_some_and(|rest| {
                let mut parts = rest.split('/');
                let segment = |part: Option<&str>| {
                    part.is_some_and(|p| {
                        (1..=100).contains(&p.len())
                            && p.bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                    })
                };
                let user = parts.next();
                let track = parts.next();
                // These are a profile's own pages, not songs.
                let page = track.is_some_and(|t| {
                    [
                        "sets",
                        "likes",
                        "reposts",
                        "tracks",
                        "albums",
                        "popular-tracks",
                        "followers",
                        "following",
                        "comments",
                    ]
                    .contains(&t)
                });
                segment(user) && segment(track) && !page && parts.next().is_none()
            }),
    }
}

impl Song {
    /// A song the site may hear of, or `None` without a title or artist. A reference that isn't the service's public song
    /// id in its exact form is left out, and so is one for a song from the PC.
    pub fn new(
        title: &str,
        artist: &str,
        album: Option<&str>,
        length_ms: Option<u32>,
        source: Source,
        reference: Option<&str>,
    ) -> Option<Self> {
        let title = clean(title);
        let artist = clean(artist);
        if title.is_empty() || artist.is_empty() {
            return None;
        }
        Some(Self {
            title,
            artist,
            album: album
                .map(clean)
                .filter(|album| album != "Unknown Album")
                .unwrap_or_default(),
            length_ms: length_ms.filter(|ms| (1..=MAX_LENGTH_MS).contains(ms)),
            source,
            reference: reference
                .filter(|r| valid_reference(source, r))
                .map(str::to_owned),
        })
    }

    /// The same checks on a song that came from the site, which is untrusted like any input.
    pub fn checked(&self) -> Option<Self> {
        Self::new(
            &self.title,
            &self.artist,
            Some(&self.album),
            self.length_ms,
            self.source,
            self.reference.as_deref(),
        )
    }

    /// One name per song for likes: the service and its id when there is one, else the folded title and first artist.
    pub fn key(&self) -> String {
        match (&self.reference, self.source) {
            (Some(reference), Source::Apple) => format!("apple:{reference}"),
            (Some(reference), Source::Spotify) => format!("spotify:{reference}"),
            (Some(reference), Source::Soundcloud) => format!("soundcloud:{reference}"),
            _ => format!(
                "song:{}\u{1f}{}",
                fold(&self.title),
                fold(first_artist(&self.artist))
            ),
        }
    }
}

/// "Artist A, Artist B" and "A feat. B" both become "Artist A".
fn first_artist(artist: &str) -> &str {
    // ASCII lowercasing keeps every byte where it was, so a place found here is a place in `artist`.
    let lower = artist.to_ascii_lowercase();
    let mut end = artist.len();
    for cut in [",", "&", ";", " feat", " ft."] {
        if let Some(at) = lower.find(cut)
            && at > 0
        {
            end = end.min(at);
        }
    }
    &artist[..end]
}

/// Case, punctuation and spacing don't matter: "Neon  Coast!" and "neon coast" fold to the same text.
pub fn fold(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out.trim_end().to_owned()
}
