//! Pairing and the sealed link.
//!
//! 1. Each side runs SPAKE2 (Ed25519 group) on the code: the guest as side A, the host as side B. The plain messages are
//!    `BLT1`, one byte for the side, and SPAKE2's 33 bytes.
//! 2. HKDF-SHA256 turns the shared key into one ChaCha20-Poly1305 key per direction.
//! 3. Every later frame is sealed with a counter as its nonce, so a frame that is replayed, dropped or reordered fails to
//!    open and ends the link. The guest's first sealed frame is the proof that it knew the code: when it does not open, the
//!    host counts a wrong try.

use aws_lc_rs::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use aws_lc_rs::hkdf::{HKDF_SHA256, Salt};
use spake2::{Ed25519Group, Identity, Password, Spake2};
use zeroize::Zeroizing;

use crate::code::Code;

/// The first bytes of every plain pairing message.
pub const MAGIC: &[u8; 4] = b"BLT1";
const SPAKE_LEN: usize = 33;
/// Plain pairing message: magic, side, SPAKE2 message.
pub const PAIRING_LEN: usize = MAGIC.len() + 1 + SPAKE_LEN;
const GUEST_ID: &[u8] = b"banana listen guest";
const HOST_ID: &[u8] = b"banana listen host";
const SALT: &[u8] = b"banana listen together v1";
const TO_HOST: &[u8] = b"guest to host";
const TO_GUEST: &[u8] = b"host to guest";
/// The tag ChaCha20-Poly1305 adds to every frame.
pub const TAG_LEN: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Host,
    Guest,
}

impl Role {
    fn byte(self) -> u8 {
        match self {
            Self::Guest => b'A',
            Self::Host => b'B',
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CryptError {
    /// The other side's pairing message has the wrong shape or side.
    BadPairing,
    /// A sealed frame did not open: a wrong code, or a frame changed, replayed or out of order.
    Sealed,
    /// The system's crypto refused (no randomness, for example).
    Unavailable,
}

/// One side's half of the pairing, until the other side's message arrives.
pub struct Pairing {
    role: Role,
    spake: Spake2<Ed25519Group>,
}

impl std::fmt::Debug for Pairing {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Pairing")
            .field("role", &self.role)
            .finish_non_exhaustive()
    }
}

impl Pairing {
    /// Starts the pairing and returns the plain message to send.
    pub fn start(role: Role, code: &Code) -> (Self, Vec<u8>) {
        Self::start_in(role, code, None)
    }

    /// The same, for a room on Banana's server: the room id is part of both sides' names, so a server that put a guest
    /// in with another room's host would make the pairing fail.
    pub fn start_in(role: Role, code: &Code, room: Option<&str>) -> (Self, Vec<u8>) {
        let password = Password::new(code.secret());
        let named = |id: &[u8]| match room {
            Some(room) => [id, b" in room ", room.as_bytes()].concat(),
            None => id.to_vec(),
        };
        let (guest, host) = (
            Identity::new(&named(GUEST_ID)),
            Identity::new(&named(HOST_ID)),
        );
        let (spake, message) = match role {
            Role::Guest => Spake2::<Ed25519Group>::start_a(&password, &guest, &host),
            Role::Host => Spake2::<Ed25519Group>::start_b(&password, &guest, &host),
        };
        let mut out = Vec::with_capacity(PAIRING_LEN);
        out.extend_from_slice(MAGIC);
        out.push(role.byte());
        out.extend_from_slice(&message);
        (Self { role, spake }, out)
    }

    /// Takes the other side's plain message and makes the keys. A wrong code still gives keys here; they only fail to open
    /// the first sealed frame.
    pub fn finish(self, theirs: &[u8]) -> Result<Keys, CryptError> {
        let other = match self.role {
            Role::Host => Role::Guest,
            Role::Guest => Role::Host,
        };
        if theirs.len() != PAIRING_LEN || &theirs[..4] != MAGIC || theirs[4] != other.byte() {
            return Err(CryptError::BadPairing);
        }
        let shared = Zeroizing::new(
            self.spake
                .finish(&theirs[5..])
                .map_err(|_| CryptError::BadPairing)?,
        );
        let prk = Salt::new(HKDF_SHA256, SALT).extract(&shared);
        let key = |info: &'static [u8]| -> Result<LessSafeKey, CryptError> {
            let info = [info];
            let okm = prk
                .expand(&info, &CHACHA20_POLY1305)
                .map_err(|_| CryptError::Unavailable)?;
            Ok(LessSafeKey::new(UnboundKey::from(okm)))
        };
        let (send, recv) = match self.role {
            Role::Guest => (key(TO_HOST)?, key(TO_GUEST)?),
            Role::Host => (key(TO_GUEST)?, key(TO_HOST)?),
        };
        Ok(Keys {
            send: Sealer {
                key: send,
                counter: 0,
                direction: self.role.byte(),
            },
            recv: Opener {
                key: recv,
                counter: 0,
                direction: other.byte(),
            },
        })
    }
}

/// The two directions of a paired link.
#[derive(Debug)]
pub struct Keys {
    pub send: Sealer,
    pub recv: Opener,
}

fn nonce(counter: u64) -> Nonce {
    let mut bytes = [0u8; NONCE_LEN];
    bytes[NONCE_LEN - 8..].copy_from_slice(&counter.to_be_bytes());
    Nonce::assume_unique_for_key(bytes)
}

fn aad(direction: u8) -> [u8; 5] {
    [MAGIC[0], MAGIC[1], MAGIC[2], MAGIC[3], direction]
}

/// Seals the frames this side sends.
pub struct Sealer {
    key: LessSafeKey,
    counter: u64,
    direction: u8,
}

impl std::fmt::Debug for Sealer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Sealer(..)")
    }
}

impl Sealer {
    pub fn seal(&mut self, plain: &[u8]) -> Result<Vec<u8>, CryptError> {
        let counter = self.counter;
        self.counter = counter.checked_add(1).ok_or(CryptError::Unavailable)?;
        let mut frame = plain.to_vec();
        self.key
            .seal_in_place_append_tag(nonce(counter), Aad::from(aad(self.direction)), &mut frame)
            .map_err(|_| CryptError::Unavailable)?;
        Ok(frame)
    }
}

/// Opens the frames the other side sends, strictly in order.
pub struct Opener {
    key: LessSafeKey,
    counter: u64,
    direction: u8,
}

impl std::fmt::Debug for Opener {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Opener(..)")
    }
}

impl Opener {
    pub fn open(&mut self, sealed: &[u8]) -> Result<Vec<u8>, CryptError> {
        if sealed.len() < TAG_LEN {
            return Err(CryptError::Sealed);
        }
        let mut frame = sealed.to_vec();
        let plain_len = self
            .key
            .open_in_place(
                nonce(self.counter),
                Aad::from(aad(self.direction)),
                &mut frame,
            )
            .map_err(|_| CryptError::Sealed)?
            .len();
        self.counter = self.counter.checked_add(1).ok_or(CryptError::Sealed)?;
        frame.truncate(plain_len);
        Ok(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(guest_code: &str, host_code: &str) -> (Keys, Keys) {
        let (guest, to_host) = Pairing::start(Role::Guest, &Code::parse(guest_code).unwrap());
        let (host, to_guest) = Pairing::start(Role::Host, &Code::parse(host_code).unwrap());
        (
            guest.finish(&to_guest).expect("guest keys"),
            host.finish(&to_host).expect("host keys"),
        )
    }

    #[test]
    fn the_same_code_opens_both_directions() {
        let (mut guest, mut host) = pair("ABCDEF", "abc-def");
        let sealed = guest.send.seal(b"hello").unwrap();
        assert_ne!(&sealed[..5], b"hello");
        assert_eq!(host.recv.open(&sealed).unwrap(), b"hello");
        let back = host.send.seal(b"welcome").unwrap();
        assert_eq!(guest.recv.open(&back).unwrap(), b"welcome");
    }

    #[test]
    fn a_wrong_code_fails_the_first_frame() {
        let (mut guest, mut host) = pair("ABCDEF", "ABCDEG");
        let sealed = guest.send.seal(b"hello").unwrap();
        assert_eq!(host.recv.open(&sealed), Err(CryptError::Sealed));
    }

    #[test]
    fn a_replayed_changed_or_reflected_frame_fails() {
        let (mut guest, mut host) = pair("ABCDEF", "ABCDEF");
        let first = guest.send.seal(b"one").unwrap();
        assert!(host.recv.open(&first).is_ok());
        // The same frame again: the counter moved on.
        assert_eq!(host.recv.open(&first), Err(CryptError::Sealed));
        let mut second = guest.send.seal(b"two").unwrap();
        second[0] ^= 1;
        assert_eq!(host.recv.open(&second), Err(CryptError::Sealed));
        // The host's own frame sent back to it opens with neither key.
        let (mut guest, mut host) = pair("ABCDEF", "ABCDEF");
        let own = host.send.seal(b"mine").unwrap();
        assert_eq!(host.recv.open(&own), Err(CryptError::Sealed));
        assert!(guest.recv.open(&own).is_ok());
    }

    #[test]
    fn a_pairing_message_of_the_wrong_side_or_shape_is_refused() {
        let code = Code::parse("ABCDEF").unwrap();
        let (_, from_guest) = Pairing::start(Role::Guest, &code);
        let (guest, _) = Pairing::start(Role::Guest, &code);
        assert_eq!(
            guest.finish(&from_guest).unwrap_err(),
            CryptError::BadPairing
        );
        let (host, _) = Pairing::start(Role::Host, &code);
        assert_eq!(
            host.finish(&from_guest[..20]).unwrap_err(),
            CryptError::BadPairing
        );
        let (host, _) = Pairing::start(Role::Host, &code);
        let mut bad = from_guest.clone();
        bad[0] = b'X';
        assert_eq!(host.finish(&bad).unwrap_err(), CryptError::BadPairing);
    }

    #[test]
    fn a_short_frame_does_not_open() {
        let (_, mut host) = pair("ABCDEF", "ABCDEF");
        assert_eq!(host.recv.open(&[0; 3]), Err(CryptError::Sealed));
    }
}
