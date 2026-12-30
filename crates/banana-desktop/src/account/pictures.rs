//! The pictures of friends. The site names one as `face:1` to `face:6`, a face the page draws itself, or by the path of
//! an uploaded one. Only a path in exactly the site's form is fetched, from Banana's own site and without the key. What
//! comes must be the small square JPEG the site makes; it stays in memory, and the page gets the local `/art/` path.

use super::{AccountMsg, Site, net};
use crate::art::{ArtKind, MemoryArt};
use crate::core_thread::CoreMsg;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};

/// The site takes pictures of at most this many bytes.
pub const MAX_BYTES: u64 = 100 * 1024;
/// Both sides of a picture, as the site makes them.
const SIDE: u16 = 256;
/// Pictures remembered: every friend's and some requests'.
const MAX_KEPT: usize = 260;
/// A picture that didn't come is asked for again after this long.
const AGAIN_AFTER: Duration = Duration::from_secs(60);
const TIMEOUT: Duration = Duration::from_secs(10);
/// How many download at once.
const THREADS: usize = 3;

enum State {
    Loading,
    Ready(String),
    Failed(Instant),
}

pub struct Pictures {
    art: Arc<MemoryArt>,
    want: mpsc::Sender<String>,
    kept: VecDeque<(String, State)>,
}

/// One of the site's six drawn faces.
fn is_face(text: &str) -> bool {
    text.strip_prefix("face:")
        .is_some_and(|n| n.len() == 1 && (b'1'..=b'6').contains(&n.as_bytes()[0]))
}

/// `/media/p/<22 of A-Z a-z 0-9 _ ->.jpg`, and nothing else.
fn is_upload(text: &str) -> bool {
    text.strip_prefix("/media/p/")
        .and_then(|rest| rest.strip_suffix(".jpg"))
        .is_some_and(|name| {
            name.len() == 22
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        })
}

/// A picture in the site's own form, or none.
pub fn site_form(text: &str) -> Option<&str> {
    (is_face(text) || is_upload(text)).then_some(text)
}

/// The `picture` of a person from the site.
pub fn of(person: Option<&serde_json::Value>) -> Option<String> {
    person?
        .get("picture")?
        .as_str()
        .and_then(site_form)
        .map(str::to_owned)
}

/// Whether `bytes` are a JPEG of 256 by 256 with an end, as the site keeps them.
pub fn is_picture(bytes: &[u8]) -> bool {
    if !bytes.starts_with(&[0xff, 0xd8]) || !bytes.ends_with(&[0xff, 0xd9]) {
        return false;
    }
    let (mut at, mut sized) = (2, false);
    while let Some(&[0xff, marker, high, low]) = bytes.get(at..at + 4) {
        let len = usize::from(u16::from_be_bytes([high, low]));
        match marker {
            0xc0..=0xc2 => {
                let side = SIDE.to_be_bytes();
                let wanted = [side[0], side[1], side[0], side[1]];
                if sized || bytes.get(at + 5..at + 9) != Some(&wanted[..]) {
                    return false;
                }
                sized = true;
            }
            // The picture's own data starts here.
            0xda => return sized,
            0xc4 | 0xdb | 0xdd | 0xe0 => {}
            _ => return false,
        }
        if len < 2 {
            return false;
        }
        at += 2 + len;
    }
    false
}

fn fetch(agent: &ureq::Agent, site: &Site, path: &str) -> Option<Vec<u8>> {
    let request = agent.get(format!("{}{path}", site.base));
    let mut response = net::proxied(agent, site, request).call().ok()?;
    if response.status().as_u16() != 200 {
        return None;
    }
    let bytes = response
        .body_mut()
        .with_config()
        .limit(MAX_BYTES)
        .read_to_vec()
        .ok()?;
    is_picture(&bytes).then_some(bytes)
}

impl Pictures {
    /// Starts the downloads. None when no thread starts: then everybody has their initial.
    pub fn start(site: Site, art: Arc<MemoryArt>, back: &mpsc::Sender<CoreMsg>) -> Option<Self> {
        let (want, asked) = mpsc::channel::<String>();
        let asked = Arc::new(Mutex::new(asked));
        let agent = net::agent(&site, TIMEOUT);
        let started = (0..THREADS)
            .filter(|_| {
                let (asked, agent, site, back) = (
                    Arc::clone(&asked),
                    agent.clone(),
                    site.clone(),
                    back.clone(),
                );
                std::thread::Builder::new()
                    .name("banana-account-pictures".into())
                    .spawn(move || {
                        loop {
                            let next = asked.lock().unwrap_or_else(PoisonError::into_inner).recv();
                            let Ok(path) = next else { break };
                            let bytes = fetch(&agent, &site, &path);
                            let message = AccountMsg::Picture(path, bytes);
                            if back.send(CoreMsg::Account(message)).is_err() {
                                break;
                            }
                        }
                    })
                    .is_ok()
            })
            .count();
        (started > 0).then(|| Self::new(art, want))
    }

    pub(super) fn new(art: Arc<MemoryArt>, want: mpsc::Sender<String>) -> Self {
        Self {
            art,
            want,
            kept: VecDeque::new(),
        }
    }

    /// What the page draws for `picture`: the face, or the local path once the picture is here. Asks for one that isn't.
    pub fn for_page(&mut self, picture: &str, now: Instant) -> Option<String> {
        if is_face(picture) {
            return Some(picture.to_owned());
        }
        if !is_upload(picture) {
            return None;
        }
        if let Some(at) = self.kept.iter().position(|(path, _)| path == picture) {
            match &self.kept[at].1 {
                State::Loading => return None,
                State::Failed(when) if now.saturating_duration_since(*when) < AGAIN_AFTER => {
                    return None;
                }
                State::Ready(path) if self.art.holds(path) => return Some(path.clone()),
                // It failed a while ago, or gave its place in memory to a cover.
                _ => {}
            }
            self.kept.remove(at);
        }
        if self.kept.len() >= MAX_KEPT {
            self.kept.pop_front();
        }
        self.kept.push_back((picture.to_owned(), State::Loading));
        let _ = self.want.send(picture.to_owned());
        None
    }

    /// A download ended.
    pub fn arrived(&mut self, picture: &str, bytes: Option<Vec<u8>>, now: Instant) {
        let Some((_, state)) = self.kept.iter_mut().find(|(path, _)| path == picture) else {
            return;
        };
        *state = match bytes {
            Some(bytes) => State::Ready(self.art.insert_cover(
                &format!("banana:{picture}"),
                ArtKind::Jpeg,
                bytes,
            )),
            None => State::Failed(now),
        };
    }
}
