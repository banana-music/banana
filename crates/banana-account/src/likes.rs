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
        LikeChange {
            op_id,
            song,
            liked,
            at_ms: mark.at_ms,
        }
    }

    /// A change from the site. Returns the change Banana must make to its own likes, if any. During the first merge
    /// (`first`), unlikes from the site are not applied, so nothing Banana likes is lost; they still count as known.
    pub fn remote(&mut self, site_id: &str, change: &LikeChange, first: bool) -> Option<bool> {
        let key = change.song.key();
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
