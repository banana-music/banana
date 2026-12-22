//! Library data delivered to the desktop page.

use banana_core::{ids::TrackIdentity, track::PlainText};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibCounts {
    pub artists: u32,
    pub albums: u32,
    pub songs: u32,
    pub playlists: u32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySnapshot {
    pub demo: bool,
    pub artists: Vec<LibArtist>,
    pub albums: Vec<LibAlbum>,
    pub songs: Vec<LibSong>,
    pub playlists: Vec<LibPlaylist>,
    pub related: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibArtist {
    pub id: String,
    pub name: PlainText,
    pub avatar: [String; 3],
    pub banner: Option<LibBanner>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibBanner {
    pub sky: String,
    pub sun: String,
    pub hill: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibAlbum {
    pub id: String,
    pub title: PlainText,
    pub artist_id: String,
    pub released: String,
    pub genre: PlainText,
    pub added: String,
    pub cover: Vec<String>,
    pub song_ids: Vec<String>,
    pub collection: bool,
    /// The files' own release type tag says single or EP. An album without that tag is never guessed to be one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub single: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibSong {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub genre_names: Vec<PlainText>,
    pub id: String,
    pub title: PlainText,
    pub artist_id: String,
    /// Who performs the song, when that is not the album's artist (`artist_id`), as on a compilation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub performer: Option<PlainText>,
    pub album_id: String,
    pub duration_ms: u32,
    pub identity: TrackIdentity,
    /// Why Banana cannot play this local file, when the scan can tell: `opusSurround` for Opus with more than two channels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unplayable: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibPlaylist {
    pub id: String,
    pub title: PlainText,
    pub cover: Vec<String>,
    pub song_ids: Vec<String>,
}
