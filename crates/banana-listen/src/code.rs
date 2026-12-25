//! The one-time code: six characters from 32 that are hard to mix up (no 0, 1, I or O), 30 bits. Shown as `ABC-DEF`.
//!
//! Short is fine because the code is only ever used inside SPAKE2 ([`crate::crypt`]): somebody who records or fakes an
//! exchange learns nothing to test guesses against at home, so each guess costs a connection to the host, and the host
//! allows [`crate::net::MAX_WRONG_TRIES`] of them per code.

use zeroize::Zeroizing;

/// The characters a code is made of.
pub const ALPHABET: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
/// Characters in a code.
pub const LEN: usize = 6;

/// A code, kept out of `Debug` output and wiped when dropped.
pub struct Code(Zeroizing<[u8; LEN]>);

impl std::fmt::Debug for Code {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Code(..)")
    }
}

impl Code {
    /// A new random code. `None` only when the system has no randomness to give.
    pub fn new() -> Option<Self> {
        let mut bytes = Zeroizing::new([0u8; LEN]);
        aws_lc_rs::rand::fill(&mut bytes[..]).ok()?;
        let mut code = Zeroizing::new([0u8; LEN]);
        for (slot, byte) in code.iter_mut().zip(bytes.iter()) {
            // 256 is a multiple of 32, so every character is equally likely.
            *slot = ALPHABET[usize::from(*byte & 31)];
        }
        Some(Self(code))
    }

    /// The code the listener typed. Case, spaces and dashes do not matter; anything else that is not in [`ALPHABET`]
    /// makes it no code at all.
    pub fn parse(typed: &str) -> Option<Self> {
        if typed.len() > 32 {
            return None;
        }
        let mut code = Zeroizing::new([0u8; LEN]);
        let mut count = 0;
        for c in typed.chars() {
            if c == '-' || c == ' ' {
                continue;
            }
            let upper = c.to_ascii_uppercase();
            if !upper.is_ascii() || !ALPHABET.contains(&(upper as u8)) || count == LEN {
                return None;
            }
            code[count] = upper as u8;
            count += 1;
        }
        (count == LEN).then_some(Self(code))
    }

    /// `ABC-DEF`, for the host's screen.
    pub fn display(&self) -> String {
        let text: String = self.0.iter().map(|b| char::from(*b)).collect();
        format!("{}-{}", &text[..3], &text[3..])
    }

    /// The six characters with no dash, for the internet code `ROOM-SECRET`.
    pub fn plain(&self) -> String {
        self.0.iter().map(|b| char::from(*b)).collect()
    }

    /// The bytes SPAKE2 uses.
    pub(crate) fn secret(&self) -> &[u8] {
        &self.0[..]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_code_has_six_characters_from_the_alphabet_and_reads_back() {
        let code = Code::new().expect("randomness");
        let shown = code.display();
        assert_eq!(shown.len(), 7);
        assert_eq!(&shown[3..4], "-");
        let back = Code::parse(&shown).expect("its own display parses");
        assert_eq!(back.secret(), code.secret());
        assert!(code.secret().iter().all(|b| ALPHABET.contains(b)));
    }

    #[test]
    fn typing_ignores_case_spaces_and_dashes() {
        let a = Code::parse("abc-def").expect("lower case");
        let b = Code::parse(" A B C D E F ").expect("spaces");
        assert_eq!(a.secret(), b"ABCDEF");
        assert_eq!(a.secret(), b.secret());
    }

    #[test]
    fn a_wrong_length_or_a_character_outside_the_alphabet_is_no_code() {
        for typed in [
            "", "ABCDE", "ABCDEFG", "ABC0EF", "ABCIEF", "ABCOEF", "ABC1EF", "ABCDÉF", "ABC_EF",
        ] {
            assert!(Code::parse(typed).is_none(), "{typed}");
        }
        assert!(Code::parse(&"A".repeat(40)).is_none());
    }

    #[test]
    fn the_code_never_shows_in_debug_output() {
        let code = Code::parse("ABCDEF").expect("valid");
        assert_eq!(format!("{code:?}"), "Code(..)");
    }

    #[test]
    fn codes_differ_between_sessions() {
        let codes: std::collections::HashSet<String> = (0..50)
            .map(|_| Code::new().expect("randomness").display())
            .collect();
        assert!(codes.len() > 45);
    }
}
