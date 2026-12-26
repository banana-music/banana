//! Mash invites in the app (MASH-INVITES.md): the "open" signal with this run's invite key, which friends are online,
//! invites sent to them sealed, and invites that came, opened here and kept here until Join or Not now.
//!
//! The code inside an invite never goes to the page: the page names an invite by its id, and Join hands the code
//! straight to Listen together. Nothing here is written to disk or a log.

use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use banana_listen::invite::{self, InviteKey};
use serde::Serialize;
use zeroize::Zeroizing;

use super::friends::{Picture, exact_handle, text_of};

/// The "open" signal goes this often while Banana runs signed in with Sync on. The site answers with the invites.
pub const OPEN_EVERY: Duration = Duration::from_secs(10);
/// After the site said no (online hidden, an "Only you" page, Sync off there, or Mash switched off), it is asked again
/// this often, so a change on the site is seen.
pub const REFUSED_EVERY: Duration = Duration::from_secs(60);
/// "Not now" keeps that friend's invites away this long.
pub const NOT_NOW: Duration = Duration::from_secs(10 * 60);
/// An invite card goes by itself after this long; the site forgets it then too.
pub const SHOWN_FOR: Duration = Duration::from_secs(120);
/// Invites shown at once. One more that comes meanwhile isn't marked as seen, so it shows once a card goes, while the
/// site still repeats it.
pub const MAX_SHOWN: usize = 3;
/// Invite ids remembered, so one the site repeats isn't shown twice.
const MAX_SEEN: usize = 64;
/// Keys per friend the site may name: one per open PC.
const MAX_KEYS: usize = 3;
/// Invites waiting to be sent or taken back.
const MAX_OUT: usize = 10;
/// The longest invite id taken from the site.
const MAX_ID: usize = 64;

/// An invite that came and opened: the code stays here.
struct Came {
    id: String,
    handle: String,
    name: String,
    picture: Picture,
    code: Zeroizing<String>,
    until: Instant,
}

/// What the page may know of an invite that came.
#[derive(Serialize)]
pub struct CameStatus<'a> {
    id: &'a str,
    handle: &'a str,
    name: &'a str,
    #[serde(flatten)]
    picture: &'a Picture,
}

/// The Mash part of the page's status.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status<'a> {
    /// Friends who are online now, by handle.
    online: Vec<&'a str>,
    /// Friends invited to the Mash that waits now.
    invited: &'a [String],
    invites: Vec<CameStatus<'a>>,
}

/// A call for the site, one at a time like the others.
pub enum Call {
    Open(String),
    Close,
    Invite(String),
    TakeBack(String),
}

#[derive(Default)]
pub struct Mash {
    /// This run's key: made once, kept in memory only.
    key: Option<InviteKey>,
    pub next_open: Option<Instant>,
    /// The site was told this Banana is open, so quitting or signing out says it closed.
    pub told_open: bool,
    /// Friends online and their keys, from the last read of the list.
    online: BTreeMap<String, Vec<String>>,
    came: Vec<Came>,
    seen: VecDeque<String>,
    not_now: BTreeMap<String, Instant>,
    /// Friends to invite once the Mash that starts for them has its code.
    pub wanted: Vec<String>,
    /// Friends invited with the code of the Mash that waits now, until the site forgets the invite.
    invited: Vec<String>,
    invited_until: Option<Instant>,
    out: VecDeque<Call>,
    /// The code an invite brought, for Listen together to join with.
    join: Option<Zeroizing<String>>,
    /// The Mash pop-up shows, so the list of friends is read.
    pub popup: bool,
}

impl std::fmt::Debug for Mash {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Mash").finish_non_exhaustive()
    }
}

pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl Mash {
    /// After a sign-out everything goes, the key too, so a next account in the same run can't be linked to this one by
    /// it. The invites already shown stay shown: the site may still hold one with a code that is used up.
    pub fn reset(&mut self) {
        let seen = std::mem::take(&mut self.seen);
        *self = Self {
            seen,
            ..Self::default()
        };
    }

    /// The next call for the site, if one is due. `handle` is the signed-in person's.
    pub fn next_call(&mut self, handle: &str, now: Instant) -> Option<Call> {
        if let Some(call) = self.out.pop_front() {
            return Some(call);
        }
        if self.next_open.is_none_or(|at| at <= now) {
            // Also when nothing can be sent, so the core thread doesn't wake again at once.
            self.next_open = Some(now + OPEN_EVERY);
            if self.key.is_none() {
                self.key = InviteKey::new();
            }
            let key = self.key.as_ref()?;
            if !exact_handle(handle) {
                return None;
            }
            return Some(Call::Open(
                serde_json::json!({ "key": key.public() }).to_string(),
            ));
        }
        None
    }

    /// When the next call is due.
    pub fn due(&self, now: Instant) -> Option<Instant> {
        if !self.out.is_empty() {
            return Some(now);
        }
        Some(self.next_open.unwrap_or(now))
    }

    /// The answer to the "open" signal.
    pub fn opened(&mut self, status: u16, body: &str, me: &str, busy: bool, now: Instant) {
        match status {
            200..=299 => self.told_open = true,
            // Refused, or Mash is off on this site: nothing is kept there, and it is asked again later.
            404 | 409 => {
                self.told_open = false;
                self.next_open = Some(now + REFUSED_EVERY);
                return;
            }
            // Slow down, or the site can't be reached: the next signal in its time.
            _ => return,
        }
        let value: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
        let Some(key) = &self.key else {
            return;
        };
        self.came.retain(|c| c.until > now);
        self.not_now.retain(|_, until| *until > now);
        let wall = unix_now();
        for invite in value
            .get("invites")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .take(MAX_SHOWN * 2)
        {
            let Some(id) = invite
                .get("id")
                .and_then(serde_json::Value::as_str)
                .filter(|id| {
                    (1..=MAX_ID).contains(&id.len())
                        && id
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                })
            else {
                continue;
            };
            if self.seen.iter().any(|s| s == id) {
                continue;
            }
            // No room now: not marked as seen, so it shows once a card goes.
            if self.came.len() >= MAX_SHOWN {
                continue;
            }
            if self.seen.len() >= MAX_SEEN {
                self.seen.pop_front();
            }
            self.seen.push_back(id.to_owned());
            let from = invite.get("from");
            let Some(handle) = from
                .and_then(|f| f.get("handle"))
                .and_then(serde_json::Value::as_str)
                .filter(|h| exact_handle(h))
            else {
                continue;
            };
            // Already in a Mash, or said Not now to this friend: dropped without a word.
            if busy || self.not_now.contains_key(handle) {
                continue;
            }
            let Some(data) = invite.get("data").and_then(serde_json::Value::as_str) else {
                continue;
            };
            let Some(code) = key.open(data, handle, me, wall) else {
                continue;
            };
            self.came.retain(|c| c.handle != handle);
            self.came.push(Came {
                id: id.to_owned(),
                handle: handle.to_owned(),
                name: text_of(from.and_then(|f| f.get("name")), 80)
                    .unwrap_or_else(|| handle.to_owned()),
                picture: Picture::of(from),
                code,
                until: now + SHOWN_FOR,
            });
        }
    }

    /// Friends online and their keys, from `GET /me/friends/now`. Not listed means offline.
    pub fn take_online(&mut self, value: &serde_json::Value) {
        self.online = value
            .get("online")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|f| {
                let handle = f
                    .get("handle")
                    .and_then(serde_json::Value::as_str)
                    .filter(|h| exact_handle(h))?;
                let keys: Vec<String> = f
                    .get("keys")
                    .and_then(serde_json::Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(serde_json::Value::as_str)
                    .filter(|k| invite::parse_key(k).is_some())
                    .take(MAX_KEYS)
                    .map(str::to_owned)
                    .collect();
                (!keys.is_empty()).then(|| (handle.to_owned(), keys))
            })
            .take(super::friends::MAX_FRIENDS)
            .collect();
    }

    /// The list went stale or the site couldn't be reached: nobody is shown online.
    pub fn forget_online(&mut self) {
        self.online.clear();
    }

    pub fn is_online(&self, handle: &str) -> bool {
        self.online.contains_key(handle)
    }

    /// "Start a Mash" or `+` for a friend who is online. Returns whether a Mash has to start for it.
    pub fn want(&mut self, handle: String, now: Instant) -> bool {
        self.expire(now);
        // One friend per Mash: while one is invited, nobody else is.
        if !self.is_online(&handle) || !self.invited.is_empty() || !self.wanted.is_empty() {
            return false;
        }
        self.wanted.push(handle);
        true
    }

    /// The Mash that waits for a guest has its code: the friends wanted get their invites, sealed to each of their keys.
    pub fn code_ready(&mut self, me: &str, code: &str, at: Instant) {
        let now = unix_now();
        for handle in std::mem::take(&mut self.wanted) {
            let Some(keys) = self.online.get(&handle) else {
                continue;
            };
            let sealed: Vec<serde_json::Value> = keys
                .iter()
                .filter_map(|key| {
                    invite::seal(key, me, &handle, code, now)
                        .map(|data| serde_json::json!({ "key": key, "data": data }))
                })
                .collect();
            if sealed.is_empty() || self.out.len() >= MAX_OUT {
                continue;
            }
            self.out.push_back(Call::Invite(
                serde_json::json!({ "to": handle, "sealed": sealed }).to_string(),
            ));
            self.invited.push(handle);
            self.invited_until = Some(at + SHOWN_FOR);
        }
    }

    /// An invite the site forgot can be sent again: the friend may have missed it.
    fn expire(&mut self, now: Instant) {
        if self.invited_until.is_some_and(|until| until <= now) {
            self.invited.clear();
            self.invited_until = None;
        }
    }

    /// The site didn't take the invite (offline, too many, or no answer): the friend can be invited again.
    pub fn invite_failed(&mut self) {
        self.invited.clear();
        self.invited_until = None;
    }

    /// The Mash that waited for a guest is over, or the guest came: the invites are taken back, so the site doesn't hand
    /// one out again with a code that is used up.
    pub fn mash_over(&mut self) {
        self.wanted.clear();
        self.invited_until = None;
        for handle in std::mem::take(&mut self.invited) {
            if self.out.len() < MAX_OUT {
                self.out.push_back(Call::TakeBack(handle));
            }
        }
    }

    pub fn waiting(&self) -> bool {
        !self.wanted.is_empty() || !self.invited.is_empty()
    }

    /// Join on an invite card: its code goes to Listen together, never to the page.
    pub fn join(&mut self, id: &str, now: Instant) {
        if let Some(at) = self.came.iter().position(|c| c.id == id && c.until > now) {
            let came = self.came.remove(at);
            self.join = Some(came.code);
            self.came.clear();
        }
    }

    /// The pictures of the friends whose invites show, to fill in for the page.
    pub fn pictures(&mut self) -> impl Iterator<Item = &mut Picture> {
        self.came.iter_mut().map(|c| &mut c.picture)
    }

    /// Not now on an invite card: the site hears nothing; that friend's invites stay away for a while.
    pub fn not_now(&mut self, id: &str, now: Instant) {
        if let Some(at) = self.came.iter().position(|c| c.id == id) {
            let came = self.came.remove(at);
            self.not_now.insert(came.handle, now + NOT_NOW);
        }
    }

    pub fn take_join(&mut self) -> Option<Zeroizing<String>> {
        self.join.take()
    }

    /// A Mash runs here now: cards that wait go.
    pub fn busy(&mut self) {
        self.came.clear();
    }

    /// Quitting or signing out: the site hears that this Banana closed, if it was told it is open.
    pub fn close_call(&mut self) -> Option<Call> {
        std::mem::take(&mut self.told_open).then_some(Call::Close)
    }

    /// `fresh`: the list of friends was read lately; an old one shows nobody online.
    pub fn status(&self, fresh: bool, now: Instant) -> Status<'_> {
        Status {
            online: if fresh {
                self.online.keys().map(String::as_str).collect()
            } else {
                Vec::new()
            },
            invited: if self.invited_until.is_some_and(|until| until > now) {
                &self.invited
            } else {
                &[]
            },
            invites: self
                .came
                .iter()
                .filter(|c| c.until > now)
                .map(|c| CameStatus {
                    id: &c.id,
                    handle: &c.handle,
                    name: &c.name,
                    picture: &c.picture,
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests;
