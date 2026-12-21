//! The tracks of an add-on's answer once they are checked, each with what the page gets beside it.

use super::covers::Wanted;
use banana_addon::{AddonTrack, ProviderCredit, to_credits, to_track_meta};
use banana_core::track::TrackMeta;
use banana_ipc::Outbound;

/// A track that passed every check, its credited artists, and the picture address the add-on gave for it.
pub(super) struct Listed {
    track: TrackMeta,
    credits: Vec<ProviderCredit>,
    pub(super) picture: Option<String>,
}

/// The tracks of an answer that can be shown, in order.
pub(super) fn from_addon(source: &str, tracks: &[AddonTrack], plays: bool) -> Vec<Listed> {
    tracks
        .iter()
        .filter_map(|track| {
            Some(Listed {
                track: to_track_meta(source, track, plays)?,
                credits: to_credits(source, &track.artists),
                picture: track.artwork_url.clone(),
            })
        })
        .collect()
}

/// The two lists a page message carries: the tracks, and the credits of each in the same order.
pub(super) fn for_page(tracks: &[Listed]) -> (Vec<TrackMeta>, Vec<Vec<ProviderCredit>>) {
    tracks
        .iter()
        .map(|one| (one.track.clone(), one.credits.clone()))
        .unzip()
}

/// The pictures of an artist or release page, numbered as `providerBrowseArt` counts: the page's own picture, then each
/// track's, then each release's. The page's own and the releases are drawn large. They are counted over what `page`
/// holds, which a long answer may have been cut to.
pub(super) fn page_pictures(
    page: &Outbound,
    own: Option<String>,
    tracks: &[Listed],
    releases: Vec<Option<String>>,
) -> Vec<Wanted> {
    let (track_count, release_count) = match page {
        Outbound::ProviderArtist {
            artist: Some(_),
            tracks,
            collections,
            ..
        } => (tracks.len(), collections.len()),
        Outbound::ProviderCollection {
            collection: Some(_),
            tracks,
            ..
        } => (tracks.len(), 0),
        Outbound::ProviderArtistTracks { tracks, .. } => (tracks.len(), 0),
        _ => return Vec::new(),
    };
    let tracks = tracks.iter().take(track_count);
    let releases = releases.into_iter().take(release_count);
    std::iter::once((own, true))
        .chain(tracks.map(|one| (one.picture.clone(), false)))
        .chain(releases.map(|address| (address, true)))
        .zip(0..)
        .filter_map(|((address, large), index)| {
            Some(Wanted {
                index,
                address: address?,
                large,
            })
        })
        .collect()
}
