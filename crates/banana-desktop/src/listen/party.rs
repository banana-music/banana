//! The host's guests in one Mash: one ordinary two-person link per guest, each with its own room and its own secret, so
//! the sealed frames and the server's protocol stay as they are. Every guest gets the same song, state and queue.

use banana_listen::net;
use banana_listen::wire::ToGuest;

/// The most people in one Mash, the host included. Each guest is one link with a reading and a writing thread and a
/// few small frames a second, so the host's upload and memory stay small at this size.
pub const MAX_PEOPLE: usize = 8;

/// One guest's link, or a room still waiting for its guest.
struct Room {
    /// Stays the same for the whole Mash, so a late event of a closed room can't reach a new one.
    id: u8,
    host: net::Host,
    joined: bool,
    /// What this guest last said about song `n`: whether it has it.
    has: Option<(u32, bool)>,
}

/// The host's side of a Mash with one or more guests.
pub struct Party {
    rooms: Vec<Room>,
    next_id: u8,
    /// For tests: which room was sent which kind of message.
    #[cfg(test)]
    pub heard: Vec<(u8, &'static str)>,
}

#[cfg(test)]
fn kind(message: &ToGuest) -> &'static str {
    match message {
        ToGuest::Song { .. } => "song",
        ToGuest::Nothing { .. } => "nothing",
        ToGuest::State { .. } => "state",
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
            }],
            next_id: 1,
            #[cfg(test)]
            heard: Vec::new(),
        }
    }

    /// The number the next room gets, for its events.
    pub fn next_id(&self) -> u8 {
        self.next_id
    }

    /// Whether another room may open now: none is waiting already, and there's place for one more person.
    pub fn room_for_more(&self) -> bool {
        self.rooms.iter().all(|room| room.joined) && self.rooms.len() + 1 < MAX_PEOPLE
    }

    /// Adds the room opened for one more person, numbered [`Party::next_id`].
    pub fn add(&mut self, host: net::Host) {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        self.rooms.push(Room {
            id,
            host,
            joined: false,
            has: None,
        });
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
}
