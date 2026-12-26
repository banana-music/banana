//! The host's guests in one Mash: one ordinary two-person link per guest, each with its own room and its own secret, so
//! the sealed frames and the server's protocol stay as they are. Every guest gets the same song, state and queue.

use banana_listen::net;
use banana_listen::wire::{Person, ToGuest};
use std::time::Instant;

/// The most people in one Mash, the host included. Each guest is one link with a reading and a writing thread and a
/// few small frames a second, so the host's upload and memory stay small at this size.
pub const MAX_PEOPLE: usize = 8;

/// The most rooms that guests can have the host open in one Mash. The server lets one address open 30 in ten minutes,
/// so guests whose friends come and go can't keep the host from inviting people or starting its next Mash.
pub const MAX_ASKED: u8 = 16;

/// One guest's link, or a room still waiting for its guest.
struct Room {
    /// Stays the same for the whole Mash, so a late event of a closed room can't reach a new one.
    id: u8,
    host: net::Host,
    joined: bool,
    /// What this guest last said about song `n`: whether it has it.
    has: Option<(u32, bool)>,
    /// The name, handle and picture the guest gave, checked on the way in.
    me: Option<(String, Option<String>, Option<String>)>,
    /// The guests of this Mash who asked for this room's code.
    askers: Vec<u8>,
    /// When this room's guest was last heard, or the room opened.
    heard_at: Instant,
}

/// The most different pictures the other people of one Mash can make Banana fetch: two each. A picture that
/// would go past it is left out, so cycling through pictures can't make Banana fetch without end.
pub const MAX_PICS: usize = 2 * MAX_PEOPLE;

/// The site pictures one Mash has shown so far.
#[derive(Default)]
pub struct Pics(Vec<String>);

impl Pics {
    /// `pic` if it was seen before or there's still place for it, else nothing.
    pub fn keep(&mut self, pic: Option<String>) -> Option<String> {
        let pic = pic?;
        if self.0.contains(&pic) {
            return Some(pic);
        }
        (self.0.len() < MAX_PICS).then(|| {
            self.0.push(pic.clone());
            pic
        })
    }
}

/// The host's side of a Mash with one or more guests.
pub struct Party {
    rooms: Vec<Room>,
    next_id: u8,
    /// Rooms opened because a guest asked, for [`MAX_ASKED`].
    asked: u8,
    pics: Pics,
    /// For tests: which room was sent which kind of message.
    #[cfg(test)]
    pub heard: Vec<(u8, &'static str)>,
}

#[cfg(test)]
use banana_listen::wire::Who;

#[cfg(test)]
fn kind(message: &ToGuest) -> &'static str {
    match message {
        ToGuest::Song { .. } => "song",
        ToGuest::Nothing { .. } => "nothing",
        ToGuest::State { .. } => "state",
        ToGuest::People { .. } => "people",
        ToGuest::Code { code } if code.is_empty() => "empty code",
        ToGuest::Code { .. } => "code",
        ToGuest::Rules {
            invite: Who::Host, ..
        } => "only the host invites",
        ToGuest::Rules { .. } => "all invite",
        _ => "other",
    }
}

/// What became of a room that ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Gone {
    /// Not a room of this Mash (any more).
    Unknown,
    /// Others are still there or still waiting: the Mash goes on.
    One,
    /// It was the last one: the Mash ends as a two-person one did.
    Last,
}

impl Party {
    /// The Mash with its first room, number 0.
    pub fn new(first: net::Host) -> Self {
        Self {
            rooms: vec![Room {
                id: 0,
                host: first,
                joined: false,
                has: None,
                me: None,
                askers: Vec::new(),
                heard_at: Instant::now(),
            }],
            next_id: 1,
            asked: 0,
            pics: Pics::default(),
            #[cfg(test)]
            heard: Vec::new(),
        }
    }

    /// The number the next room gets, for its events.
    pub fn next_id(&self) -> u8 {
        self.next_id
    }

    /// Whether another room may open now: none is waiting already, and there's place for one more person. A Mash opens at
    /// most 255 rooms, so a room's number is never given twice.
    pub fn room_for_more(&self) -> bool {
        self.rooms.iter().all(|room| room.joined)
            && self.rooms.len() + 1 < MAX_PEOPLE
            && self.next_id < u8::MAX
    }

    /// Adds the room opened for one more person, numbered [`Party::next_id`].
    #[cfg(test)]
    pub fn add(&mut self, host: net::Host) {
        self.add_for(host, None);
    }

    /// The same, for the guest `asker` of this Mash who asked for it: that guest gets its code.
    pub fn add_for(&mut self, host: net::Host, asker: Option<u8>) {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.asked = self.asked.saturating_add(u8::from(asker.is_some()));
        self.rooms.push(Room {
            id,
            host,
            joined: false,
            has: None,
            me: None,
            askers: asker.into_iter().collect(),
            heard_at: Instant::now(),
        });
    }

    /// Whether a guest that asks can get a code: one for the room that waits, or for a new one within [`MAX_ASKED`].
    pub fn guests_may_ask(&self) -> bool {
        self.asked < MAX_ASKED || self.waiting()
    }

    /// Guest `asker` wants a code while a room already waits: it gets that room's, which is empty until the server gave
    /// it. `None` when no room waits.
    pub fn ask(&mut self, asker: u8) -> Option<String> {
        let room = self.rooms.iter_mut().find(|room| !room.joined)?;
        if !room.askers.contains(&asker) {
            room.askers.push(asker);
        }
        Some(room.host.code.clone())
    }

    /// The guests still here who asked for the code of room `id`, while that room waits.
    pub fn askers(&self, id: u8) -> Vec<u8> {
        let waits = self.rooms.iter().find(|room| room.id == id && !room.joined);
        let here = self.guest_ids();
        waits
            .into_iter()
            .flat_map(|room| &room.askers)
            .copied()
            .filter(|asker| here.contains(asker))
            .collect()
    }

    /// Closes the room that waits if a guest has its code, so that the code lets nobody in any more. Returns the guests
    /// still here who asked for it, or `None` when no such room waits.
    pub fn withdraw(&mut self) -> Option<Vec<u8>> {
        let at = self
            .rooms
            .iter()
            .position(|room| !room.joined && !room.askers.is_empty())?;
        let askers = self.askers(self.rooms[at].id);
        self.rooms.remove(at).host.link.close(None);
        Some(askers)
    }

    /// Whether room `id` is still one of this Mash: a closed one can have events on their way.
    pub fn knows(&self, id: u8) -> bool {
        self.rooms.iter().any(|room| room.id == id)
    }

    pub fn is_empty(&self) -> bool {
        self.rooms.is_empty()
    }

    /// Guest `id` said something.
    pub fn heard_from(&mut self, id: u8, now: Instant) {
        if let Some(room) = self.room(id) {
            room.heard_at = now;
        }
    }

    /// Whole seconds since guest `id` was last heard.
    pub fn silent_for(&self, id: u8, now: Instant) -> Option<u64> {
        let room = self.rooms.iter().find(|room| room.id == id)?;
        Some(now.saturating_duration_since(room.heard_at).as_secs())
    }

    /// What guest `id` says it is called.
    pub fn set_me(&mut self, id: u8, name: String, handle: Option<String>, pic: Option<String>) {
        let pic = self.pics.keep(pic);
        if let Some(room) = self.room(id) {
            room.me = Some((name, handle, pic));
        }
    }

    /// Everybody in the Mash for the guest of room `to` (`None` for the host's own screen): the host first, then the
    /// guests in the order they came. A guest who gave no name is "Guest" with its place.
    pub fn people(&self, host: &Person, to: Option<u8>) -> Vec<(Person, bool)> {
        let mut out = vec![(host.clone(), to.is_none())];
        for (place, room) in self.rooms.iter().filter(|room| room.joined).enumerate() {
            let fallback = format!("Guest {}", place + 1);
            let (name, handle, pic) = room
                .me
                .as_ref()
                .map_or((fallback.as_str(), None, None), |(name, handle, pic)| {
                    (name.as_str(), handle.as_deref(), pic.as_deref())
                });
            if let Some(person) = Person::bounded(u16::from(room.id) + 1, name, handle, pic, false)
            {
                out.push((person, to == Some(room.id)));
            }
        }
        out
    }

    /// The ids of the guests on open links.
    pub fn guest_ids(&self) -> Vec<u8> {
        self.rooms
            .iter()
            .filter(|room| room.joined)
            .map(|room| room.id)
            .collect()
    }

    fn room(&mut self, id: u8) -> Option<&mut Room> {
        self.rooms.iter_mut().find(|room| room.id == id)
    }

    pub fn joined(&mut self, id: u8) {
        if let Some(room) = self.room(id) {
            room.joined = true;
        }
    }

    pub fn set_code(&mut self, id: u8, code: String) {
        if let Some(room) = self.room(id) {
            room.host.code = code;
        }
    }

    /// The code of the room that waits for its guest, if one does.
    pub fn code(&self) -> &str {
        self.rooms
            .iter()
            .find(|room| !room.joined)
            .map_or("", |room| room.host.code.as_str())
    }

    /// Whether a room waits for its guest.
    pub fn waiting(&self) -> bool {
        self.rooms.iter().any(|room| !room.joined)
    }

    /// Guests on open links.
    pub fn guests(&self) -> u8 {
        u8::try_from(self.rooms.iter().filter(|room| room.joined).count()).unwrap_or(u8::MAX)
    }

    pub fn any_joined(&self) -> bool {
        self.rooms.iter().any(|room| room.joined)
    }

    /// To every guest on an open link.
    pub fn send_all(&mut self, message: &ToGuest) {
        for room in self.rooms.iter().filter(|room| room.joined) {
            room.host.link.send(message);
            #[cfg(test)]
            self.heard.push((room.id, kind(message)));
        }
    }

    /// To one guest.
    pub fn send_to(&mut self, id: u8, message: &ToGuest) {
        if let Some(room) = self.room(id).filter(|room| room.joined) {
            room.host.link.send(message);
            #[cfg(test)]
            self.heard.push((id, kind(message)));
        }
    }

    pub fn set_has(&mut self, id: u8, n: u32, found: bool) {
        if let Some(room) = self.room(id) {
            room.has = Some((n, found));
        }
    }

    /// Whether some guest said it can't play song `n`. The host hears only that, never who or why.
    pub fn someone_lacks(&self, n: u32) -> bool {
        self.rooms
            .iter()
            .any(|room| room.joined && room.has == Some((n, false)))
    }

    /// A room's link ended: the guest left, lost the connection, or nobody came.
    pub fn ended(&mut self, id: u8) -> Gone {
        let Some(at) = self.rooms.iter().position(|room| room.id == id) else {
            return Gone::Unknown;
        };
        let room = self.rooms.remove(at);
        room.host.link.close(None);
        if self.rooms.is_empty() {
            Gone::Last
        } else {
            Gone::One
        }
    }

    /// Ends every link, with a goodbye to each guest.
    pub fn close(self) {
        for room in self.rooms {
            room.host.link.close(Some(&ToGuest::Bye));
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(in crate::listen) fn room() -> net::Host {
        // Port 0: each test room gets its own discovery port, as a room over the internet needs none.
        net::host_on(0, std::net::Ipv4Addr::LOCALHOST, |_| {}).expect("a room")
    }

    #[test]
    fn one_guest_leaving_leaves_the_others_and_the_last_one_ends_it() {
        let mut party = Party::new(room());
        assert!(!party.room_for_more(), "the first room still waits");
        party.joined(0);
        assert!(party.room_for_more());
        let next = party.next_id();
        party.add(room());
        assert!(party.waiting() && !party.code().is_empty() && !party.room_for_more());
        party.joined(next);
        assert_eq!(party.guests(), 2);
        party.set_has(0, 5, true);
        party.set_has(next, 5, false);
        assert!(party.someone_lacks(5));
        assert_eq!(party.ended(next), Gone::One);
        assert_eq!(party.guests(), 1);
        assert!(!party.someone_lacks(5));
        assert_eq!(
            party.ended(next),
            Gone::Unknown,
            "a late event of a closed room"
        );
        assert_eq!(party.ended(0), Gone::Last);
    }

    #[test]
    fn a_mash_holds_eight_people_with_the_host() {
        let mut party = Party::new(room());
        party.joined(0);
        while party.room_for_more() {
            let id = party.next_id();
            party.add(room());
            party.joined(id);
        }
        assert_eq!(usize::from(party.guests()) + 1, MAX_PEOPLE);
    }

    #[test]
    fn a_guest_s_silence_is_counted_from_its_last_message() {
        let mut party = Party::new(room());
        let start = Instant::now();
        party.heard_from(0, start);
        let later = start + std::time::Duration::from_secs(7);
        assert_eq!(party.silent_for(0, later), Some(7));
        party.heard_from(0, later);
        assert_eq!(party.silent_for(0, later), Some(0));
        assert_eq!(party.silent_for(9, later), None);
    }

    #[test]
    fn a_room_s_number_is_never_given_twice() {
        let mut party = Party::new(room());
        party.joined(0);
        while party.room_for_more() {
            let id = party.next_id();
            party.add(room());
            party.joined(id);
            assert_eq!(party.ended(id), Gone::One);
        }
        assert_eq!(
            party.next_id(),
            u8::MAX,
            "254 people came and went, then no more rooms"
        );
    }

    #[test]
    fn a_guest_cycling_pictures_stops_being_fetched_after_two_each() {
        let mut party = Party::new(room());
        let pic = |n: usize| Some(format!("/media/p/{n:0>21}_.jpg"));
        for n in 0..MAX_PICS {
            party.set_me(0, "Ana".into(), None, pic(n));
        }
        party.set_me(0, "Ana".into(), None, pic(MAX_PICS));
        assert_eq!(
            party.rooms[0].me.as_ref().unwrap().2,
            None,
            "one too many is left out"
        );
        party.set_me(0, "Ana".into(), None, pic(3));
        assert_eq!(
            party.rooms[0].me.as_ref().unwrap().2,
            pic(3),
            "one seen before still shows"
        );
    }
}
