//! One shelf of an add-on's part of Home, checked for the page.

use super::{covers::Wanted, failed_home, listed};
use banana_addon::{AddonHomeRow, AddonTrack, HomeShelf, to_collection_summary_view};
use banana_core::track::{PlainText, TrackMeta};
use banana_ipc::{HomeRowView, Outbound};

/// The entries that passed every check, in the add-on's order, each with the address of its picture.
pub(super) struct HomePage {
    shelf: HomeShelf,
    tracks: Vec<TrackMeta>,
    rows: Vec<HomeRowView>,
    pictures: Vec<Option<String>>,
}

/// Checks the entries a shelf holds: its songs first, then its rows of albums and playlists. Pictures are numbered in the
/// same order: the songs from 1, then the collections row after row.
pub(super) fn home_page(
    source: &str,
    shelf: HomeShelf,
    tracks: &[AddonTrack],
    rows: &[AddonHomeRow],
    plays: bool,
) -> HomePage {
    let mut page = HomePage {
        shelf,
        tracks: Vec::new(),
        rows: Vec::new(),
        pictures: Vec::new(),
    };
    let listed = listed::from_addon(source, tracks, plays);
    page.tracks = listed::for_page(&listed).tracks;
    page.pictures = listed.into_iter().map(|one| one.picture).collect();
    for row in rows {
        let title = PlainText::sanitize(row.title.trim());
        let (collections, pictures): (Vec<_>, Vec<_>) = row
            .collections
            .iter()
            .filter_map(|item| {
                let view = to_collection_summary_view(source, item)?;
                Some((view, item.artwork_url.clone()))
            })
            .unzip();
        if !title.as_str().is_empty() && !collections.is_empty() {
            page.rows.push(HomeRowView { title, collections });
            page.pictures.extend(pictures);
        }
    }
    page
}

impl HomePage {
    /// The page message and its pictures, numbered from 1. Entries are left out from the end until the message fits.
    pub(super) fn fit(mut self, source: &str, query_id: u32) -> (Outbound, Vec<Wanted>) {
        loop {
            let message = Outbound::ProviderHome {
                source: source.to_owned(),
                query_id,
                shelf: self.shelf,
                tracks: self.tracks.clone(),
                rows: self.rows.clone(),
                failed: false,
                problem: None,
            };
            if banana_ipc::encode(&message).is_ok() {
                let wanted = self
                    .pictures
                    .into_iter()
                    .zip(1..)
                    .filter_map(|(address, index)| {
                        Some(Wanted {
                            index,
                            address: address?,
                            large: false,
                        })
                    })
                    .collect();
                return (message, wanted);
            }
            if self.pictures.pop().is_none() {
                return (failed_home(source, query_id, self.shelf, None), Vec::new());
            }
            // Either the songs or the rows hold the entries, and the pictures are as many.
            self.tracks.truncate(self.pictures.len());
            if let Some(row) = self.rows.last_mut() {
                row.collections.pop();
                if row.collections.is_empty() {
                    self.rows.pop();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracks(n: usize) -> Vec<AddonTrack> {
        (1..=n)
            .map(|i| {
                serde_json::from_value(serde_json::json!({
                    "id": format!("spotify:track:{i:0>22}"), "title": format!("Song {i}"), "artist": "Band",
                    "artworkUrl": format!("https://i.scdn.co/image/{i:0>40}")
                }))
                .unwrap()
            })
            .collect()
    }
    fn rows() -> Vec<AddonHomeRow> {
        serde_json::from_value(serde_json::json!([{"title": "Albums and playlists you played", "collections": [
            {"id": "spotify:album:MadeUpAlbum00000000001", "title": "An Album", "kind": "album", "artist": "Band",
             "permalink": "https://open.spotify.com/album/MadeUpAlbum00000000001",
             "artworkUrl": "https://i.scdn.co/image/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},
            {"id": "spotify:playlist:MadeUpPlaylist00000001", "title": "A Playlist", "kind": "playlist", "artist": "nate",
             "permalink": "https://open.spotify.com/playlist/MadeUpPlaylist00000001"}
        ]}]))
        .unwrap()
    }

    #[test]
    fn a_recent_shelf_carries_its_songs_and_then_the_albums_and_playlists_they_came_from() {
        let page = home_page("spotify", HomeShelf::Recent, &tracks(2), &rows(), true);
        assert_eq!(page.tracks.len(), 2);
        assert_eq!(page.rows.len(), 1);
        assert_eq!(page.rows[0].collections.len(), 2);
        // The pictures are numbered from 1: the songs first, then the collections row after row.
        assert_eq!(page.pictures.len(), 4);
        assert!(
            page.pictures[0]
                .as_deref()
                .unwrap()
                .ends_with(&format!("{:0>40}", 1))
        );
        assert!(
            page.pictures[2]
                .as_deref()
                .unwrap()
                .ends_with(&"a".repeat(40))
        );
        assert_eq!(page.pictures[3], None);
    }

    #[test]
    fn a_picks_shelf_is_rows_only_and_a_song_shelf_songs_only_as_before() {
        let picks = home_page("spotify", HomeShelf::Picks, &[], &rows(), true);
        assert!(picks.tracks.is_empty());
        assert_eq!(picks.pictures.len(), 2);
        let top = home_page("spotify", HomeShelf::Top, &tracks(3), &[], true);
        assert_eq!(top.tracks.len(), 3);
        assert!(top.rows.is_empty());
    }
}
