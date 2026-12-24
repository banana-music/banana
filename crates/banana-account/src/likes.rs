//! Likes on both sides. Each side keeps, per song, its last change; only changes travel, and the newer one wins, so an
//! unlike on one side unlikes on the other and doesn't come back. The first merge after sign-in only adds: a like that
//! either side has is kept.

use crate::song::Song;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A like or an unlike, from either side.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LikeChange {
    /// Random, made by the side that changed it. A change sent twice is applied once.
    pub op_id: String,
    pub song: Song,
    pub liked: bool,
    /// When it changed, in milliseconds since 1970 (UTC).
    pub at_ms: u64,
}

/// The last change Banana knows for one song.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LikeMark {
    pub liked: bool,
    pub at_ms: u64,
    /// The site's id for the song, once the site named it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub site_id: Option<String>,
}

struct Remote {
    liked: bool,
    at_ms: u64,
}

/// The most songs the book remembers. Past this the oldest change is forgotten, so the file stays small.
pub const MAX_MARKS: usize = 20_000;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LikeBook {
    marks: BTreeMap<String, LikeMark>,
}

impl LikeBook {
    /// A like or unlike made in Banana. It always holds here, and the change it returns goes to the outbox.
    pub fn local(&mut self, op_id: String, song: Song, liked: bool, at_ms: u64) -> LikeChange {
        let mark = self.marks.entry(song.key()).or_insert(LikeMark {
            liked,
            at_ms,
            site_id: None,
        });
        mark.liked = liked;
        // A clock that went back must not make this change older than the one it replaces.
        mark.at_ms = at_ms.max(mark.at_ms);
        let at_ms = mark.at_ms;
        self.trim();
        LikeChange {
            op_id,
            song,
            liked,
            at_ms,
        }
    }

    /// Forgets the oldest changes past [`MAX_MARKS`].
    fn trim(&mut self) {
        while self.marks.len() > MAX_MARKS {
            let Some(oldest) = self
                .marks
                .iter()
                .min_by_key(|(_, mark)| mark.at_ms)
                .map(|(key, _)| key.clone())
            else {
                return;
            };
            self.marks.remove(&oldest);
        }
    }

    /// A change from the site. Returns the change Banana must make to its own likes, if any. During the first merge
    /// (`first`), unlikes from the site are not applied, so nothing Banana likes is lost; they still count as known.
    pub fn remote(&mut self, site_id: &str, change: &LikeChange, first: bool) -> Option<bool> {
        self.remote_keyed(
            change.song.key(),
            site_id,
            change.liked,
            change.at_ms,
            first,
        )
    }

    /// [`LikeBook::remote`] for a song Banana already knows under `key`. The site keeps no Spotify or SoundCloud ids, so
    /// a like Banana sent comes back without one; the site's song id finds Banana's own name for it.
    pub fn remote_keyed(
        &mut self,
        key: String,
        site_id: &str,
        liked: bool,
        at_ms: u64,
        first: bool,
    ) -> Option<bool> {
        let change = Remote { liked, at_ms };
        let newer = self
            .marks
            .get(&key)
            .is_none_or(|mark| change.at_ms > mark.at_ms);
        if !newer {
            if let Some(mark) = self.marks.get_mut(&key) {
                mark.site_id = Some(site_id.to_owned());
            }
            return None;
        }
        if first && !change.liked {
            return None;
        }
        let before = self.marks.get(&key).map(|mark| mark.liked);
        self.marks.insert(
            key,
            LikeMark {
                liked: change.liked,
                at_ms: change.at_ms,
                site_id: Some(site_id.to_owned()),
            },
        );
        self.trim();
        (before != Some(change.liked)).then_some(change.liked)
    }

    pub fn mark(&self, song: &Song) -> Option<&LikeMark> {
        self.marks.get(&song.key())
    }

    pub fn len(&self) -> usize {
        self.marks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.marks.is_empty()
    }
}
