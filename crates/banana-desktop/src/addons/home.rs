//! One shelf of an add-on's part of Home, checked for the page.

use super::{
    covers::{Size, Wanted},
    failed_home, listed,
};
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

/// Checks the entries of the kind `shelf` holds: rows of playlists for `picks`, songs for every other one.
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
    if shelf == HomeShelf::Picks {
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
    } else {
        let listed = listed::from_addon(source, tracks, plays);
        page.tracks = listed::for_page(&listed).tracks;
        page.pictures = listed.into_iter().map(|one| one.picture).collect();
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
                            size: Size::Row,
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
