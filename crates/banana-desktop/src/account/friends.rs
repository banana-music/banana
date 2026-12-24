//! Friends in the app: which friends listen to what right now, the requests that wait, and what the listener does with
//! them. Everything from the site is checked here before the page sees it, and the page draws it as text only.

use serde::Serialize;
use std::collections::VecDeque;
use std::time::Instant;

/// The site lists at most this many friends.
pub const MAX_FRIENDS: usize = 200;
/// Requests kept for the view; the site has the rest.
pub const MAX_REQUESTS: usize = 50;
/// Friend changes the page may ask for before the site has answered the first.
pub const MAX_OPS: usize = 10;

/// A friend who plays something now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Friend {
    pub handle: String,
    pub name: String,
    pub song: FriendSong,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FriendSong {
    /// The site's song id, or none for a song that isn't in its catalog.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub title: String,
    pub artist: String,
}

/// Someone who asked to be friends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Request {
    pub id: String,
    pub handle: String,
    pub name: String,
}

/// What the listener asked for, sent one at a time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    Add(String),
    Remove(String),
}

/// What the page tells the listener after a change, as a toast.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Note {
    Sent,
    Removed,
    SlowDown,
    NewAccount,
    TooManyFriends,
    Failed,
}

#[derive(Debug, Default)]
pub struct Friends {
    /// The view shows and the window is visible: only then is the list read.
    pub open: bool,
    pub list: Vec<Friend>,
    pub etag: Option<String>,
    pub incoming: Vec<Request>,
    pub next_list: Option<Instant>,
    pub next_requests: Option<Instant>,
    pub ops: VecDeque<Op>,
    /// The last note and its number, so the page shows each one once.
    pub note: Option<(u32, Note)>,
    notes: u32,
}

impl Friends {
    pub fn tell(&mut self, note: Note) {
        self.notes = self.notes.wrapping_add(1);
        self.note = Some((self.notes, note));
    }
}

/// A handle as the site makes them: 2 to 20 of `a-z 0-9 _ -`. Typed text is lowercased first.
pub fn handle(text: &str) -> Option<String> {
    let text = text.trim().trim_start_matches('@').to_ascii_lowercase();
    ((2..=20).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-'))
    .then_some(text)
}

/// A request's id from the site: 1 to 64 plain characters.
pub fn request_id(text: &str) -> bool {
    (1..=64).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Text from the site for the page: control characters go, and it's cut to `max` characters.
fn text(value: Option<&serde_json::Value>, max: usize) -> Option<String> {
    let text: String = value?
        .as_str()?
        .chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect();
    let text = text.trim().to_owned();
    (!text.is_empty()).then_some(text)
}

/// `GET /me/friends/now`, checked: at most [`MAX_FRIENDS`], each with a handle, a name and a song.
pub fn parse_now(value: &serde_json::Value) -> Vec<Friend> {
    value
        .get("friends")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|f| {
            let handle = f.get("handle").and_then(serde_json::Value::as_str).and_then(handle)?;
            let song = f.get("song")?;
            Some(Friend {
                name: text(f.get("name"), 80).unwrap_or_else(|| handle.clone()),
                handle,
                song: FriendSong {
                    id: song
                        .get("id")
                        .and_then(serde_json::Value::as_str)
                        .filter(|id| super::site_id(id))
                        .map(str::to_owned),
                    title: text(song.get("title"), 200)?,
                    artist: text(song.get("artist"), 200)?,
                },
            })
        })
        .take(MAX_FRIENDS)
        .collect()
}

/// `GET /me/friends/requests`, the incoming ones, checked.
pub fn parse_requests(value: &serde_json::Value) -> Vec<Request> {
    value
        .get("incoming")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let id = r
                .get("id")
                .and_then(serde_json::Value::as_str)
                .filter(|id| request_id(id))?
                .to_owned();
            let handle = r.get("handle").and_then(serde_json::Value::as_str).and_then(handle)?;
            Some(Request {
                id,
                name: text(r.get("name"), 80).unwrap_or_else(|| handle.clone()),
                handle,
            })
        })
        .take(MAX_REQUESTS)
        .collect()
}

/// The note for an answer to a friend change that didn't go through.
pub fn note_for(status: u16, body: &str) -> Note {
    let value: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
    let reason = value.get("reason").and_then(serde_json::Value::as_str);
    match (status, reason) {
        (429, Some("newAccount")) => Note::NewAccount,
        (429, _) => Note::SlowDown,
        (409, Some("tooManyFriends")) => Note::TooManyFriends,
        _ => Note::Failed,
    }
}
