//! The messages inside sealed frames: small JSON objects, each with a `t` naming it. Unknown fields or kinds, text that is
//! too long and numbers out of range are refused, and a refused message ends the link: the other side is never trusted.
//!
//! What crosses is only what the current song needs: its title, artist, album and length, whether it plays and where, and
//! for a Spotify or SoundCloud song which song it is there, so the other side's own add-on can play it. No file names or
//! paths, no library, no account names, no tokens.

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
}

/// The services whose songs the guest can play with its own account: Spotify and SoundCloud through its add-on, Apple
/// Music through its own sign-in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
}

/// 2: songs may name their Spotify or SoundCloud song. A side of version 1 would refuse that field, so the two don't pair.
pub const VERSION: u16 = 2;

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
        }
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
        Ok(Self {
            title,
            artist,
            album: album.filter(|album| !album.is_empty()),
            duration_ms: self.duration_ms,
            service,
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
        other => Ok(other),
    }
}

pub fn decode_to_host(bytes: &[u8]) -> Result<ToHost, WireError> {
    if bytes.len() > MAX_FRAME {
        return Err(WireError);
    }
    serde_json::from_slice(bytes).map_err(|_| WireError)
}

#[cfg(test)]
mod tests {
    use super::*;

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
