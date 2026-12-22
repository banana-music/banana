//! One lookup on LRCLIB (<https://lrclib.net/docs>): the lyrics of a song by its title, artist, album and length. No
//! search: a wrong song's lyrics are worse than none. HTTPS to that one host, no redirects, a short timeout and a size
//! cap. What comes back is untrusted and goes through the same reader as a lyrics file. The times of the words, when LRCLIB
//! has them, come in the same answer (`lyricsfile`).

use banana_core::{
    lyrics::{self, Lyrics, LyricsSource, LyricsText},
    lyricsfile,
};
use serde::Deserialize;
use std::{fmt, io::Read, time::Duration};
use ureq::Agent;

const HOST: &str = "https://lrclib.net";
/// A record holds the lyrics twice (plain and timed) and once more as YAML.
const MAX_RESPONSE_BYTES: u64 = 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(10);
/// The wait when a refusal names none, and the most a named one is believed.
const DEFAULT_WAIT: Duration = Duration::from_secs(5);
const MAX_WAIT: Duration = Duration::from_secs(60 * 60);
/// The lengths LRCLIB accepts, in seconds.
pub const DURATION_SECS: std::ops::RangeInclusive<u32> = 1..=3600;

/// What LRCLIB is told about a song. `Debug` prints none of it, so it cannot reach a log.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_secs: u32,
}

impl fmt::Debug for Song {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Song")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Found(Lyrics),
    /// LRCLIB has no lyrics for the song, or marks it as instrumental.
    Missing,
    /// Too many requests, or the server is busy: send nothing for this long.
    Wait(Duration),
    /// Offline, a timeout or an answer that makes no sense.
    Failed,
}

#[derive(Debug)]
pub struct Lrclib {
    agent: Agent,
    host: String,
}

impl Lrclib {
    pub fn new(user_agent: &str) -> Self {
        Self::at(HOST.into(), user_agent, true)
    }

    fn at(host: String, user_agent: &str, https_only: bool) -> Self {
        let agent = Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .https_only(https_only)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .max_response_header_size(16 * 1024)
            .http_status_as_error(false)
            .user_agent(user_agent)
            .build()
            .new_agent();
        Self { agent, host }
    }

    pub fn get(&self, song: &Song) -> Answer {
        let mut request = self
            .agent
            .get(format!("{}/api/get", self.host))
            .query("track_name", &song.title)
            .query("artist_name", &song.artist)
            .query("duration", song.duration_secs.to_string());
        if let Some(album) = &song.album {
            request = request.query("album_name", album);
        }
        let Ok(response) = request.call() else {
            return Answer::Failed;
        };
        match response.status().as_u16() {
            200 => {}
            404 => return Answer::Missing,
            429 | 503 => {
                let named = response
                    .headers()
                    .get("retry-after")
                    .and_then(|value| value.to_str().ok())
                    .and_then(|value| value.trim().parse().ok())
                    .map(Duration::from_secs);
                return Answer::Wait(named.unwrap_or(DEFAULT_WAIT).min(MAX_WAIT));
            }
            _ => return Answer::Failed,
        }
        let mut bytes = Vec::new();
        let read = response
            .into_body()
            .into_reader()
            .take(MAX_RESPONSE_BYTES + 1)
            .read_to_end(&mut bytes);
        if read.is_err() || bytes.len() as u64 > MAX_RESPONSE_BYTES {
            return Answer::Failed;
        }
        answer(&bytes, song.duration_secs)
    }
}

fn answer(bytes: &[u8], duration_secs: u32) -> Answer {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Record {
        #[serde(default)]
        instrumental: bool,
        plain_lyrics: Option<String>,
        synced_lyrics: Option<String>,
        // Of any type: whatever is wrong with the word times must not cost the lines.
        #[serde(default)]
        has_word_sync: serde_json::Value,
        #[serde(default)]
        lyricsfile: serde_json::Value,
    }
    let Ok(record) = serde_json::from_slice::<Record>(bytes) else {
        return Answer::Failed;
    };
    if record.instrumental {
        return Answer::Missing;
    }
    let read = |text: Option<String>| text.as_deref().and_then(lyrics::parse);
    let text = match read(record.synced_lyrics) {
        Some(LyricsText::Synced(mut lines)) => {
            if record.has_word_sync == true
                && let Some(file) = record.lyricsfile.as_str()
            {
                lyricsfile::add_words(&mut lines, file, duration_secs.saturating_mul(1_000));
            }
            Some(LyricsText::Synced(lines))
        }
        other => read(record.plain_lyrics).or(other),
    };
    text.map_or(Answer::Missing, |text| {
        Answer::Found(Lyrics {
            source: LyricsSource::Lrclib,
            text,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::Write,
        net::TcpListener,
        sync::mpsc,
        thread::{self, JoinHandle},
    };

    /// A server on this PC that gives one canned reply and hands back the request it got.
    fn serve(reply: String) -> (Lrclib, mpsc::Receiver<String>, JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let host = format!("http://{}", listener.local_addr().expect("its address"));
        let (seen, requests) = mpsc::channel();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("a client");
            let mut head = Vec::new();
            let mut chunk = [0; 1024];
            while !head.windows(4).any(|end| end == b"\r\n\r\n") {
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => head.extend_from_slice(&chunk[..read]),
                }
            }
            let _ = seen.send(String::from_utf8_lossy(&head).into_owned());
            // The client may hang up early, for example on a reply over the cap.
            let _ = stream.write_all(reply.as_bytes());
        });
        let client = Lrclib::at(host, "Banana/test (https://example.invalid)", false);
        (client, requests, server)
    }

    fn reply(status: &str, headers: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    fn song() -> Song {
        Song {
            title: "Paper & Boats".into(),
            artist: "The Test Kettles".into(),
            album: Some("Made Up Evenings".into()),
            duration_secs: 90,
        }
    }

    fn ask(response: String) -> Answer {
        let (client, _requests, server) = serve(response);
        let answer = client.get(&song());
        server.join().expect("the server");
        answer
    }

    #[test]
    fn the_request_names_the_song_and_the_app_and_nothing_else() {
        let (client, requests, server) = serve(reply("404 Not Found", "", "{}"));
        assert_eq!(client.get(&song()), Answer::Missing);
        server.join().expect("the server");
        let head = requests.recv().expect("a request");
        assert_eq!(
            head.lines().next().expect("a request line"),
            "GET /api/get?track_name=Paper%20%26%20Boats&artist_name=The%20Test%20Kettles&duration=90&album_name=Made%20Up%20Evenings HTTP/1.1"
        );
        assert!(head.contains("Banana/test (https://example.invalid)"));
        assert!(!head.to_ascii_lowercase().contains("cookie"));
        assert_eq!(format!("{:?}", song()), "Song");
    }

    #[test]
    fn timed_lyrics_are_preferred_and_instrumentals_have_none() {
        let found = ask(reply(
            "200 OK",
            "",
            r#"{"instrumental":false,"plainLyrics":"my own line","syncedLyrics":"[00:01.00] my own line","id":1}"#,
        ));
        assert!(matches!(
            found,
            Answer::Found(Lyrics {
                source: LyricsSource::Lrclib,
                text: LyricsText::Synced(_)
            })
        ));
        let plain = ask(reply(
            "200 OK",
            "",
            r#"{"plainLyrics":"my own line","syncedLyrics":null}"#,
        ));
        assert!(matches!(
            plain,
            Answer::Found(Lyrics {
                text: LyricsText::Plain(_),
                ..
            })
        ));
        let instrumental = r#"{"instrumental":true,"plainLyrics":null,"syncedLyrics":null}"#;
        assert_eq!(ask(reply("200 OK", "", instrumental)), Answer::Missing);
    }

    #[test]
    fn word_times_come_with_the_same_answer() {
        let body = |sync: bool, file: &str| {
            let file = file.replace('\n', "\\n");
            format!(
                r#"{{"syncedLyrics":"[00:01.00] my own line","hasWordSync":{sync},"lyricsfile":"{file}"}}"#
            )
        };
        let file = "lines:\n- text: my own line\n  start_ms: 1100\n  end_ms: 2000\n  words:\n  - text: 'my own '\n    start_ms: 1100\n  - text: line\n    start_ms: 1500\n";
        let words = |body: &str| match ask(reply("200 OK", "", body)) {
            Answer::Found(Lyrics {
                text: LyricsText::Synced(lines),
                ..
            }) => (lines[0].at_ms, lines[0].words.len()),
            other => panic!("expected timed lines, got {other:?}"),
        };
        assert_eq!(words(&body(true, file)), (1_100, 2));
        assert_eq!(words(&body(false, file)), (1_000, 0));
        // A file that cannot be read leaves the lines as they are.
        assert_eq!(words(&body(true, "lines: {}")), (1_000, 0));
        assert_eq!(
            words(r#"{"syncedLyrics":"[00:01.00] my own line","hasWordSync":true,"lyricsfile":7}"#),
            (1_000, 0)
        );
    }

    #[test]
    fn a_refusal_says_how_long_to_wait() {
        let limited = reply("429 Too Many Requests", "Retry-After: 7\r\n", "{}");
        assert_eq!(ask(limited), Answer::Wait(Duration::from_secs(7)));
        let busy = reply("503 Service Unavailable", "", "busy");
        assert_eq!(ask(busy), Answer::Wait(DEFAULT_WAIT));
    }

    #[test]
    fn redirects_errors_and_oversized_or_broken_answers_give_nothing() {
        let away = reply("302 Found", "Location: http://127.0.0.1:9/api/get\r\n", "");
        assert_eq!(ask(away), Answer::Failed);
        assert_eq!(
            ask(reply("500 Internal Server Error", "", "{}")),
            Answer::Failed
        );
        assert_eq!(ask(reply("200 OK", "", "<html>")), Answer::Failed);
        let huge = format!(
            r#"{{"plainLyrics":"{}"}}"#,
            "a".repeat(MAX_RESPONSE_BYTES as usize)
        );
        assert_eq!(ask(reply("200 OK", "", &huge)), Answer::Failed);
    }

    #[test]
    fn the_real_client_refuses_plain_http() {
        let client = Lrclib::at("http://127.0.0.1:9".into(), "Banana/test", true);
        assert_eq!(client.get(&song()), Answer::Failed);
    }
}
