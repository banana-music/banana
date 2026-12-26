//! The pictures and names the host asks SoundCloud for: a pasted link, a playlist link, the covers of liked songs and the
//! bigger cover of the song that plays. Each runs on a worker of its own, never on the core thread.

use crate::art::MemoryArt;
use banana_api::soundcloud::{self, ArtworkFetcher, OEmbedFetcher, Permalink};
use banana_host::{
    LinkRequest, PlaylistRequest, ResolvedLink, ResolvedPlaylist, resolve_link, resolve_playlist,
};

/// The art route path of one validated SoundCloud picture. It is downloaded only when it is not held yet: the songs of a
/// playlist often share one.
fn store(http: &impl ArtworkFetcher, art: &MemoryArt, remote: &str) -> Option<String> {
    if let Some(held) = art.adopt(remote) {
        return Some(held);
    }
    let artwork = soundcloud::artwork(http, remote).ok()?;
    Some(art.insert(remote, artwork.kind.into(), artwork.bytes))
}

/// The cover of one liked song: oEmbed for its address, then the picture into the list covers, so a long list cannot
/// push the covers of the queue out.
pub fn row_cover(
    http: &(impl OEmbedFetcher + ArtworkFetcher),
    permalink: &Permalink,
    art: &MemoryArt,
) -> Option<String> {
    let remote = soundcloud::metadata(http, permalink).ok()?.thumbnail_url?;
    if let Some(held) = art.find_source(&remote) {
        return Some(held);
    }
    let artwork = soundcloud::artwork(http, &remote).ok()?;
    Some(art.insert_cover(&remote, artwork.kind.into(), artwork.bytes))
}

/// The cover a lookup gives the song that plays, which is bigger than the one in a list.
pub fn playing_cover(
    http: &(impl OEmbedFetcher + ArtworkFetcher),
    permalink: &Permalink,
    art: &MemoryArt,
) -> Option<String> {
    let remote = soundcloud::metadata(http, permalink).ok()?.thumbnail_url?;
    store(http, art, &remote)
}

/// Resolves one link: oEmbed metadata, then the artwork into the in-memory store. A failed artwork download only leaves
/// the cover blank.
pub fn link(
    http: &(impl OEmbedFetcher + ArtworkFetcher),
    request: LinkRequest,
    art: &MemoryArt,
) -> ResolvedLink {
    resolve_link(request, http, |remote| store(http, art, remote))
}

/// Settles the songs of one listed playlist, within the playlist's time budget.
pub fn playlist(
    http: &(impl OEmbedFetcher + ArtworkFetcher),
    request: PlaylistRequest,
    art: &MemoryArt,
) -> ResolvedPlaylist {
    resolve_playlist(request, http, |remote| store(http, art, remote))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::art::ArtKind;
    use banana_api::{ApiError, soundcloud::Url};
    use banana_host::{Access, HostMode, Listed, Listing, Member, Router};
    use banana_ipc::Inbound;
    use std::cell::RefCell;

    /// A made-up SoundCloud that notes what it is asked for. Every song it is asked about has the cover `shared`.
    #[derive(Default)]
    struct Service {
        lookups: RefCell<Vec<String>>,
        pictures: RefCell<Vec<String>>,
    }

    impl OEmbedFetcher for Service {
        fn fetch(&self, url: &Url) -> Result<Vec<u8>, ApiError> {
            self.lookups.borrow_mut().push(url.to_string());
            Ok(format!(
                r#"{{"title":"Song","author_name":"Ana","thumbnail_url":"{}"}}"#,
                address("shared")
            )
            .into_bytes())
        }
    }

    impl ArtworkFetcher for Service {
        fn fetch_artwork(&self, url: &Url) -> Result<Vec<u8>, ApiError> {
            self.pictures.borrow_mut().push(url.to_string());
            Ok(vec![0xff, 0xd8, 0xff, 1])
        }
    }

    fn address(name: &str) -> String {
        format!("https://i1.sndcdn.com/artworks-{name}-t500x500.jpg")
    }

    fn page(path: &str) -> Permalink {
        Permalink::parse(&format!("https://soundcloud.com/ana/{path}")).unwrap()
    }

    /// The songs of a playlist whose pictures are `covers`, as the widget lists them, ready to settle.
    fn listed(covers: impl Iterator<Item = String>) -> PlaylistRequest {
        let mut router = Router::new(HostMode::Demo);
        router.enable_soundcloud();
        router.relay(Inbound::AddSoundCloudLink(
            page("sets/mix"),
            Default::default(),
        ));
        let asked = router.take_soundcloud_list().unwrap();
        let members: Vec<Member> = covers
            .enumerate()
            .map(|(n, cover)| Member {
                permalink: Some(page(&format!("song-{n}"))),
                title: format!("Song {n}").into(),
                uploader: "Ana".to_owned().into(),
                artwork: Some(cover),
                access: Access::Playable,
            })
            .collect();
        match router.soundcloud_listed(Listing::Members {
            id: asked.id,
            total: members.len() as u32,
            members,
        }) {
            Listed::Resolve(request) => request,
            other => panic!("nothing to settle: {other:?}"),
        }
    }

    #[test]
    fn a_picture_the_songs_of_a_playlist_share_is_downloaded_once() {
        let (service, art) = (Service::default(), MemoryArt::default());
        playlist(
            &service,
            listed((0..30).map(|_| address("album")).chain([address("other")])),
            &art,
        );
        assert_eq!(service.lookups.borrow().len(), 1, "the playlist's own name");
        assert_eq!(
            *service.pictures.borrow(),
            [address("album"), address("other")]
        );
        // The same playlist again: only its name is asked for.
        playlist(&service, listed((0..30).map(|_| address("album"))), &art);
        assert_eq!(service.lookups.borrow().len(), 2);
        assert_eq!(service.pictures.borrow().len(), 2);
    }

    #[test]
    fn a_cover_a_list_holds_already_is_kept_for_the_queue_without_a_download() {
        let (service, art) = (Service::default(), MemoryArt::default());
        let row = row_cover(&service, &page("one"), &art).unwrap();
        assert_eq!(service.pictures.borrow().len(), 1);
        // The song plays: its cover goes to the pictures of the queue, where no long list can push it out.
        let playing = playing_cover(&service, &page("one"), &art).unwrap();
        assert_ne!(row, playing);
        assert_eq!(
            playing_cover(&service, &page("two"), &art),
            Some(playing.clone())
        );
        assert_eq!(service.pictures.borrow().len(), 1);
        // It is SoundCloud's, so signing out of Apple Music leaves it.
        art.clear_thumbs();
        assert!(art.holds(&playing));
    }

    #[test]
    fn a_picture_that_was_dropped_is_downloaded_again() {
        let (service, art) = (Service::default(), MemoryArt::default());
        playlist(&service, listed([address("album")].into_iter()), &art);
        for n in 0..crate::art::MEMORY_ART_CAP {
            art.insert(&format!("other-{n}"), ArtKind::Jpeg, vec![1]);
        }
        playlist(&service, listed([address("album")].into_iter()), &art);
        assert_eq!(service.pictures.borrow().len(), 2);
    }
}
