use super::Router;
use banana_api::{
    ApiError,
    soundcloud::{self, OEmbedFetcher, Permalink},
};
use banana_core::{
    ids::{EntryId, TrackIdentity},
    player::{PlayerCommand, PlayerReport, PlayerWindow, WindowSlot},
    session::{Command, Input, SoundCloudPlacement},
    track::TrackMeta,
};
use banana_ipc::{IpcError, Outbound};

#[derive(Debug)]
pub struct LinkRequest {
    epoch: u64,
    pub permalink: Permalink,
    placement: SoundCloudPlacement,
}

#[derive(Debug)]
pub struct ResolvedLink {
    epoch: u64,
    result: Result<Command, ApiError>,
}

/// Runs on the shell's bounded metadata worker, never on the router thread.
///
/// `store_art` receives the validated remote artwork URL and returns the local
/// art route path it is served under (`/art/<32 hex>.jpg|png`), or `None`. The
/// main page only allows same-origin images, so a remote URL never reaches it.
pub fn resolve_link(
    request: LinkRequest,
    fetcher: &impl OEmbedFetcher,
    store_art: impl FnOnce(&str) -> Option<String>,
) -> ResolvedLink {
    let metadata = soundcloud::metadata(fetcher, &request.permalink);
    request.resolve(metadata, store_art)
}

/// The exact form of a local artwork path the page may load.
fn is_local_art(path: &str) -> bool {
    let Some(rest) = path.as_bytes().strip_prefix(b"/art/") else {
        return false;
    };
    rest.len() == 36
        && rest[..32]
            .iter()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        && matches!(&rest[32..], b".jpg" | b".png")
}

impl LinkRequest {
    fn resolve(
        self,
        metadata: Result<soundcloud::Metadata, ApiError>,
        store_art: impl FnOnce(&str) -> Option<String>,
    ) -> ResolvedLink {
        let result = metadata.map(|metadata| Command::QueueSoundCloud {
            track: TrackMeta {
                identity: TrackIdentity::SoundCloud(self.permalink),
                library_id: None,
                title: metadata.title,
                artist: metadata.author,
                album: None,
                duration_ms: None,
            },
            thumbnail_url: metadata
                .thumbnail_url
                .as_deref()
                .and_then(store_art)
                .filter(|path| is_local_art(path)),
            placement: self.placement,
        });
        ResolvedLink {
            epoch: self.epoch,
            result,
        }
    }
}

#[derive(Default)]
pub(super) struct SoundCloud {
    pub(super) enabled: bool,
    pub(super) active: Option<EntryId>,
    commands: Vec<PlayerCommand>,
    request: Option<(Permalink, SoundCloudPlacement)>,
    in_flight: bool,
    epoch: u64,
}

impl Router {
    pub fn enable_soundcloud(&mut self) {
        self.soundcloud.enabled = true;
    }

    pub fn take_soundcloud_link(&mut self) -> Option<LinkRequest> {
        let (permalink, placement) = self.soundcloud.request.take()?;
        self.soundcloud.in_flight = true;
        Some(LinkRequest {
            epoch: self.soundcloud.epoch,
            permalink,
            placement,
        })
    }

    pub fn finish_soundcloud_link(&mut self, result: ResolvedLink) -> Vec<Outbound> {
        self.soundcloud.in_flight = false;
        if result.epoch != self.soundcloud.epoch {
            return Vec::new();
        }
        match result.result {
            Ok(command) => self.session.validate(&command).map_or_else(
                |_| {
                    vec![Outbound::Error {
                        code: IpcError::NotAllowed,
                    }]
                },
                |()| {
                    // A track that starts now ends any artist play still filling the queue, like any other play now.
                    if matches!(
                        command,
                        Command::QueueSoundCloud {
                            placement: SoundCloudPlacement::Now,
                            ..
                        }
                    ) {
                        self.cancel_artist_play();
                    }
                    self.apply(Input::Command(command)).0
                },
            ),
            Err(_) => vec![Outbound::Error {
                code: IpcError::SoundCloudLookupFailed,
            }],
        }
    }

    pub fn soundcloud_lookup_start_failed(&mut self) -> Vec<Outbound> {
        self.soundcloud.in_flight = false;
        vec![Outbound::Error {
            code: IpcError::SoundCloudLookupFailed,
        }]
    }

    pub fn take_soundcloud_commands(&mut self) -> Vec<PlayerCommand> {
        std::mem::take(&mut self.soundcloud.commands)
    }

    pub fn report_soundcloud(&mut self, report: PlayerReport) -> Vec<Outbound> {
        let entry = match report {
            PlayerReport::Accepted { entry, .. }
            | PlayerReport::Started { entry }
            | PlayerReport::Paused { entry, .. }
            | PlayerReport::Duration { entry, .. }
            | PlayerReport::Sound { entry, .. }
            | PlayerReport::Position { entry, .. }
            | PlayerReport::Ended { entry }
            | PlayerReport::Failed { entry, .. } => entry,
            _ => return Vec::new(),
        };
        if self.soundcloud.active != Some(entry) {
            return Vec::new();
        }
        if matches!(report, PlayerReport::Failed { .. }) {
            self.soundcloud.commands.push(PlayerCommand::ResetSession);
        }
        self.apply(Input::Player(report)).0
    }
}

impl SoundCloud {
    pub(super) fn invalidate_links(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.request = None;
    }

    pub(super) fn request_link(
        &mut self,
        permalink: Permalink,
        placement: SoundCloudPlacement,
    ) -> Vec<Outbound> {
        // A playlist's member credit only arrives from the widget after that
        // member has started playing, so a playlist could play with the
        // playlist's or the previous member's credit. Until a member's credit
        // can be resolved before its audio starts, only single tracks are
        // accepted: their credit comes from oEmbed before they are queued.
        if permalink.is_playlist() {
            return vec![Outbound::Error {
                code: IpcError::NotAllowed,
            }];
        }
        if self.in_flight || self.request.is_some() {
            return vec![Outbound::Error {
                code: IpcError::SoundCloudLookupBusy,
            }];
        }
        self.request = Some((permalink, placement));
        Vec::new()
    }

    /// The regular engine sees only the contiguous prefix before a SoundCloud
    /// item. It cannot buffer past the item or report a fake start for it.
    pub(super) fn route(
        &mut self,
        command: &PlayerCommand,
        unavailable: bool,
    ) -> Option<PlayerCommand> {
        match command {
            PlayerCommand::LoadWindow(window) => {
                let current = window.current.as_ref().filter(|slot| is_soundcloud(slot));
                let previous = std::mem::replace(&mut self.active, current.map(|slot| slot.entry));
                if let Some(slot) = current {
                    if unavailable {
                        self.commands.push(PlayerCommand::ResetSession);
                    } else {
                        self.commands.push(PlayerCommand::LoadWindow(PlayerWindow {
                            current: Some(slot.clone()),
                            next: [None, None],
                            ..window.clone()
                        }));
                    }
                    return previous.is_none().then_some({
                        PlayerCommand::LoadWindow(PlayerWindow {
                            current: None,
                            next: [None, None],
                            playing: false,
                            position_ms: 0,
                            rev: window.rev,
                        })
                    });
                }
                if previous.is_some() {
                    self.commands.push(PlayerCommand::ResetSession);
                }
                let mut window = window.clone();
                if let Some(index) = window
                    .next
                    .iter()
                    .position(|slot| slot.as_ref().is_some_and(is_soundcloud))
                {
                    window.next[index..].fill(None);
                }
                Some(PlayerCommand::LoadWindow(window))
            }
            PlayerCommand::ResetSession => {
                if self.active.take().is_some() {
                    self.commands.push(PlayerCommand::ResetSession);
                }
                Some(PlayerCommand::ResetSession)
            }
            PlayerCommand::SetVolume { .. } => {
                if self.enabled {
                    self.commands.push(command.clone());
                }
                Some(command.clone())
            }
            _ if self.active.is_some() => {
                if !unavailable {
                    self.commands.push(command.clone());
                }
                None
            }
            _ => Some(command.clone()),
        }
    }
}

fn is_soundcloud(slot: &WindowSlot) -> bool {
    matches!(slot.track.identity, TrackIdentity::SoundCloud(_))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HostMode;
    use banana_core::{player::Availability, session::QueueSnapshot};
    use banana_ipc::Inbound;

    fn request(router: &mut Router) -> LinkRequest {
        let link = Permalink::parse("https://soundcloud.com/uploader/mix").unwrap();
        assert!(
            router
                .relay(Inbound::AddSoundCloudLink(link, Default::default()))
                .is_empty()
        );
        router.take_soundcloud_link().unwrap()
    }

    fn current(router: &Router) -> Option<(banana_core::session::EntryView, bool)> {
        match router.snapshot() {
            QueueSnapshot::Open {
                current, playing, ..
            } => current.map(|view| (view, playing)),
            QueueSnapshot::Locked { .. } => None,
        }
    }

    #[test]
    fn playlist_links_are_refused_until_member_credit_can_precede_playback() {
        for mode in [HostMode::Demo, HostMode::Local] {
            let mut router = Router::new(mode);
            router.enable_soundcloud();
            let playlist = Permalink::parse("https://soundcloud.com/curator/sets/mix").unwrap();
            assert!(matches!(
                router
                    .relay(Inbound::AddSoundCloudLink(playlist, Default::default()))
                    .as_slice(),
                [Outbound::Error {
                    code: IpcError::NotAllowed
                }]
            ));
            assert!(router.take_soundcloud_link().is_none(), "no lookup starts");
            assert!(
                matches!(router.snapshot(), QueueSnapshot::Open { current: None, ref picks, .. } if picks.is_empty())
            );
            router.relay(Inbound::Command(Command::TogglePlay));
            assert!(
                router.take_soundcloud_commands().is_empty(),
                "nothing loads"
            );
            // A refused playlist does not hold the one-at-a-time slot.
            assert!(
                router
                    .relay(Inbound::AddSoundCloudLink(
                        Permalink::parse("https://soundcloud.com/artist/song").unwrap(),
                        Default::default()
                    ))
                    .is_empty()
            );
        }
    }

    /// Every SoundCloud item that reaches playing shows the credit resolved for
    /// its own link before it was queued, and a widget sound report cannot
    /// change a track's credit afterwards.
    #[test]
    fn a_track_plays_only_with_its_own_credit_resolved_before_playback() {
        let mut router = Router::new(HostMode::Demo);
        router.enable_soundcloud();
        let credits = [
            ("https://soundcloud.com/first/one", "First uploader"),
            ("https://soundcloud.com/second/two", "Second uploader"),
        ];
        for (link, author) in credits {
            let link = Permalink::parse(link).unwrap();
            assert!(
                router
                    .relay(Inbound::AddSoundCloudLink(link, Default::default()))
                    .is_empty()
            );
            let pending = router.take_soundcloud_link().unwrap();
            router.finish_soundcloud_link(pending.resolve(
                Ok(soundcloud::Metadata {
                    title: format!("Song by {author}").into(),
                    author: author.to_owned().into(),
                    thumbnail_url: None,
                }),
                |_| None,
            ));
        }
        let credit_of = |view: &banana_core::session::EntryView| {
            let TrackIdentity::SoundCloud(link) = &view.entry.track.identity else {
                panic!("a SoundCloud entry");
            };
            credits
                .iter()
                .find(|(known, _)| *known == link.as_str())
                .map(|(_, author)| *author)
                .expect("a queued link")
        };
        router.relay(Inbound::Command(Command::TogglePlay));
        for _ in 0..credits.len() {
            let commands = router.take_soundcloud_commands();
            let Some(PlayerCommand::LoadWindow(window)) = commands
                .iter()
                .find(|command| matches!(command, PlayerCommand::LoadWindow(_)))
            else {
                panic!("expected a SoundCloud load, got {commands:?}");
            };
            let entry = window.current.as_ref().unwrap().entry;
            let (view, playing) = current(&router).unwrap();
            assert!(!playing, "not playing before the widget starts");
            let expected = credit_of(&view);
            assert_eq!(view.entry.track.artist.as_str(), expected);
            // A late or stale widget credit is ignored for a single track.
            router.report_soundcloud(PlayerReport::Sound {
                entry,
                title: "Stale".to_owned().into(),
                uploader: "Previous uploader".to_owned().into(),
                permalink: None,
            });
            router.report_soundcloud(PlayerReport::Accepted {
                entry,
                rev: window.rev,
            });
            router.report_soundcloud(PlayerReport::Started { entry });
            let (view, playing) = current(&router).unwrap();
            assert!(playing);
            assert_eq!(view.entry.id, entry);
            assert_eq!(view.entry.track.artist.as_str(), expected);
            assert_ne!(view.entry.track.title.as_str(), "Stale");
            router.report_soundcloud(PlayerReport::Ended { entry });
            router.tick(1_000);
        }
    }

    const LOCAL_ART: &str = "/art/0123456789abcdef0123456789abcdef.jpg";

    fn metadata() -> Result<soundcloud::Metadata, ApiError> {
        Ok(soundcloud::Metadata {
            title: "Mix <live>".to_owned().into(),
            author: "Uploader & friends".to_owned().into(),
            thumbnail_url: Some("https://i1.sndcdn.com/artworks-mix.jpg".into()),
        })
    }

    fn resolve(request: LinkRequest) -> ResolvedLink {
        request.resolve(metadata(), |remote| {
            assert_eq!(remote, "https://i1.sndcdn.com/artworks-mix.jpg");
            Some(LOCAL_ART.to_owned())
        })
    }

    fn thumbnail(resolved: ResolvedLink) -> Option<String> {
        match resolved.result {
            Ok(Command::QueueSoundCloud { thumbnail_url, .. }) => thumbnail_url,
            other => panic!("expected a queued link, got {other:?}"),
        }
    }

    #[test]
    fn only_a_local_art_path_reaches_the_queue() {
        let mut router = Router::new(HostMode::Demo);
        router.enable_soundcloud();
        assert_eq!(
            thumbnail(resolve(request(&mut router))).as_deref(),
            Some(LOCAL_ART)
        );
        for stored in [
            None,
            Some("https://i1.sndcdn.com/artworks-mix.jpg"),
            Some("/art/0123456789abcdef0123456789abcdef.gif"),
            Some("/art/0123456789ABCDEF0123456789abcdef.jpg"),
            Some("/art/0123456789abcdef0123456789abcde\u{e9}.jpg"),
            Some("/art/../0123456789abcdef0123456789ab.jpg"),
        ] {
            router.soundcloud.in_flight = false;
            let pending = request(&mut router);
            let resolved = pending.resolve(metadata(), |_| stored.map(str::to_owned));
            assert_eq!(thumbnail(resolved), None, "{stored:?}");
        }
    }

    #[test]
    fn page_commands_cannot_play_a_soundcloud_identity() {
        let link = Permalink::parse("https://soundcloud.com/artist/song").unwrap();
        let track = TrackMeta {
            identity: TrackIdentity::SoundCloud(link),
            library_id: None,
            title: "Song".to_owned().into(),
            artist: "Artist".to_owned().into(),
            album: None,
            duration_ms: None,
        };
        // Demo and HeadlessTest accept other page identities, so only the
        // SoundCloud arm in prepare_track rejects these.
        for mode in [HostMode::Demo, HostMode::HeadlessTest] {
            let mut router = Router::new(mode);
            router.enable_soundcloud();
            for command in [
                Command::PlayNow {
                    track: track.clone(),
                    origin: banana_core::queue::Origin::Pick,
                },
                Command::PlayNext {
                    track: track.clone(),
                },
            ] {
                assert!(
                    matches!(
                        router.relay(Inbound::Command(command)).as_slice(),
                        [Outbound::Error {
                            code: IpcError::NotAllowed
                        }]
                    ),
                    "{mode:?}"
                );
            }
            assert!(router.take_soundcloud_commands().is_empty());
        }
    }

    /// Dormant until playlists are accepted again: the data path a later slice
    /// needs, reached here only by going around `request_link`'s refusal.
    #[test]
    fn dormant_playlist_sound_report_maps_onto_the_playlist_entry() {
        let mut router = Router::new(HostMode::Demo);
        router.enable_soundcloud();
        let pending = LinkRequest {
            epoch: router.soundcloud.epoch,
            permalink: Permalink::parse("https://soundcloud.com/uploader/sets/mix").unwrap(),
            placement: SoundCloudPlacement::Next,
        };
        router.finish_soundcloud_link(resolve(pending));
        router.relay(Inbound::Command(Command::TogglePlay));
        let commands = router.take_soundcloud_commands();
        let [PlayerCommand::LoadWindow(window)] = commands.as_slice() else {
            panic!("expected one SoundCloud load");
        };
        let entry = window.current.as_ref().unwrap().entry;
        let sound = Permalink::parse("https://soundcloud.com/guest/first-song").unwrap();
        router.report_soundcloud(PlayerReport::Sound {
            entry,
            title: "First <song>".to_owned().into(),
            uploader: "Guest".to_owned().into(),
            permalink: Some(sound.clone()),
        });
        let QueueSnapshot::Open {
            current: Some(current),
            ..
        } = router.snapshot()
        else {
            panic!("open queue with a current entry");
        };
        let track = &current.entry.track;
        assert_eq!(track.title.as_str(), "First <song>");
        assert_eq!(track.artist.as_str(), "Guest");
        assert_eq!(
            track.album.as_ref().map(|album| album.as_str()),
            Some("Mix <live>")
        );
        assert!(matches!(&track.identity, TrackIdentity::SoundCloud(link) if link.is_playlist()));
        assert!(matches!(
            &current.entry.origin,
            banana_core::queue::Origin::SoundCloud { sound_url: Some(url), .. } if *url == sound
        ));
        // A later sound without a valid page drops the old link rather than
        // crediting the wrong work; the playlist title stays on the album line.
        router.report_soundcloud(PlayerReport::Sound {
            entry,
            title: "Second".to_owned().into(),
            uploader: "Other".to_owned().into(),
            permalink: None,
        });
        let QueueSnapshot::Open {
            current: Some(current),
            ..
        } = router.snapshot()
        else {
            panic!("open queue with a current entry");
        };
        assert_eq!(current.entry.track.artist.as_str(), "Other");
        assert_eq!(
            current
                .entry
                .track
                .album
                .as_ref()
                .map(|album| album.as_str()),
            Some("Mix <live>")
        );
        assert!(matches!(
            &current.entry.origin,
            banana_core::queue::Origin::SoundCloud {
                sound_url: None,
                ..
            }
        ));
    }

    #[test]
    fn link_is_disabled_by_default_and_results_cannot_cross_signout() {
        let mut router = Router::new(HostMode::Demo);
        let link = Permalink::parse("https://soundcloud.com/artist/song").unwrap();
        assert!(matches!(
            router
                .relay(Inbound::AddSoundCloudLink(link.clone(), Default::default()))
                .as_slice(),
            [Outbound::Error {
                code: IpcError::NotAllowed
            }]
        ));
        assert!(router.take_soundcloud_link().is_none());
        router.enable_soundcloud();
        let pending = request(&mut router);
        assert!(matches!(
            router
                .relay(Inbound::AddSoundCloudLink(link, Default::default()))
                .as_slice(),
            [Outbound::Error {
                code: IpcError::SoundCloudLookupBusy
            }]
        ));
        router.relay(Inbound::SignOut);
        assert!(router.finish_soundcloud_link(resolve(pending)).is_empty());
        assert!(matches!(router.snapshot(), QueueSnapshot::Locked { .. }));
    }

    #[test]
    fn resolved_link_requires_widget_confirmation_and_routes_transport() {
        for mode in [HostMode::Demo, HostMode::Local] {
            let mut router = Router::new(mode);
            router.enable_soundcloud();
            let pending = request(&mut router);
            router.finish_soundcloud_link(resolve(pending));
            let QueueSnapshot::Open { picks, .. } = router.snapshot() else {
                panic!("open queue")
            };
            let entry = &picks[0].entry;
            assert_eq!(entry.track.title.as_str(), "Mix <live>");
            assert_eq!(entry.track.artist.as_str(), "Uploader & friends");
            assert!(
                matches!(&entry.track.identity, TrackIdentity::SoundCloud(link) if !link.is_playlist())
            );
            assert!(matches!(
                &entry.origin,
                banana_core::queue::Origin::SoundCloud {
                    thumbnail_url: Some(path),
                    sound_url: None,
                    queued: false,
                } if path == LOCAL_ART
            ));
            assert!(router.take_soundcloud_commands().is_empty());

            router.relay(Inbound::Command(Command::TogglePlay));
            let commands = router.take_soundcloud_commands();
            let [PlayerCommand::LoadWindow(window)] = commands.as_slice() else {
                panic!("expected one SoundCloud load");
            };
            let entry = window.current.as_ref().unwrap().entry;
            assert!(window.playing);
            router.tick(5_000);
            assert!(
                matches!(router.snapshot(), QueueSnapshot::Open { current: Some(current), playing: false, .. }
                if current.availability == Availability::Checking)
            );

            router.report_soundcloud(PlayerReport::Accepted {
                entry,
                rev: window.rev,
            });
            router.report_soundcloud(PlayerReport::Started { entry });
            router.report_soundcloud(PlayerReport::Duration {
                entry,
                duration_ms: 120_000,
            });
            router.report_soundcloud(PlayerReport::Position {
                entry,
                position_ms: 31_000,
            });
            assert!(
                matches!(router.snapshot(), QueueSnapshot::Open { current: Some(current), position_ms: 31_000, playing: true, .. }
                if current.availability == Availability::Confirmed && current.entry.track.duration_ms == Some(120_000))
            );

            router.relay(Inbound::Command(Command::TogglePlay));
            assert_eq!(router.take_soundcloud_commands(), [PlayerCommand::Pause]);
            router.report_soundcloud(PlayerReport::Failed {
                entry,
                reason: banana_core::player::UnavailableReason::SoundCloudUnavailable,
            });
            assert_eq!(
                router.take_soundcloud_commands(),
                [PlayerCommand::ResetSession]
            );
            assert!(
                matches!(router.snapshot(), QueueSnapshot::Open { current: Some(current), playing: false, .. }
                if matches!(current.availability, Availability::Unavailable { .. }))
            );
            router.relay(Inbound::Command(Command::RetryEntry { entry }));
            assert!(matches!(
                router.take_soundcloud_commands().as_slice(),
                [PlayerCommand::LoadWindow(_)]
            ));
        }
    }
}

#[cfg(test)]
mod handoff_tests {
    use super::*;
    use crate::HostMode;
    use banana_core::{
        ids::CatalogId,
        queue::Origin,
        session::{QueueSnapshot, SoundCloudPlacement},
    };
    use banana_ipc::Inbound;

    fn track(name: &str) -> TrackMeta {
        TrackMeta {
            identity: TrackIdentity::Catalog(CatalogId::new(name).unwrap()),
            library_id: None,
            title: name.to_owned().into(),
            artist: "Artist".to_owned().into(),
            album: None,
            duration_ms: Some(10_000),
        }
    }

    /// Resolves one link the way the shell does and applies it.
    fn queue_link(router: &mut Router, placement: SoundCloudPlacement) {
        let permalink = Permalink::parse("https://soundcloud.com/artist/track").unwrap();
        assert!(
            router
                .relay(Inbound::AddSoundCloudLink(permalink, placement))
                .is_empty()
        );
        let request = router.take_soundcloud_link().unwrap();
        router.finish_soundcloud_link(request.resolve(
            Ok(soundcloud::Metadata {
                title: "Widget track".to_owned().into(),
                author: "Artist".to_owned().into(),
                thumbnail_url: None,
            }),
            |_| None,
        ));
    }

    fn titles(views: &[banana_core::session::EntryView]) -> Vec<&str> {
        views
            .iter()
            .map(|view| view.entry.track.title.as_str())
            .collect()
    }

    #[test]
    fn a_link_lands_where_the_page_asked_for() {
        let setup = || {
            let mut router = Router::new(HostMode::Demo);
            router.enable_soundcloud();
            router.relay(Inbound::Command(Command::PlayNow {
                track: track("playing"),
                origin: Origin::Pick,
            }));
            router.relay(Inbound::Command(Command::PlayNext {
                track: track("pick"),
            }));
            router.relay(Inbound::Command(Command::AddToEnd {
                track: track("queued"),
            }));
            router
        };
        let open = |router: &Router| match router.snapshot() {
            QueueSnapshot::Open {
                current,
                picks,
                tail,
                ..
            } => (current.expect("something plays"), picks, tail),
            QueueSnapshot::Locked { .. } => panic!("open queue"),
        };

        // Play next: in front of the picks already waiting.
        let mut router = setup();
        queue_link(&mut router, SoundCloudPlacement::Next);
        let (current, picks, tail) = open(&router);
        assert_eq!(current.entry.track.title.as_str(), "playing");
        assert_eq!(titles(&picks), ["Widget track", "pick"]);
        assert_eq!(titles(&tail), ["queued"]);

        // Add to queue: the last song, after everything else, and still a SoundCloud entry with its credit data.
        let mut router = setup();
        queue_link(&mut router, SoundCloudPlacement::End);
        let (current, picks, tail) = open(&router);
        assert_eq!(current.entry.track.title.as_str(), "playing");
        assert_eq!(titles(&picks), ["pick"]);
        assert_eq!(titles(&tail), ["queued", "Widget track"]);
        assert!(matches!(
            tail[1].entry.origin,
            Origin::SoundCloud { queued: true, .. }
        ));

        // Play now: it starts at once, the song that played goes to history, and the queue is untouched.
        let mut router = setup();
        queue_link(&mut router, SoundCloudPlacement::Now);
        let (current, picks, tail) = open(&router);
        assert_eq!(current.entry.track.title.as_str(), "Widget track");
        assert!(matches!(
            current.entry.origin,
            Origin::SoundCloud { queued: false, .. }
        ));
        assert_eq!(titles(&picks), ["pick"]);
        assert_eq!(titles(&tail), ["queued"]);
        let QueueSnapshot::Open {
            playing,
            has_history,
            ..
        } = router.snapshot()
        else {
            panic!("open queue")
        };
        assert!(has_history);
        // The widget starts it: until then the page is told it is not playing yet.
        assert!(!playing);
        assert_eq!(router.take_soundcloud_commands().len(), 1);
    }

    #[test]
    fn buffered_demo_track_cannot_skip_a_soundcloud_pick() {
        let mut router = Router::new(HostMode::Demo);
        router.enable_soundcloud();
        router.relay(Inbound::Command(Command::PlayNow {
            track: track("first"),
            origin: Origin::Pick,
        }));
        router.relay(Inbound::Command(Command::PlayNext {
            track: track("buffered"),
        }));
        router.tick(5_000);
        assert!(
            router
                .demo
                .as_ref()
                .unwrap()
                .engine
                .state()
                .buffered_next
                .is_some()
        );

        let permalink = Permalink::parse("https://soundcloud.com/artist/track").unwrap();
        router.relay(Inbound::AddSoundCloudLink(permalink, Default::default()));
        let request = router.take_soundcloud_link().unwrap();
        router.finish_soundcloud_link(request.resolve(
            Ok(soundcloud::Metadata {
                title: "Widget track".to_owned().into(),
                author: "Artist".to_owned().into(),
                thumbnail_url: None,
            }),
            |_| None,
        ));
        router.tick(10_000);
        let commands = router.take_soundcloud_commands();
        let [PlayerCommand::LoadWindow(window)] = commands.as_slice() else {
            panic!("expected a widget load");
        };
        let widget_id = window.current.as_ref().unwrap().entry;
        assert!(
            router
                .demo
                .as_ref()
                .unwrap()
                .engine
                .state()
                .current
                .is_none()
        );
        router.report_soundcloud(PlayerReport::Ended { entry: widget_id });
        router.tick(10_250);
        assert_eq!(
            router.take_soundcloud_commands(),
            [PlayerCommand::ResetSession]
        );
        assert!(
            matches!(router.snapshot(), QueueSnapshot::Open { current: Some(current), .. }
            if current.entry.track.title.as_str() == "buffered")
        );
    }
}
