//! The ISRCs of songs Banana was shown, by song: Apple Music gives one for every catalog song, a Spotify add-on that reads
//! them for each of its tracks. Listen together sends the code of the host's song, so the guest can find the same
//! recording on another service. Only codes in their one form are kept, and only the newest few thousand.

use std::collections::VecDeque;

use banana_core::ids::TrackIdentity;

use crate::Router;

/// The most songs whose code is kept.
pub const MAX_ISRCS: usize = 4096;

/// Whether `code` is an ISRC in its one form: two letters, three letters or digits, seven digits, upper case.
pub fn is_isrc(code: &str) -> bool {
    let bytes = code.as_bytes();
    bytes.len() == 12
        && bytes[..2].iter().all(u8::is_ascii_uppercase)
        && bytes[2..5]
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        && bytes[5..].iter().all(u8::is_ascii_digit)
}

#[derive(Debug, Default)]
pub(crate) struct Isrcs(VecDeque<(TrackIdentity, String)>);

impl Router {
    /// Remembers the codes of songs a service named. A code in any other form is left out.
    pub fn note_isrcs(&mut self, found: impl IntoIterator<Item = (TrackIdentity, String)>) {
        for (identity, code) in found {
            if !is_isrc(&code) {
                continue;
            }
            let kept = &mut self.isrcs.0;
            if let Some(at) = kept.iter().position(|(known, _)| *known == identity) {
                kept.remove(at);
            }
            if kept.len() == MAX_ISRCS {
                kept.pop_front();
            }
            kept.push_back((identity, code));
        }
    }

    /// The code of the song `identity`, when a service named one.
    pub fn isrc_of(&self, identity: &TrackIdentity) -> Option<&str> {
        self.isrcs
            .0
            .iter()
            .rev()
            .find(|(known, _)| known == identity)
            .map(|(_, code)| code.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HostMode;
    use banana_core::ids::CatalogId;

    #[test]
    fn only_codes_in_their_one_form_are_kept_and_only_the_newest() {
        let mut router = Router::new(HostMode::Demo);
        let song = |n: usize| TrackIdentity::Catalog(CatalogId::new(&(n + 1).to_string()).unwrap());
        router.note_isrcs([
            (song(0), "USRC11700001".to_owned()),
            (song(1), "usrc11700001".to_owned()),
        ]);
        assert_eq!(router.isrc_of(&song(0)), Some("USRC11700001"));
        assert_eq!(router.isrc_of(&song(1)), None);
        router.note_isrcs((1..=MAX_ISRCS).map(|n| (song(n), format!("USRC1{n:0>7}"))));
        assert_eq!(router.isrc_of(&song(0)), None, "the oldest went");
        assert_eq!(
            router.isrc_of(&song(MAX_ISRCS)),
            Some(format!("USRC1{MAX_ISRCS:0>7}").as_str())
        );
        assert!(!is_isrc("US-RC1-17-00001") && !is_isrc("USRC1170000A"));
    }
}
