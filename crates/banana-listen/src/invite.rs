//! Mash invites: the whole internet code, sealed to a friend's running Banana, so that Banana's server can pass it on
//! without being able to read it.
//!
//! - Each Banana makes an [`InviteKey`] (X25519) when it starts and keeps the private half in memory only. The public half
//!   goes to the server with the "open" signal, and the server gives it to friends who may see that this Banana is open.
//! - [`seal`] makes a one-time X25519 key, derives a ChaCha20-Poly1305 key with HKDF-SHA256 from the shared secret and both
//!   public keys, and seals the code, both usernames and an expiry. Every sealed invite has the same length.
//! - [`InviteKey::open`] gives the code back only when the seal opens, both usernames are the expected ones and the expiry
//!   is near and still ahead. Join then runs the normal SPAKE2 join with that code.
//!
//! The friend's key comes from the server. A server changed to hand out its own key could open an invite; reading what
//! passes through it can't (MASH-INVITES.md, section 6).

use aws_lc_rs::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::agreement::{self, EphemeralPrivateKey, PrivateKey, UnparsedPublicKey, X25519};
use aws_lc_rs::hkdf::{HKDF_SHA256, Salt};
use aws_lc_rs::rand::SystemRandom;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use zeroize::Zeroizing;

use crate::code::{self, Code};
use crate::crypt::TAG_LEN;
use crate::relay::{self, ROOM_LEN};

const INFO: &[u8] = b"banana mash invite v1";
const VERSION: u8 = 1;
const KEY_LEN: usize = 32;
/// The longest username the site makes.
const MAX_HANDLE: usize = 20;
/// Version, expiry, the code, and both usernames with their lengths, padded with zeros to this.
const PLAIN_LEN: usize = 64;
/// One sealed invite: the one-time public key, the sealed plain part and its tag.
pub const SEALED_LEN: usize = KEY_LEN + PLAIN_LEN + TAG_LEN;
/// The same in base64url without padding: 150 characters.
pub const SEALED_TEXT_LEN: usize = (SEALED_LEN * 4).div_ceil(3);
/// An invite counts for this long after it was sealed.
pub const LIFETIME_SECS: u64 = 120;
/// How far the two PCs' clocks may differ.
const CLOCK_SLACK_SECS: u64 = 60;

/// This Banana's invite key for the time it runs. The private half never leaves memory and has no `Debug` output.
pub struct InviteKey {
    private: PrivateKey,
    public: [u8; KEY_LEN],
}

impl std::fmt::Debug for InviteKey {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("InviteKey(..)")
    }
}

/// A friend's public invite key as the server sent it: 43 base64url characters for 32 bytes.
pub fn parse_key(text: &str) -> Option<[u8; KEY_LEN]> {
    if text.len() != 43 {
        return None;
    }
    let bytes = URL_SAFE_NO_PAD.decode(text).ok()?;
    let key: [u8; KEY_LEN] = bytes.try_into().ok()?;
    // An all-zero key would give an all-zero shared secret.
    (key != [0; KEY_LEN]).then_some(key)
}

impl InviteKey {
    /// A new key. `None` only when the system has no randomness to give.
    pub fn new() -> Option<Self> {
        let private = PrivateKey::generate(&X25519).ok()?;
        let public: [u8; KEY_LEN] = private
            .compute_public_key()
            .ok()?
            .as_ref()
            .try_into()
            .ok()?;
        Some(Self { private, public })
    }

    /// The public half, as the server takes it.
    pub fn public(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.public)
    }

    /// The code in an invite that `from` sealed to this key for `me`, as `ROOM-SECRET`; `None` for anything else.
    pub fn open(
        &self,
        data: &str,
        from: &str,
        me: &str,
        now_secs: u64,
    ) -> Option<Zeroizing<String>> {
        if data.len() != SEALED_TEXT_LEN {
            return None;
        }
        let mut bytes = URL_SAFE_NO_PAD.decode(data).ok()?;
        if bytes.len() != SEALED_LEN {
            return None;
        }
        let one_time: [u8; KEY_LEN] = bytes[..KEY_LEN].try_into().ok()?;
        let key = agreement::agree(
            &self.private,
            &UnparsedPublicKey::new(&X25519, one_time),
            (),
            |shared| derive(shared, &one_time, &self.public),
        )
        .ok()?;
        let mut sealed = Zeroizing::new(bytes.split_off(KEY_LEN));
        let plain = key
            .open_in_place(
                Nonce::assume_unique_for_key([0; 12]),
                Aad::from(aad(&self.public)),
                &mut sealed,
            )
            .ok()?;
        read_plain(plain, from, me, now_secs)
    }
}

/// Seals `code` (`ROOM-SECRET`) from `from` to `to`, for the friend's key `friend_key` (base64url). `None` when the key or
/// a name isn't one, or the system's crypto refused.
pub fn seal(friend_key: &str, from: &str, to: &str, code: &str, now_secs: u64) -> Option<String> {
    let friend = parse_key(friend_key)?;
    let (room, secret) = relay::parse_code(code)?;
    let mut plain = Zeroizing::new(write_plain(
        from,
        to,
        &room,
        &secret,
        now_secs + LIFETIME_SECS,
    )?);
    // A new one-time key for every sealed copy; agree_ephemeral takes it, so it can't be used twice.
    let one_time_key = EphemeralPrivateKey::generate(&X25519, &SystemRandom::new()).ok()?;
    let one_time: [u8; KEY_LEN] = one_time_key
        .compute_public_key()
        .ok()?
        .as_ref()
        .try_into()
        .ok()?;
    let key = agreement::agree_ephemeral(
        one_time_key,
        UnparsedPublicKey::new(&X25519, friend),
        (),
        |shared| derive(shared, &one_time, &friend),
    )
    .ok()?;
    let tag = key
        .seal_in_place_separate_tag(
            Nonce::assume_unique_for_key([0; 12]),
            Aad::from(aad(&friend)),
            &mut plain[..],
        )
        .ok()?;
    let mut out = Vec::with_capacity(SEALED_LEN);
    out.extend_from_slice(&one_time);
    out.extend_from_slice(&plain[..]);
    out.extend_from_slice(tag.as_ref());
    Some(URL_SAFE_NO_PAD.encode(out))
}

fn aad(to_key: &[u8; KEY_LEN]) -> Vec<u8> {
    [INFO, &to_key[..]].concat()
}

/// One key for one invite: the one-time key is new each time, so the nonce can stay zero.
fn derive(
    shared: &[u8],
    one_time: &[u8; KEY_LEN],
    to_key: &[u8; KEY_LEN],
) -> Result<LessSafeKey, ()> {
    // A low-order key from the other side gives an all-zero secret; aws-lc refuses that already, and so does this.
    if shared.iter().all(|b| *b == 0) {
        return Err(());
    }
    let salt = Salt::new(HKDF_SHA256, &[&one_time[..], &to_key[..]].concat());
    let mut bytes = Zeroizing::new([0u8; 32]);
    salt.extract(shared)
        .expand(&[INFO], HKDF_SHA256)
        .and_then(|okm| okm.fill(&mut bytes[..]))
        .map_err(|_| ())?;
    UnboundKey::new(&CHACHA20_POLY1305, &bytes[..])
        .map(LessSafeKey::new)
        .map_err(|_| ())
}

fn good_handle(name: &str) -> bool {
    (2..=MAX_HANDLE).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// Version, expiry (seconds, big-endian), room, secret, then each username after its length; zeros to [`PLAIN_LEN`].
fn write_plain(
    from: &str,
    to: &str,
    room: &str,
    secret: &Code,
    until: u64,
) -> Option<[u8; PLAIN_LEN]> {
    if !good_handle(from) || !good_handle(to) {
        return None;
    }
    let mut out = [0u8; PLAIN_LEN];
    let mut at = 0;
    let mut put = |bytes: &[u8]| {
        out[at..at + bytes.len()].copy_from_slice(bytes);
        at += bytes.len();
    };
    put(&[VERSION]);
    put(&until.to_be_bytes());
    put(room.as_bytes());
    put(secret.secret());
    put(&[from.len() as u8]);
    put(from.as_bytes());
    put(&[to.len() as u8]);
    put(to.as_bytes());
    Some(out)
}

fn read_plain(plain: &[u8], from: &str, me: &str, now_secs: u64) -> Option<Zeroizing<String>> {
    if plain.len() != PLAIN_LEN || plain[0] != VERSION {
        return None;
    }
    let until = u64::from_be_bytes(plain[1..9].try_into().ok()?);
    if until <= now_secs.saturating_sub(CLOCK_SLACK_SECS)
        || until > now_secs + LIFETIME_SECS + CLOCK_SLACK_SECS
    {
        return None;
    }
    let mut at = 9;
    let room = std::str::from_utf8(&plain[at..at + ROOM_LEN]).ok()?;
    at += ROOM_LEN;
    let secret = std::str::from_utf8(&plain[at..at + code::LEN]).ok()?;
    at += code::LEN;
    let mut name = || -> Option<&[u8]> {
        let len = usize::from(*plain.get(at)?);
        let bytes = plain.get(at + 1..at + 1 + len)?;
        at += 1 + len;
        Some(bytes)
    };
    let sender = name()?;
    let receiver = name()?;
    if sender != from.as_bytes()
        || receiver != me.as_bytes()
        || !good_handle(from)
        || !good_handle(me)
    {
        return None;
    }
    if plain[at..].iter().any(|b| *b != 0) {
        return None;
    }
    let text = Zeroizing::new(format!("{room}-{secret}"));
    relay::parse_code(&text)?;
    Some(text)
}

#[cfg(test)]
mod tests;
