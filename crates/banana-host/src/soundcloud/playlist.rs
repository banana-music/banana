//! SoundCloud playlist links.
//!
//! A playlist is never played as one widget item: SoundCloud's widget names the uploader of a playlist song only after
//! the song starts, and the uploader's credit has to show from the first moment a song shows. So a playlist link is
//! turned into ordinary SoundCloud songs, one entry for each, before any of them plays.
//!
//! 1. The shell loads the playlist in a hidden widget and reads the songs it lists (`getSounds`). That is the widget's
//!    own data, with no key and no other source: each song's page, title, uploader, picture and whether it plays in
//!    full. The widget lists the songs at once but fills in all after the first few a moment later, so the page waits
//!    (up to ten seconds) until each has its details before it answers. The answer reaches the router as a [`Listing`].
//! 2. A worker then settles each song in playlist order ([`resolve_playlist`]). A song whose page, title and uploader
//!    are all there is taken as listed. When the title or uploader is missing, SoundCloud's oEmbed answers for that
//!    song's page. A song whose uploader still cannot be confirmed, one that is private, removed or blocked, and one
//!    that only offers a preview are left out with the reason. Nothing is ever queued with a blank or borrowed uploader.
//! 3. The songs that are left join Up next as one run in playlist order. Each is an entry of its own link, so playing,
//!    ending and handing over to the next song work exactly as for a single pasted track.

use super::{Router, is_local_art, keep_the_later_choice};
use banana_api::soundcloud::{self, OEmbedFetcher, Permalink};
use banana_core::{
    ids::TrackIdentity,
    session::{Command, SoundCloudPlacement, SoundCloudSong},
    track::{PlainText, TrackMeta},
};
use banana_ipc::{
    IpcError, MAX_SOUNDCLOUD_SKIPPED, Outbound, SoundCloudSkipReason, SoundCloudSkipped,
};
use std::time::{Duration, Instant};

/// The most songs one playlist link takes. A longer playlist gives its first songs and says so.
pub const MAX_PLAYLIST_SONGS: usize = 100;
/// The most songs the shell reads from a playlist, so one answer stays small.
pub const MAX_LISTED_SONGS: usize = 200;
/// How many songs get a picture. The in-memory art store holds 64, and other links share it.
const ART_SONGS: usize = 40;
/// The time one playlist may spend asking SoundCloud for details. What is not settled by then is left out.
const BUDGET: Duration = Duration::from_secs(25);

/// Whether the widget plays a song in full.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Plays in full, or the widget did not say.
    Playable,
    /// Only a preview plays.
    Preview,
    /// Blocked, for example in this region.
    Blocked,
}

/// One song of a playlist as the widget lists it. Text is as the widget gave it, cleaned, and may be empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    /// The song's own public page. `None` for a song with no public page (private, or not listed in full).
    pub permalink: Option<Permalink>,
    pub title: PlainText,
    pub uploader: PlainText,
    /// A picture the widget named. Only a public SoundCloud picture is kept.
    pub artwork: Option<String>,
    pub access: Access,
}

/// A playlist for the shell to list. `id` ties the answer to the request.
#[derive(Debug)]
pub struct ListRequest {
    pub id: u32,
    pub permalink: Permalink,
}

/// The shell's answer to a [`ListRequest`]: exactly one for each.
#[derive(Debug)]
pub enum Listing {
    Failed {
        id: u32,
    },
    Members {
        id: u32,
        /// The playlist's song count as the widget gave it. `members` holds the first of them.
        total: u32,
        members: Vec<Member>,
    },
}

/// The playlist the shell is listing: what was asked, and what its answer must still match.
pub(super) struct Waiting {
    id: u32,
    epoch: u64,
    permalink: Permalink,
    placement: SoundCloudPlacement,
    plays: u64,
}

/// What the router does with a [`Listing`].
#[derive(Debug)]
pub enum Listed {
    /// Not the one waited for, or from before the page started over.
    Ignore,
    /// The lookup ended here: tell the page.
    Done(Vec<Outbound>),
    /// Settle the songs on the worker.
    Resolve(PlaylistRequest),
}

/// The songs of one listed playlist, for the worker.
#[derive(Debug)]
pub struct PlaylistRequest {
    epoch: u64,
    placement: SoundCloudPlacement,
    plays: u64,
    permalink: Permalink,
    total: u32,
    members: Vec<Member>,
}

/// The settled playlist: the songs to queue and the page's summary.
#[derive(Debug)]
pub struct ResolvedPlaylist {
    epoch: u64,
    plays: u64,
    command: Option<Command>,
    summary: Outbound,
}

/// Runs on the shell's bounded metadata worker, never on the router thread.
///
/// `store_art` receives a validated remote picture address and returns the local art route path it is served under, or
/// `None` (see [`super::resolve_link`]).
pub fn resolve_playlist(
    request: PlaylistRequest,
    fetcher: &impl OEmbedFetcher,
    store_art: impl FnMut(&str) -> Option<String>,
) -> ResolvedPlaylist {
    request.resolve_within(fetcher, store_art, BUDGET)
}

impl PlaylistRequest {
    fn resolve_within(
        self,
        fetcher: &impl OEmbedFetcher,
        mut store_art: impl FnMut(&str) -> Option<String>,
        budget: Duration,
    ) -> ResolvedPlaylist {
        let started = Instant::now();
        let in_time = || started.elapsed() < budget;
        if self.members.is_empty() {
            return ResolvedPlaylist {
                epoch: self.epoch,
                plays: self.plays,
                command: None,
                summary: Outbound::Error {
                    code: IpcError::SoundCloudLookupFailed,
                },
            };
        }
        let capped = self.total as usize > MAX_PLAYLIST_SONGS;
        // The playlist's own title names the notice and the album line. Without it the songs still queue.
        let playlist_title = in_time()
            .then(|| soundcloud::metadata(fetcher, &self.permalink).ok())
            .flatten()
            .map(|metadata| metadata.title);
        let mut songs = Vec::new();
        let mut skipped = Vec::new();
        let mut arted = 0;
        for (index, member) in self
            .members
            .into_iter()
            .take(MAX_PLAYLIST_SONGS)
            .enumerate()
        {
            let position = index as u32 + 1;
            let named = (!member.title.as_str().is_empty()).then(|| member.title.clone());
            let mut skip = |reason| {
                skipped.push(SoundCloudSkipped {
                    position,
                    title: named.clone(),
                    reason,
                });
            };
            match member.access {
                Access::Blocked => {
                    skip(SoundCloudSkipReason::Unavailable);
                    continue;
                }
                Access::Preview => {
                    skip(SoundCloudSkipReason::Preview);
                    continue;
                }
                Access::Playable => {}
            }
            let Some(link) = member.permalink.filter(|link| !link.is_playlist()) else {
                // A song with a title but no public page is private or not public. One with neither was not listed
                // in full, and its uploader cannot be confirmed.
                skip(if named.is_some() {
                    SoundCloudSkipReason::Unavailable
                } else {
                    SoundCloudSkipReason::Credit
                });
                continue;
            };
            let listed = !member.title.as_str().is_empty() && !member.uploader.as_str().is_empty();
            let (title, artist, artwork) = if listed {
                (member.title, member.uploader, member.artwork)
            } else if in_time()
                && let Ok(metadata) = soundcloud::metadata(fetcher, &link)
            {
                (
                    metadata.title,
                    metadata.author,
                    metadata.thumbnail_url.or(member.artwork),
                )
            } else {
                skip(SoundCloudSkipReason::Credit);
                continue;
            };
            let thumbnail_url = artwork
                .filter(|_| arted < ART_SONGS && in_time())
                .and_then(|remote| {
                    arted += 1;
                    store_art(&remote)
                })
                .filter(|path| is_local_art(path));
            songs.push(SoundCloudSong {
                track: TrackMeta {
                    identity: TrackIdentity::SoundCloud(link),
                    library_id: None,
                    title,
                    artist,
                    album: playlist_title.clone(),
                    duration_ms: None,
                },
                thumbnail_url,
            });
        }
        let queued = songs.len() as u32;
        let omitted = skipped.len().saturating_sub(MAX_SOUNDCLOUD_SKIPPED) as u32;
        skipped.truncate(MAX_SOUNDCLOUD_SKIPPED);
        ResolvedPlaylist {
            epoch: self.epoch,
            plays: self.plays,
            command: (!songs.is_empty()).then_some(Command::QueueSoundCloudPlaylist {
                title: playlist_title,
                songs,
                placement: self.placement,
            }),
            summary: Outbound::SoundCloudPlaylist {
                queued,
                total: self.total,
                skipped,
                omitted,
                capped,
            },
        }
    }
}

impl Router {
    /// The playlist link the page asked for, once, for the shell to list. The lookup holds the one-link slot until the
    /// playlist is settled.
    pub fn take_soundcloud_list(&mut self) -> Option<ListRequest> {
        let (permalink, placement, plays) = self.soundcloud.list_request.take()?;
        self.soundcloud.in_flight = true;
        self.soundcloud.last_list = self.soundcloud.last_list.wrapping_add(1).max(1);
        let id = self.soundcloud.last_list;
        self.soundcloud.listing = Some(Waiting {
            id,
            epoch: self.soundcloud.epoch,
            permalink: permalink.clone(),
            placement,
            plays,
        });
        Some(ListRequest { id, permalink })
    }

    /// The shell could not take the list request, or the worker could not start.
    pub fn soundcloud_list_start_failed(&mut self) -> Vec<Outbound> {
        self.soundcloud.listing = None;
        self.soundcloud.in_flight = false;
        vec![Outbound::Error {
            code: IpcError::SoundCloudLookupFailed,
        }]
    }

    /// The shell's answer for a playlist. Only the answer to the request still waited for counts.
    pub fn soundcloud_listed(&mut self, listing: Listing) -> Listed {
        let id = match &listing {
            Listing::Failed { id } | Listing::Members { id, .. } => *id,
        };
        let Some(waiting) = self.soundcloud.listing.take_if(|waiting| waiting.id == id) else {
            return Listed::Ignore;
        };
        if waiting.epoch != self.soundcloud.epoch {
            // The page started over (a sign-out): this answer is for nobody.
            self.soundcloud.in_flight = false;
            return Listed::Ignore;
        }
        match listing {
            Listing::Failed { .. } => {
                self.soundcloud.in_flight = false;
                Listed::Done(vec![Outbound::Error {
                    code: IpcError::SoundCloudLookupFailed,
                }])
            }
            Listing::Members { total, members, .. } => Listed::Resolve(PlaylistRequest {
                epoch: waiting.epoch,
                placement: waiting.placement,
                plays: waiting.plays,
                permalink: waiting.permalink,
                total,
                members,
            }),
        }
    }

    pub fn finish_soundcloud_playlist(&mut self, result: ResolvedPlaylist) -> Vec<Outbound> {
        self.soundcloud.in_flight = false;
        if result.epoch != self.soundcloud.epoch {
            return Vec::new();
        }
        let mut out = Vec::new();
        if let Some(mut command) = result.command {
            if result.plays != self.soundcloud.plays {
                keep_the_later_choice(&mut command);
            }
            if self.session.validate(&command).is_err() {
                return vec![Outbound::Error {
                    code: IpcError::NotAllowed,
                }];
            }
            out.extend(self.queue_resolved_link(command));
        }
        out.push(result.summary);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HostMode;
    use banana_api::{ApiError, soundcloud::Url};
    use banana_core::{
        player::{PlayerCommand, PlayerReport},
        session::QueueSnapshot,
    };
    use banana_ipc::Inbound;
    use std::cell::RefCell;

    const LOCAL_ART: &str = "/art/0123456789abcdef0123456789abcdef.jpg";
    const LIST: &str = "https://soundcloud.com/curator/sets/mix";

    fn link(path: &str) -> Permalink {
        Permalink::parse(&format!("https://soundcloud.com/{path}")).unwrap()
    }

    fn member(path: &str, title: &str, uploader: &str) -> Member {
        Member {
            permalink: Some(link(path)),
            title: title.to_owned().into(),
            uploader: uploader.to_owned().into(),
            artwork: None,
            access: Access::Playable,
        }
    }

    /// oEmbed answers by page: a known song gets its credit, anything else fails.
    struct Oembed {
        asked: RefCell<Vec<String>>,
    }

    impl Oembed {
        fn new() -> Self {
            Self {
                asked: RefCell::default(),
            }
        }
    }

    impl OEmbedFetcher for Oembed {
        fn fetch(&self, url: &Url) -> Result<Vec<u8>, ApiError> {
            let page = url
                .query_pairs()
                .find(|(key, _)| key == "url")
                .map(|(_, value)| value.into_owned())
                .unwrap();
            self.asked.borrow_mut().push(page.clone());
            match page.as_str() {
                LIST => Ok(br#"{"title":"Road Mix","author_name":"Curator"}"#.to_vec()),
                "https://soundcloud.com/ana/bare" => Ok(
                    br#"{"title":"Bare song","author_name":"Ana","thumbnail_url":"https://i1.sndcdn.com/artworks-bare.jpg"}"#
                        .to_vec(),
                ),
                _ => Err(ApiError::NotFound),
            }
        }
    }

    fn router() -> Router {
        let mut router = Router::new(HostMode::Demo);
        router.enable_soundcloud();
        router
    }

    /// Asks for the playlist and hands the shell's answer back.
    fn listed(router: &mut Router, total: u32, members: Vec<Member>) -> Listed {
        assert!(
            router
                .relay(Inbound::AddSoundCloudLink(
                    Permalink::parse(LIST).unwrap(),
                    Default::default()
                ))
                .is_empty()
        );
        assert!(
            router.take_soundcloud_link().is_none(),
            "a playlist is not looked up as one song"
        );
        let request = router.take_soundcloud_list().unwrap();
        assert_eq!(request.permalink.as_str(), LIST);
        router.soundcloud_listed(Listing::Members {
            id: request.id,
            total,
            members,
        })
    }

    fn resolved(listed: Listed, fetcher: &Oembed) -> ResolvedPlaylist {
        let Listed::Resolve(request) = listed else {
            panic!("expected songs to settle, got {listed:?}");
        };
        request.resolve_within(fetcher, |_| Some(LOCAL_ART.to_owned()), BUDGET)
    }

    fn summary(out: &[Outbound]) -> (u32, u32, Vec<(u32, SoundCloudSkipReason)>, u32, bool) {
        let Some(Outbound::SoundCloudPlaylist {
            queued,
            total,
            skipped,
            omitted,
            capped,
        }) = out.last()
        else {
            panic!("expected a playlist summary, got {out:?}");
        };
        let rows = skipped.iter().map(|s| (s.position, s.reason)).collect();
        (*queued, *total, rows, *omitted, *capped)
    }

    fn up_next(router: &Router) -> Vec<(String, String, String)> {
        let QueueSnapshot::Open { picks, .. } = router.snapshot() else {
            panic!("open queue");
        };
        picks
            .iter()
            .map(|view| {
                let TrackIdentity::SoundCloud(link) = &view.entry.track.identity else {
                    panic!("a SoundCloud entry");
                };
                (
                    link.as_str().to_owned(),
                    view.entry.track.title.as_str().to_owned(),
                    view.entry.track.artist.as_str().to_owned(),
                )
            })
            .collect()
    }

    #[test]
    fn a_playlist_queues_each_song_with_its_own_uploader_in_playlist_order() {
        let mut router = router();
        let fetcher = Oembed::new();
        let members = vec![
            member("one/first", "First", "Uploader One"),
            // The widget listed no title or uploader for this one: oEmbed answers for its page.
            member("ana/bare", "", ""),
            member("two/third", "Third", "Uploader Two"),
        ];
        let result = resolved(listed(&mut router, 3, members), &fetcher);
        // Only the playlist's and the bare song's pages are asked for.
        assert_eq!(
            *fetcher.asked.borrow(),
            [LIST, "https://soundcloud.com/ana/bare"]
        );
        let out = router.finish_soundcloud_playlist(result);
        assert_eq!(summary(&out), (3, 3, Vec::new(), 0, false));
        assert_eq!(
            up_next(&router),
            [
                ("https://soundcloud.com/one/first", "First", "Uploader One"),
                ("https://soundcloud.com/ana/bare", "Bare song", "Ana"),
                ("https://soundcloud.com/two/third", "Third", "Uploader Two"),
            ]
            .map(|(l, t, a)| (l.to_owned(), t.to_owned(), a.to_owned()))
        );
        // The slot is free again for the next link.
        assert!(
            router
                .relay(Inbound::AddSoundCloudLink(link("a/b"), Default::default()))
                .is_empty()
        );
    }

    #[test]
    fn a_song_that_cannot_be_credited_or_played_is_left_out_with_its_reason() {
        let mut router = router();
        let fetcher = Oembed::new();
        let mut preview = member("a/preview", "Preview song", "Someone");
        preview.access = Access::Preview;
        let mut blocked = member("a/blocked", "Blocked song", "Someone");
        blocked.access = Access::Blocked;
        let mut private = member("a/private", "Private song", "Someone");
        private.permalink = None;
        let members = vec![
            member("a/good", "Good", "Someone"),
            preview,
            blocked,
            private,
            // No title or uploader listed and oEmbed cannot name it: never queued blank.
            member("a/unknown", "", ""),
            member("a/also-good", "Also good", "Someone"),
        ];
        let result = resolved(listed(&mut router, 6, members), &fetcher);
        let out = router.finish_soundcloud_playlist(result);
        assert_eq!(
            summary(&out),
            (
                2,
                6,
                vec![
                    (2, SoundCloudSkipReason::Preview),
                    (3, SoundCloudSkipReason::Unavailable),
                    (4, SoundCloudSkipReason::Unavailable),
                    (5, SoundCloudSkipReason::Credit),
                ],
                0,
                false
            )
        );
        let titles: Vec<_> = up_next(&router).into_iter().map(|row| row.1).collect();
        assert_eq!(titles, ["Good", "Also good"]);
        for (_, _, artist) in up_next(&router) {
            assert!(!artist.is_empty());
        }
    }

    #[test]
    fn nothing_is_queued_when_no_song_can_be_used_and_the_page_is_told_why() {
        let mut router = router();
        let mut preview = member("a/preview", "Preview song", "Someone");
        preview.access = Access::Preview;
        let result = resolved(listed(&mut router, 1, vec![preview]), &Oembed::new());
        let out = router.finish_soundcloud_playlist(result);
        assert_eq!(
            summary(&out),
            (0, 1, vec![(1, SoundCloudSkipReason::Preview)], 0, false)
        );
        assert!(up_next(&router).is_empty());
        // An empty answer is a failed lookup, not a success with no songs.
        let mut router = self::router();
        let result = resolved(listed(&mut router, 0, Vec::new()), &Oembed::new());
        assert!(matches!(
            router.finish_soundcloud_playlist(result).as_slice(),
            [Outbound::Error {
                code: IpcError::SoundCloudLookupFailed
            }]
        ));
    }

    #[test]
    fn a_long_playlist_gives_its_first_songs_and_names_only_some_it_left_out() {
        let mut router = router();
        let members: Vec<_> = (0..130)
            .map(|n| {
                let mut song = member(&format!("a/song-{n}"), &format!("Song {n}"), "Someone");
                if n < 12 {
                    song.access = Access::Preview;
                }
                song
            })
            .collect();
        let result = resolved(listed(&mut router, 130, members), &Oembed::new());
        let out = router.finish_soundcloud_playlist(result);
        let (queued, total, named, omitted, capped) = summary(&out);
        assert_eq!((queued, total, capped), (88, 130, true));
        assert_eq!(named.len(), MAX_SOUNDCLOUD_SKIPPED);
        assert_eq!(omitted, 12 - MAX_SOUNDCLOUD_SKIPPED as u32);
        assert_eq!(up_next(&router).len(), 88);
    }

    #[test]
    fn details_are_only_asked_for_within_the_time_allowed() {
        let mut router = router();
        let fetcher = Oembed::new();
        let members = vec![member("ana/bare", "", ""), member("a/ok", "Ok", "Someone")];
        let Listed::Resolve(request) = listed(&mut router, 2, members) else {
            panic!("songs to settle");
        };
        let result = request.resolve_within(&fetcher, |_| None, Duration::ZERO);
        assert!(fetcher.asked.borrow().is_empty(), "no time, no questions");
        let out = router.finish_soundcloud_playlist(result);
        // The song that needed an answer is left out; the one listed in full is kept.
        assert_eq!(
            summary(&out),
            (1, 2, vec![(1, SoundCloudSkipReason::Credit)], 0, false)
        );
    }

    #[test]
    fn only_the_answer_waited_for_counts_and_a_failed_listing_frees_the_slot() {
        let mut router = router();
        router.relay(Inbound::AddSoundCloudLink(
            Permalink::parse(LIST).unwrap(),
            Default::default(),
        ));
        let request = router.take_soundcloud_list().unwrap();
        // Busy while the shell lists it.
        assert!(matches!(
            router
                .relay(Inbound::AddSoundCloudLink(link("a/b"), Default::default()))
                .as_slice(),
            [Outbound::Error {
                code: IpcError::SoundCloudLookupBusy
            }]
        ));
        assert!(matches!(
            router.soundcloud_listed(Listing::Failed { id: request.id + 1 }),
            Listed::Ignore
        ));
        let Listed::Done(out) = router.soundcloud_listed(Listing::Failed { id: request.id }) else {
            panic!("a failed listing ends the lookup");
        };
        assert!(matches!(
            out.as_slice(),
            [Outbound::Error {
                code: IpcError::SoundCloudLookupFailed
            }]
        ));
        // A second answer for it is ignored, and the slot is free.
        assert!(matches!(
            router.soundcloud_listed(Listing::Failed { id: request.id }),
            Listed::Ignore
        ));
        assert!(
            router
                .relay(Inbound::AddSoundCloudLink(link("a/b"), Default::default()))
                .is_empty()
        );
    }

    #[test]
    fn a_playlist_answer_cannot_cross_a_sign_out() {
        let mut router = router();
        router.relay(Inbound::AddSoundCloudLink(
            Permalink::parse(LIST).unwrap(),
            Default::default(),
        ));
        let request = router.take_soundcloud_list().unwrap();
        router.relay(Inbound::SignOut);
        assert!(matches!(
            router.soundcloud_listed(Listing::Members {
                id: request.id,
                total: 1,
                members: vec![member("a/b", "B", "Someone")],
            }),
            Listed::Ignore
        ));
        // Same for a playlist settled on the worker while the page signed out.
        let mut router = self::router();
        let result = resolved(
            listed(&mut router, 1, vec![member("a/b", "B", "Someone")]),
            &Oembed::new(),
        );
        router.relay(Inbound::SignOut);
        assert!(router.finish_soundcloud_playlist(result).is_empty());
    }

    #[test]
    fn the_page_cannot_queue_a_playlist_itself() {
        let song = SoundCloudSong {
            track: TrackMeta {
                identity: TrackIdentity::SoundCloud(link("a/b")),
                library_id: None,
                title: "B".to_owned().into(),
                artist: "Someone".to_owned().into(),
                album: None,
                duration_ms: None,
            },
            thumbnail_url: None,
        };
        for mode in [HostMode::Demo, HostMode::HeadlessTest] {
            let mut router = Router::new(mode);
            router.enable_soundcloud();
            assert!(matches!(
                router
                    .relay(Inbound::Command(Command::QueueSoundCloudPlaylist {
                        title: None,
                        songs: vec![song.clone()],
                        placement: Default::default(),
                    }))
                    .as_slice(),
                [Outbound::Error {
                    code: IpcError::NotAllowed
                }]
            ));
        }
    }

    /// The songs of a playlist hand over one to the next by themselves, like single pasted tracks.
    #[test]
    fn the_queue_moves_on_by_itself_from_one_playlist_song_to_the_next() {
        let mut router = router();
        let members = vec![
            member("one/first", "First", "Uploader One"),
            member("two/second", "Second", "Uploader Two"),
            member("three/third", "Third", "Uploader Three"),
        ];
        let result = resolved(listed(&mut router, 3, members), &Oembed::new());
        router.finish_soundcloud_playlist(result);
        router.relay(Inbound::Command(Command::TogglePlay));
        let mut now = 1_000;
        for (title, uploader) in [
            ("First", "Uploader One"),
            ("Second", "Uploader Two"),
            ("Third", "Uploader Three"),
        ] {
            let commands = router.take_soundcloud_commands();
            let Some(PlayerCommand::LoadWindow(window)) = commands
                .iter()
                .find(|command| matches!(command, PlayerCommand::LoadWindow(_)))
            else {
                panic!("expected a SoundCloud load for {title}, got {commands:?}");
            };
            let entry = window.current.as_ref().unwrap().entry;
            let QueueSnapshot::Open {
                current: Some(current),
                ..
            } = router.snapshot()
            else {
                panic!("a current song");
            };
            // The credit is already the song's own before its audio starts.
            assert_eq!(current.entry.track.title.as_str(), title);
            assert_eq!(current.entry.track.artist.as_str(), uploader);
            router.report_soundcloud(PlayerReport::Accepted {
                entry,
                rev: window.rev,
            });
            router.report_soundcloud(PlayerReport::Started { entry });
            router.report_soundcloud(PlayerReport::Ended { entry });
            now += 250;
            router.tick(now);
        }
        let QueueSnapshot::Open { playing, .. } = router.snapshot() else {
            panic!("open queue");
        };
        assert!(!playing, "the queue ends after the last song");
    }
}
