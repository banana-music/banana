//! One page of the library of the account signed in to an add-on, checked for the page.

use super::{
    covers::{Size, Wanted},
    failed_library, listed,
};
use banana_addon::{
    AddonArtist, AddonCollectionSummary, AddonTrack, LibraryList, ProviderArtistView,
    ProviderCollectionSummaryView, ProviderCredit, to_artist_view, to_collection_summary_view,
};
use banana_core::track::TrackMeta;
use banana_ipc::Outbound;

/// The entries that passed every check, in the add-on's order, each with the address of its picture.
pub(super) struct LibraryPage {
    list: LibraryList,
    tracks: Vec<TrackMeta>,
    /// The credited artists of each of `tracks`, in the same order.
    credits: Vec<Vec<ProviderCredit>>,
    collections: Vec<ProviderCollectionSummaryView>,
    artists: Vec<ProviderArtistView>,
    pictures: Vec<Option<String>>,
}

/// Checks the entries of the kind `list` holds. Entries of any other kind are not looked at.
pub(super) fn library_page(
    source: &str,
    list: LibraryList,
    tracks: &[AddonTrack],
    collections: &[AddonCollectionSummary],
    artists: &[AddonArtist],
    plays: bool,
) -> LibraryPage {
    let mut page = LibraryPage {
        list,
        tracks: Vec::new(),
        credits: Vec::new(),
        collections: Vec::new(),
        artists: Vec::new(),
        pictures: Vec::new(),
    };
    match list {
        LibraryList::Likes => {
            let listed = listed::from_addon(source, tracks, plays);
            let for_page = listed::for_page(&listed);
            (page.tracks, page.credits) = (for_page.tracks, for_page.credits);
            page.pictures = listed.into_iter().map(|one| one.picture).collect();
        }
        LibraryList::Playlists | LibraryList::LikedPlaylists => {
            (page.collections, page.pictures) = collections
                .iter()
                .filter_map(|item| {
                    let view = to_collection_summary_view(source, item)?;
                    Some((view, item.artwork_url.clone()))
                })
                .unzip();
        }
        LibraryList::Following => {
            (page.artists, page.pictures) = artists
                .iter()
                .filter_map(|artist| {
                    let mut view = to_artist_view(source, artist)?;
                    // A row or card shows no profile text.
                    view.description = None;
                    view.location = None;
                    Some((view, artist.avatar_url.clone()))
                })
                .unzip();
        }
    }
    page
}

impl LibraryPage {
    /// The page message and its pictures, numbered from 1. Entries are left out from the end until the message fits. The
    /// cursor is kept only when none was, because the page after it would start past the ones that were never sent.
    pub(super) fn fit(
        mut self,
        source: &str,
        query_id: u32,
        mut next: Option<String>,
        mut partial: bool,
    ) -> (Outbound, Vec<Wanted>) {
        loop {
            let message = Outbound::ProviderLibrary {
                source: source.to_owned(),
                query_id,
                list: self.list,
                tracks: self.tracks.clone(),
                credits: self.credits.clone(),
                collections: self.collections.clone(),
                artists: self.artists.clone(),
                next: next.clone(),
                partial,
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
                return (
                    failed_library(source, query_id, self.list, None),
                    Vec::new(),
                );
            }
            // One of the three holds the entries, and the pictures are as many.
            self.tracks.truncate(self.pictures.len());
            self.credits.truncate(self.pictures.len());
            self.collections.truncate(self.pictures.len());
            self.artists.truncate(self.pictures.len());
            next = None;
            partial = true;
        }
    }
}
