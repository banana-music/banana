//! The messages inside sealed frames: small JSON objects, each with a `t` naming it. Unknown fields or kinds, text that is
//! too long and numbers out of range are refused, and a refused message ends the link: the other side is never trusted.
//!
//! What crosses is only what the current song needs: its title, artist, album and length, whether it plays and where, and
//! for a Spotify, SoundCloud or Apple Music song which song it is there and its ISRC when the service gives one, so the
//! other side can play it from its own services. No file names or paths, no library, no account names, no tokens.

use serde::{Deserialize, Serialize};

/// Largest frame on the wire, sealed or plain.
pub const MAX_FRAME: usize = 4096;
/// Longest title, artist or album name taken from the other side, in characters.
pub const MAX_TEXT_CHARS: usize = 200;
/// Longest song reference on a service, in characters.
pub const MAX_SERVICE_ID_CHARS: usize = 300;
/// No song is longer than a day.
pub const MAX_POSITION_MS: u32 = 24 * 60 * 60 * 1000;

/// The song the host plays.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Song {
    pub title: String,
    pub artist: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u32>,
    /// Which song it is on a service, when it plays from Spotify or SoundCloud.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<ServiceSong>,
    /// The recording's ISRC, when the host's service gave one. Only with `service`: a song from the host's own files never
    /// has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isrc: Option<String>,
}

/// An ISRC in its one form (ISO 3901): two letters for the country, three letters or digits for the registrant, two
/// digits for the year and five for the recording, upper case, without hyphens.
pub fn isrc(text: &str) -> Option<String> {
    let code: String = text
        .chars()
        .filter(|c| *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let bytes = code.as_bytes();
    let fine = bytes.len() == 12
        && bytes[..2].iter().all(u8::is_ascii_uppercase)
        && bytes[2..5]
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        && bytes[5..].iter().all(u8::is_ascii_digit);
    fine.then_some(code)
}

/// The services whose songs the guest can play with its own account: Spotify and SoundCloud through its add-on, Apple
/// Music through its own sign-in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Service {
    Spotify,
    Soundcloud,
    Apple,
}

impl Service {
    /// The add-on source that plays it, or `apple` for Apple Music.
    pub fn source(self) -> &'static str {
        match self {
            Self::Spotify => "spotify",
            Self::Soundcloud => "soundcloud",
            Self::Apple => "apple",
        }
    }
}

/// The longest Apple Music catalogue number that crosses. Apple's are about ten digits.
pub const MAX_APPLE_ID_DIGITS: usize = 20;

/// A song on a service: `spotify:track:<22 base62>`, a SoundCloud public track permalink, or an Apple Music catalogue
/// number (digits only, never a library upload's id).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceSong {
    pub source: Service,
    pub id: String,
}

impl ServiceSong {
    /// The song, when `id` is one of `source`'s in its one accepted form.
    pub fn new(source: Service, id: &str) -> Option<Self> {
        if id.chars().count() > MAX_SERVICE_ID_CHARS {
            return None;
        }
        let fine = match source {
            Service::Spotify => id.strip_prefix("spotify:track:").is_some_and(|base62| {
                base62.len() == 22 && base62.bytes().all(|b| b.is_ascii_alphanumeric())
            }),
            Service::Soundcloud => banana_core::soundcloud::Permalink::parse(id)
                .is_ok_and(|link| !link.is_playlist() && link.as_str() == id),
            Service::Apple => {
                (1..=MAX_APPLE_ID_DIGITS).contains(&id.len())
                    && id.bytes().all(|b| b.is_ascii_digit())
                    && banana_core::ids::CatalogId::new(id).is_ok()
            }
        };
        fine.then(|| Self {
            source,
            id: id.to_owned(),
        })
    }
}

/// From host to guest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase", tag = "t")]
pub enum ToGuest {
    /// The code was right.
    Welcome {
        v: u16,
    },
    /// Song number `n` is now the host's song.
    Song {
        n: u32,
        song: Song,
    },
    /// Song number `n` is nothing the guest can play: nothing plays, or it comes from a service this step does not share.
    Nothing {
        n: u32,
    },
    /// Where song `n` is: `pos` ms at the host's time `at` (microseconds on the host's clock), playing or not.
    State {
        n: u32,
        playing: bool,
        pos: u32,
        at: u64,
    },
    /// The answer to `ping` `id`, with the host's time when it was read.
    Pong {
        id: u32,
        at: u64,
    },
    Bye,
    /// Part of the host's songs up next, numbered `rev`: `songs` are the ones from place `from` on, of `total` in all.
    /// A queue goes in as many parts as its frames need; an empty queue is one part with no songs.
    Queue {
        rev: u32,
        from: u16,
        total: u16,
        songs: Vec<QueueSong>,
    },
    /// Who may add songs and invite people, and the host's Repeat.
    Rules {
        add: Who,
        invite: Who,
        repeat: Repeat,
    },
    /// The answer to the guest's `add` `ask`: the song is in the host's queue, or why not.
    Added {
        ask: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refused: Option<Refused>,
    },
    /// Everybody in the Mash now, the host first.
    People {
        people: Vec<Person>,
    },
    /// The code for one more person that this guest asked for with `more`.
    Code {
        code: String,
    },
}

/// The most people in one Mash, the host included.
pub const MAX_PEOPLE: usize = 8;
const MAX_NAME_CHARS: usize = 60;
const MAX_HANDLE_CHARS: usize = 40;
/// An internet code (`ROOM5-SECRET`) with room to spare.
const MAX_CODE_CHARS: usize = 24;

/// Somebody in a Mash: a name to show, and for somebody with a Banana account the handle and the picture in the site's
/// form (`face:1` to `face:6` or `/media/p/<22 of A-Za-z0-9_->.jpg`). Every field is checked on both sides.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Person {
    /// `p0` for the host, `p1` and on for the guests: stays the same while that person is there.
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pic: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub host: bool,
    /// The guest this list went to: so each side knows which one is itself.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub you: bool,
}

/// A picture in the site's one form, or `None`.
pub fn site_pic(pic: &str) -> Option<&str> {
    let face = pic
        .strip_prefix("face:")
        .is_some_and(|n| matches!(n, "1" | "2" | "3" | "4" | "5" | "6"));
    let media = pic
        .strip_prefix("/media/p/")
        .and_then(|rest| rest.strip_suffix(".jpg"))
        .is_some_and(|id| {
            id.len() == 22
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        });
    (face || media).then_some(pic)
}

/// A name cut to what a Mash shows: no control characters and none that turn the writing direction, trimmed, at most 60 characters, never empty.
pub fn person_name(name: &str) -> Option<String> {
    let cleaned: String = name
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
        })
        .take(MAX_NAME_CHARS)
        .collect();
    let cleaned = cleaned.trim();
    (!cleaned.is_empty()).then(|| cleaned.to_owned())
}

/// A Banana handle: lower-case letters, digits, `_` and `-`, at most 40.
pub fn handle(text: &str) -> Option<&str> {
    (!text.is_empty()
        && text.len() <= MAX_HANDLE_CHARS
        && text
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-'))
    .then_some(text)
}

impl Person {
    /// The person with each field cleaned; a handle or picture in another form is left out. `None` without a name.
    pub fn bounded(
        place: u16,
        name: &str,
        handle_: Option<&str>,
        pic: Option<&str>,
        host: bool,
    ) -> Option<Self> {
        Some(Self {
            id: format!("p{place}"),
            name: person_name(name)?,
            handle: handle_.and_then(handle).map(str::to_owned),
            pic: pic.and_then(site_pic).map(str::to_owned),
            host,
            you: false,
        })
    }

    fn fine(&self) -> bool {
        let place_fine = self
            .id
            .strip_prefix('p')
            .and_then(|n| n.parse::<u16>().ok())
            .is_some_and(|n| n <= 256 && format!("p{n}") == self.id);
        place_fine
            && person_name(&self.name).as_deref() == Some(self.name.as_str())
            && self.handle.as_deref().is_none_or(|h| handle(h).is_some())
            && self.pic.as_deref().is_none_or(|p| site_pic(p).is_some())
    }
}

/// A code in the form the host's server gives: letters and digits around one dash.
fn code_fine(code: &str) -> bool {
    code.len() <= MAX_CODE_CHARS
        && code.split_once('-').is_some_and(|(room, secret)| {
            !room.is_empty()
                && !secret.is_empty()
                && room
                    .bytes()
                    .chain(secret.bytes())
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        })
}

/// A song up next at the host. `id` stays the same while the song waits, so the guest can tell a move from a new song;
/// `by` names the guest who added it, by the number in their `p<n>` of the people list, where somebody who left is missing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct QueueSong {
    pub id: u32,
    pub song: Song,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<u8>,
}

/// Only the host, or everybody in the Mash.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Who {
    Host,
    All,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Repeat {
    Off,
    One,
    All,
}

/// Why the host didn't take a guest's song. Nothing of the host's accounts: only what the guest can act on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Refused {
    /// Only the host adds songs now.
    HostOnly,
    /// The host has none of its services for this song.
    NotFound,
    /// This guest added as many as it may for now.
    TooMany,
}

/// From guest to host.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase", tag = "t")]
pub enum ToHost {
    /// The first sealed frame: it opens only with the right code.
    Hello {
        v: u16,
    },
    Ping {
        id: u32,
    },
    /// Whether the guest has song `n`. Why not stays with the guest: it says something of the guest's accounts.
    Have {
        n: u32,
        found: bool,
    },
    /// How far the guest was from the host, in ms, when it last measured (positive: ahead). For the host's screen.
    Off {
        n: u32,
        ms: i32,
    },
    Bye,
    /// The guest's "Add to queue": song `song`, asked as number `ask`. The host decides and answers with `added`.
    Add {
        ask: u32,
        song: Song,
    },
    /// A code for one more person, please. The host decides by its `invite` rule and answers with `code`.
    More,
    /// The guest's own name, and with a Banana account its handle and picture. Sent after the welcome and on a change.
    Me {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        handle: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pic: Option<String>,
    },
}

/// 2: songs may name their Spotify or SoundCloud song. 3: and their ISRC. 4: the host's queue, rules and Repeat, a
/// guest's songs for it, the people in the Mash, and a guest's code for one more. A side of an older version would refuse those, so the two don't pair.
pub const VERSION: u16 = 4;
/// At most this many of the host's songs up next cross.
pub const MAX_QUEUE: usize = 50;

/// The host's songs up next as `queue` parts, each one frame, the first `MAX_QUEUE` only.
pub fn queue_parts(rev: u32, songs: &[QueueSong]) -> Vec<ToGuest> {
    let songs = &songs[..songs.len().min(MAX_QUEUE)];
    let total = u16::try_from(songs.len()).unwrap_or(u16::MAX);
    let part = |from: usize, songs: Vec<QueueSong>| ToGuest::Queue {
        rev,
        from: u16::try_from(from).unwrap_or(u16::MAX),
        total,
        songs,
    };
    let mut parts = Vec::new();
    let mut from = 0;
    let mut current: Vec<QueueSong> = Vec::new();
    for song in songs {
        current.push(song.clone());
        if encode(&part(from, current.clone())).is_err() {
            let last = current.pop();
            if !current.is_empty() {
                let taken = current.len();
                parts.push(part(from, std::mem::take(&mut current)));
                from += taken;
            }
            // A song too big for a frame by itself (long names in a wide script) is left out.
            if let Some(last) = last
                && encode(&part(from, vec![last.clone()])).is_ok()
            {
                current.push(last);
            } else {
                from += 1;
            }
        }
    }
    if !current.is_empty() || parts.is_empty() {
        parts.push(part(from, current));
    }
    parts
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WireError;

fn clean(text: &str) -> Result<String, WireError> {
    if text.chars().count() > MAX_TEXT_CHARS {
        return Err(WireError);
    }
    let cleaned: String = text.chars().filter(|c| !c.is_control()).collect();
    Ok(cleaned.trim().to_owned())
}

impl Song {
    /// The song with its text cut to what Banana accepts, for sending.
    pub fn bounded(
        title: &str,
        artist: &str,
        album: Option<&str>,
        duration_ms: Option<u32>,
    ) -> Self {
        let cut = |text: &str| -> String {
            text.chars()
                .filter(|c| !c.is_control())
                .take(MAX_TEXT_CHARS)
                .collect()
        };
        Self {
            title: cut(title),
            artist: cut(artist),
            album: album.map(cut),
            duration_ms: duration_ms.filter(|ms| *ms <= MAX_POSITION_MS),
            service: None,
            isrc: None,
        }
    }

    /// The same song with its ISRC, when it names a service song and the code has the one accepted form.
    pub fn with_isrc(mut self, code: Option<&str>) -> Self {
        self.isrc = code.and_then(isrc).filter(|_| self.service.is_some());
        self
    }

    /// The same song, named on `service` as well.
    pub fn on(mut self, service: Option<ServiceSong>) -> Self {
        self.service = service;
        self
    }

    fn checked(self) -> Result<Self, WireError> {
        let title = clean(&self.title)?;
        let artist = clean(&self.artist)?;
        let album = self.album.as_deref().map(clean).transpose()?;
        if title.is_empty() || self.duration_ms.is_some_and(|ms| ms > MAX_POSITION_MS) {
            return Err(WireError);
        }
        let service = match self.service {
            Some(song) => Some(ServiceSong::new(song.source, &song.id).ok_or(WireError)?),
            None => None,
        };
        // Exactly the form `isrc` gives, and only beside a service song.
        let isrc = match self.isrc {
            Some(code) if service.is_some() && isrc(&code).as_deref() == Some(code.as_str()) => {
                Some(code)
            }
            Some(_) => return Err(WireError),
            None => None,
        };
        Ok(Self {
            title,
            artist,
            album: album.filter(|album| !album.is_empty()),
            duration_ms: self.duration_ms,
            service,
            isrc,
        })
    }
}

pub fn encode<T: Serialize>(message: &T) -> Result<Vec<u8>, WireError> {
    let bytes = serde_json::to_vec(message).map_err(|_| WireError)?;
    if bytes.len() > MAX_FRAME - crate::crypt::TAG_LEN {
        return Err(WireError);
    }
    Ok(bytes)
}

pub fn decode_to_guest(bytes: &[u8]) -> Result<ToGuest, WireError> {
    if bytes.len() > MAX_FRAME {
        return Err(WireError);
    }
    let message: ToGuest = serde_json::from_slice(bytes).map_err(|_| WireError)?;
    match message {
        ToGuest::Song { n, song } => Ok(ToGuest::Song {
            n,
            song: song.checked()?,
        }),
        ToGuest::State { pos, .. } if pos > MAX_POSITION_MS => Err(WireError),
        ToGuest::Queue {
            rev,
            from,
            total,
            songs,
        } => {
            let end = usize::from(from) + songs.len();
            if usize::from(total) > MAX_QUEUE || end > usize::from(total) {
                return Err(WireError);
            }
            let songs = songs
                .into_iter()
                .map(|queued| {
                    Ok(QueueSong {
                        song: queued.song.checked()?,
                        ..queued
                    })
                })
                .collect::<Result<_, WireError>>()?;
            Ok(ToGuest::Queue {
                rev,
                from,
                total,
                songs,
            })
        }
        // Only the host's people, each checked, the host once and first.
        ToGuest::People { people }
            if people.len() > MAX_PEOPLE
                || !people.iter().all(Person::fine)
                || people.first().is_none_or(|first| !first.host)
                || people.iter().skip(1).any(|person| person.host)
                || people.iter().filter(|person| person.you).count() > 1
                || people.iter().any(|person| person.host && person.you) =>
        {
            Err(WireError)
        }
        ToGuest::Code { code } if !code_fine(&code) => Err(WireError),
        other => Ok(other),
    }
}

pub fn decode_to_host(bytes: &[u8]) -> Result<ToHost, WireError> {
    if bytes.len() > MAX_FRAME {
        return Err(WireError);
    }
    match serde_json::from_slice(bytes).map_err(|_| WireError)? {
        ToHost::Add { ask, song } => Ok(ToHost::Add {
            ask,
            song: song.checked()?,
        }),
        // The guest's own name as the host will pass it on: cleaned, or refused when it isn't.
        ToHost::Me {
            name,
            handle: h,
            pic,
        } => {
            let fine = person_name(&name).as_deref() == Some(name.as_str())
                && h.as_deref().is_none_or(|h| handle(h).is_some())
                && pic.as_deref().is_none_or(|p| site_pic(p).is_some());
            if fine {
                Ok(ToHost::Me {
                    name,
                    handle: h,
                    pic,
                })
            } else {
                Err(WireError)
            }
        }
        other => Ok(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_codes_and_names_cross_only_in_their_checked_form() {
        let host = Person::bounded(0, " Nate\u{7}", Some("nate"), Some("face:3"), true).unwrap();
        assert_eq!(host.name, "Nate");
        let odd = Person::bounded(2, "Ana", Some("Ana!"), Some("/art/0123.jpg"), false).unwrap();
        assert_eq!(
            (odd.handle, odd.pic),
            (None, None),
            "another form is left out"
        );
        assert_eq!(Person::bounded(1, "  ", None, None, false), None);
        let guest = Person::bounded(
            1,
            "Ana",
            None,
            Some("/media/p/AAAAAAAAAAAAAAAAAAAAA_.jpg"),
            false,
        )
        .unwrap();
        let people = ToGuest::People {
            people: vec![host.clone(), guest.clone()],
        };
        let bytes = serde_json::to_vec(&people).unwrap();
        assert_eq!(decode_to_guest(&bytes).unwrap(), people);
        for bad in [
            vec![guest.clone(), host.clone()],
            vec![
                host.clone(),
                Person {
                    host: true,
                    ..guest.clone()
                },
            ],
            vec![
                host.clone(),
                Person {
                    pic: Some("https://x/y.jpg".into()),
                    ..guest.clone()
                },
            ],
            vec![
                host.clone(),
                Person {
                    id: "p01".into(),
                    ..guest.clone()
                },
            ],
            vec![host.clone(); MAX_PEOPLE + 1],
        ] {
            let bytes = serde_json::to_vec(&ToGuest::People { people: bad }).unwrap();
            assert_eq!(decode_to_guest(&bytes), Err(WireError));
        }
        for (code, fine) in [
            ("K7MQ4-XP2RT9", true),
            ("K7MQ4XP2RT9", false),
            ("k7mq4-xp2rt9", false),
            ("A-<B>", false),
        ] {
            let bytes = serde_json::to_vec(&ToGuest::Code { code: code.into() }).unwrap();
            assert_eq!(decode_to_guest(&bytes).is_ok(), fine, "{code}");
        }
        let me = |name: &str, h: Option<&str>, pic: Option<&str>| {
            serde_json::to_vec(&ToHost::Me {
                name: name.into(),
                handle: h.map(str::to_owned),
                pic: pic.map(str::to_owned),
            })
            .unwrap()
        };
        assert!(decode_to_host(&me("Ana", Some("ana"), Some("face:1"))).is_ok());
        assert!(
            decode_to_host(&me(" Ana", None, None)).is_err(),
            "not in its cleaned form"
        );
        assert!(decode_to_host(&me("Ana", None, Some("C:\\x.jpg"))).is_err());
        assert!(decode_to_host(&me(&"a".repeat(61), None, None)).is_err());
        assert_eq!(decode_to_host(br#"{"t":"more"}"#), Ok(ToHost::More));
    }

    #[test]
    fn messages_round_trip() {
        let song = ToGuest::Song {
            n: 3,
            song: Song::bounded("Tone A", "Test Artist", Some("Test Album"), Some(240_000)),
        };
        let bytes = encode(&song).unwrap();
        assert_eq!(decode_to_guest(&bytes).unwrap(), song);
        let state = ToGuest::State {
            n: 3,
            playing: true,
            pos: 1_234,
            at: 99,
        };
        assert_eq!(decode_to_guest(&encode(&state).unwrap()).unwrap(), state);
        let have = ToHost::Have { n: 3, found: false };
        assert_eq!(decode_to_host(&encode(&have).unwrap()).unwrap(), have);
        assert_eq!(
            String::from_utf8(encode(&ToHost::Ping { id: 7 }).unwrap()).unwrap(),
            r#"{"t":"ping","id":7}"#
        );
    }

    #[test]
    fn unknown_kinds_fields_and_bad_values_are_refused() {
        for bad in [
            r#"{"t":"play"}"#,
            r#"{"t":"state","n":1,"playing":true,"pos":5,"at":1,"path":"C:\\x"}"#,
            r#"{"t":"state","n":1,"playing":true,"pos":999999999,"at":1}"#,
            r#"{"t":"state","n":-1,"playing":true,"pos":5,"at":1}"#,
            r#"{"t":"song","n":1,"song":{"title":"","artist":"a"}}"#,
            r#"{"t":"song","n":1,"song":{"title":"x","artist":"a","durationMs":999999999}}"#,
            r#"{"t":"song","n":1,"song":{"title":"x","artist":"a","file":"x.flac"}}"#,
            "not json",
        ] {
            assert!(decode_to_guest(bad.as_bytes()).is_err(), "{bad}");
        }
        let long = format!(
            r#"{{"t":"song","n":1,"song":{{"title":"{}","artist":"a"}}}}"#,
            "x".repeat(MAX_TEXT_CHARS + 1)
        );
        assert!(decode_to_guest(long.as_bytes()).is_err());
        assert!(decode_to_host(br#"{"t":"hello","v":1,"name":"Nate"}"#).is_err());
        assert!(decode_to_host(&vec![b' '; MAX_FRAME + 1]).is_err());
    }

    #[test]
    fn an_isrc_crosses_only_in_its_one_form_and_only_with_a_service_song() {
        assert_eq!(isrc("us-rc1-17-00001").as_deref(), Some("USRC11700001"));
        for bad in [
            "",
            "USRC1170000",
            "USRC117000011",
            "1SRC11700001",
            "USRC1A700001",
            "US RC11700001",
        ] {
            assert_eq!(isrc(bad), None, "{bad}");
        }
        let spotify = ServiceSong::new(Service::Spotify, "spotify:track:4cOdK2wGLETKBW3PvgPWqT");
        let song = Song::bounded("Tone", "Test Artist", None, Some(200_000))
            .on(spotify)
            .with_isrc(Some("USRC11700001"));
        let message = ToGuest::Song { n: 1, song };
        assert_eq!(
            decode_to_guest(&encode(&message).unwrap()).unwrap(),
            message
        );
        // A local song never names one.
        let local =
            Song::bounded("Tone", "Test Artist", None, None).with_isrc(Some("USRC11700001"));
        assert_eq!(local.isrc, None);
        let service =
            r#""service":{"source":"spotify","id":"spotify:track:4cOdK2wGLETKBW3PvgPWqT"}"#;
        for bad in [
            r#"{"t":"song","n":1,"song":{"title":"x","artist":"a","isrc":"USRC11700001"}}"#
                .to_owned(),
            format!(
                r#"{{"t":"song","n":1,"song":{{"title":"x","artist":"a",{service},"isrc":"usrc11700001"}}}}"#
            ),
            format!(
                r#"{{"t":"song","n":1,"song":{{"title":"x","artist":"a",{service},"isrc":"US-RC1-17-00001"}}}}"#
            ),
            format!(
                r#"{{"t":"song","n":1,"song":{{"title":"x","artist":"a",{service},"isrc":7}}}}"#
            ),
        ] {
            assert!(decode_to_guest(bad.as_bytes()).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_service_song_crosses_only_in_its_one_form() {
        let spotify =
            ServiceSong::new(Service::Spotify, "spotify:track:4cOdK2wGLETKBW3PvgPWqT").unwrap();
        let soundcloud = ServiceSong::new(
            Service::Soundcloud,
            "https://soundcloud.com/some-one/a-song",
        )
        .unwrap();
        let apple = ServiceSong::new(Service::Apple, "1440857781").unwrap();
        for service in [spotify, soundcloud, apple] {
            let song = ToGuest::Song {
                n: 4,
                song: Song::bounded("Song", "Band", None, Some(200_000)).on(Some(service)),
            };
            assert_eq!(decode_to_guest(&encode(&song).unwrap()).unwrap(), song);
        }
        let long = format!(
            "https://soundcloud.com/some-one/{}",
            "a".repeat(MAX_SERVICE_ID_CHARS)
        );
        assert!(
            banana_core::soundcloud::Permalink::parse(&long).is_ok(),
            "a link SoundCloud itself takes"
        );
        assert_eq!(
            ServiceSong::new(Service::Soundcloud, &long),
            None,
            "is still too long to cross"
        );
        for (source, id) in [
            ("spotify", "spotify:track:short"),
            ("spotify", "spotify:album:4cOdK2wGLETKBW3PvgPWqT"),
            ("spotify", "spotify:track:4cOdK2wGLETKBW3PvgPW!T"),
            (
                "spotify",
                "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT",
            ),
            (
                "soundcloud",
                "https://soundcloud.com/some-one/a-song?secret_token=s-abc",
            ),
            (
                "soundcloud",
                "https://soundcloud.com/some-one/a-song/s-abcdef",
            ),
            ("soundcloud", "https://soundcloud.com/some-one/sets/a-list"),
            ("soundcloud", "https://evil.test/some-one/a-song"),
            ("soundcloud", "https://www.soundcloud.com/some-one/a-song"),
            ("apple", "i.KoJeg8VCZ5PRJ"),
            ("apple", "pl.u-123"),
            ("apple", "14408577x1"),
            ("apple", ""),
            ("apple", "123456789012345678901"),
            ("music", "1440857781"),
        ] {
            let bad = format!(
                r#"{{"t":"song","n":1,"song":{{"title":"x","artist":"a","service":{{"source":"{source}","id":"{id}"}}}}}}"#
            );
            assert!(decode_to_guest(bad.as_bytes()).is_err(), "{source} {id}");
        }
        let extra = r#"{"t":"song","n":1,"song":{"title":"x","artist":"a","service":{"source":"spotify","id":"spotify:track:4cOdK2wGLETKBW3PvgPWqT","account":"nate"}}}"#;
        assert!(
            decode_to_guest(extra.as_bytes()).is_err(),
            "nothing else rides along"
        );
        assert!(
            decode_to_host(br#"{"t":"have","n":1,"found":false,"why":"noService"}"#).is_err(),
            "no reason crosses"
        );
    }

    fn queued(n: u32, title: &str) -> QueueSong {
        let spotify = ServiceSong::new(Service::Spotify, "spotify:track:4cOdK2wGLETKBW3PvgPWqT");
        QueueSong {
            id: n,
            song: Song::bounded(title, "Band", Some("Album"), Some(200_000)).on(spotify),
            by: (n % 2 == 0).then_some(1),
        }
    }

    #[test]
    fn the_hosts_queue_crosses_in_parts_that_fit_a_frame_and_at_most_fifty_songs() {
        // Long names in a wide script: each song is big, so it takes many frames.
        let wide: Vec<QueueSong> = (0..80)
            .map(|n| queued(n, &"\u{4e2d}".repeat(MAX_TEXT_CHARS)))
            .collect();
        let parts = queue_parts(7, &wide);
        assert!(parts.len() > 1);
        let mut seen = Vec::new();
        for part in &parts {
            let bytes = encode(part).expect("each part fits a frame");
            let ToGuest::Queue {
                rev,
                from,
                total,
                songs,
            } = decode_to_guest(&bytes).unwrap()
            else {
                panic!("a queue part");
            };
            assert_eq!((rev, total), (7, 50));
            assert_eq!(usize::from(from), seen.len(), "parts follow each other");
            seen.extend(songs.into_iter().map(|song| song.id));
        }
        assert_eq!(seen, (0..50).collect::<Vec<_>>());
        // Short names: one frame. Nothing waiting: one empty part.
        let short: Vec<QueueSong> = (0..5).map(|n| queued(n, "Tone")).collect();
        assert_eq!(queue_parts(1, &short).len(), 1);
        assert_eq!(
            queue_parts(2, &[]),
            [ToGuest::Queue {
                rev: 2,
                from: 0,
                total: 0,
                songs: Vec::new()
            }]
        );
    }

    #[test]
    fn a_queue_part_out_of_bounds_and_a_bad_added_song_are_refused() {
        let song = r#"{"id":1,"song":{"title":"x","artist":"a"}}"#;
        for bad in [
            r#"{"t":"queue","rev":1,"from":0,"total":51,"songs":[]}"#.to_owned(),
            format!(r#"{{"t":"queue","rev":1,"from":50,"total":50,"songs":[{song}]}}"#),
            format!(r#"{{"t":"queue","rev":1,"from":0,"total":0,"songs":[{song}]}}"#),
            r#"{"t":"queue","rev":1,"from":0,"total":1,"songs":[{"id":1,"song":{"title":"","artist":"a"}}]}"#.to_owned(),
            r#"{"t":"queue","rev":1,"from":0,"total":1,"songs":[{"id":1,"song":{"title":"x","artist":"a"},"by":256}]}"#.to_owned(),
            r#"{"t":"queue","rev":1,"from":0,"total":1,"songs":[{"id":1,"song":{"title":"x","artist":"a"},"path":"C:\\x"}]}"#.to_owned(),
            r#"{"t":"rules","add":"anyone","invite":"host","repeat":"off"}"#.to_owned(),
            r#"{"t":"added","ask":1,"refused":"noSpotify"}"#.to_owned(),
        ] {
            assert!(decode_to_guest(bad.as_bytes()).is_err(), "{bad}");
        }
        let fine = br#"{"t":"rules","add":"all","invite":"host","repeat":"one"}"#;
        assert_eq!(
            decode_to_guest(fine).unwrap(),
            ToGuest::Rules {
                add: Who::All,
                invite: Who::Host,
                repeat: Repeat::One
            }
        );
        let add = ToHost::Add {
            ask: 3,
            song: queued(1, "Tone").song,
        };
        assert_eq!(decode_to_host(&encode(&add).unwrap()).unwrap(), add);
        for bad in [
            r#"{"t":"add","ask":1,"song":{"title":"","artist":"a"}}"#,
            r#"{"t":"add","ask":1,"song":{"title":"x","artist":"a","file":"x.flac"}}"#,
            r#"{"t":"add","ask":1,"song":{"title":"x","artist":"a"},"place":0}"#,
        ] {
            assert!(decode_to_host(bad.as_bytes()).is_err(), "{bad}");
        }
    }

    #[test]
    fn control_characters_are_dropped_from_names() {
        let bytes = br#"{"t":"song","n":1,"song":{"title":"A\u0007B","artist":" C\n"}}"#;
        let ToGuest::Song { song, .. } = decode_to_guest(bytes).unwrap() else {
            panic!("a song");
        };
        assert_eq!(song.title, "AB");
        assert_eq!(song.artist, "C");
    }

    #[test]
    fn sending_cuts_long_names_so_the_frame_fits() {
        let song = Song::bounded(&"x".repeat(5_000), "a", None, Some(u32::MAX));
        assert_eq!(song.title.chars().count(), MAX_TEXT_CHARS);
        assert_eq!(song.duration_ms, None);
        assert!(encode(&ToGuest::Song { n: 1, song }).is_ok());
    }
}
