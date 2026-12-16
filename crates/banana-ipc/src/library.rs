//! Library data delivered to the desktop page.

use banana_core::{ids::TrackIdentity, track::PlainText};
use serde::Serialize;
use std::collections::BTreeMap;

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

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibArtist {
    pub id: String,
    pub name: PlainText,
    pub avatar: [String; 3],
    pub banner: Option<LibBanner>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibBanner {
    pub sky: String,
    pub sun: String,
    pub hill: String,
}

#[derive(Debug, Clone, Serialize)]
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
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibSong {
    pub id: String,
    pub title: PlainText,
    pub artist_id: String,
    pub album_id: String,
    pub duration_ms: u32,
    pub identity: TrackIdentity,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibPlaylist {
    pub id: String,
    pub title: PlainText,
    pub cover: Vec<String>,
    pub song_ids: Vec<String>,
}
