mod playlist;

pub use playlist::{
    Access, ListRequest, Listed, Listing, MAX_LISTED_SONGS, MAX_PLAYLIST_SONGS, Member,
    PlaylistRequest, ResolvedPlaylist, resolve_playlist,
};

use super::Router;
use banana_api::{
    ApiError,
    soundcloud::{self, OEmbedFetcher, Permalink},
};
use banana_core::{
    ids::{EntryId, TrackIdentity},
    player::{PlayerCommand, PlayerReport, PlayerWindow, WindowSlot},
    queue::{KeepQueueChoice, Origin},
    session::{Command, Input, SoundCloudPlacement},
    track::TrackMeta,
};
use banana_ipc::{IpcError, Outbound};

/// Liked songs whose covers can wait at once, and how many are read together.
const MAX_ROW_COVERS: usize = 32;
const ROW_COVERS_AT_ONCE: usize = 3;

#[derive(Debug)]
pub struct LinkRequest {
    epoch: u64,
    pub permalink: Permalink,
    placement: SoundCloudPlacement,
    /// How many plays the page had started when it asked, so a later choice is not overruled by this one.
    plays: u64,
}

#[derive(Debug)]
pub struct ResolvedLink {
    epoch: u64,
    plays: u64,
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
            plays: self.plays,
            result,
        }
    }
}

/// Another song was started after this link was asked for: the link is still added, behind it, and does not take
/// over a choice the listener made later.
fn keep_the_later_choice(command: &mut Command) {
    if let Command::QueueSoundCloud { placement, .. }
    | Command::QueueSoundCloudPlaylist { placement, .. } = command
        && *placement == SoundCloudPlacement::Now
    {
        *placement = SoundCloudPlacement::Next;
    }
}

/// What a crossfade asks of the SoundCloud player, next to the [`PlayerCommand`]s. Gains are thousandths of the listener's
/// volume.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SoundCloudFade {
    /// How long before the end of a song the player of the next one is loaded.
    PrepareAhead(u32),
    /// Loads the player of a song that follows one of another player, or drops the one that was loaded.
    Prepare(Option<Permalink>),
    /// The song plays on as the tail, and the next command is for another one.
    Tail,
    Gain(u16),
    TailGain(u16),
    TailEnd,
}

#[derive(Default)]
pub(super) struct SoundCloud {
    pub(super) enabled: bool,
    pub(super) active: Option<EntryId>,
    commands: Vec<PlayerCommand>,
    /// The steps of a crossfade for the player, for before the commands and for after them.
    pub(super) lead: Vec<SoundCloudFade>,
    pub(super) fade: Vec<SoundCloudFade>,
    /// The crossfade length the player knows.
    pub(super) fade_ms: Option<u32>,
    /// The link waiting for the shell's lookup, where it goes, and the play count when it was asked for.
    request: Option<(Permalink, SoundCloudPlacement, u64)>,
    /// A playlist link waiting for the shell to list it (see [`playlist`]), with the same two.
    list_request: Option<(Permalink, SoundCloudPlacement, u64)>,
    /// The playlist the shell is listing.
    listing: Option<playlist::Waiting>,
    last_list: u32,
    in_flight: bool,
    /// Liked songs whose covers the page waits for: the link as the page wrote it, and as it is looked up.
    row_covers: std::collections::VecDeque<(String, Permalink)>,
    /// How many of them are being read now.
    row_reading: usize,
    /// The song the bigger cover was last considered for.
    cover_of: Option<EntryId>,
    epoch: u64,
    /// Counts the commands that start a song: a link asked for before one of them cannot start its own song after it.
    plays: u64,
}

impl Router {
    pub fn enable_soundcloud(&mut self) {
        self.soundcloud.enabled = true;
    }

    /// The page shows a liked song without a cover. A link that cannot be looked up is answered at once, with none.
    pub(super) fn want_soundcloud_row_cover(&mut self, link: String) -> Vec<Outbound> {
        match Permalink::parse(&link) {
            Ok(permalink)
                if self.soundcloud.enabled && self.soundcloud.row_covers.len() < MAX_ROW_COVERS =>
            {
                self.soundcloud.row_covers.push_back((link, permalink));
                Vec::new()
            }
            _ => vec![Outbound::SoundCloudCover {
                link,
                art_url: None,
            }],
        }
    }

    /// The next of those lookups for the shell, a few at a time. Each is answered with
    /// [`Self::finish_soundcloud_row_cover`].
    pub fn take_soundcloud_row_cover(&mut self) -> Option<(String, Permalink)> {
        if self.soundcloud.row_reading >= ROW_COVERS_AT_ONCE {
            return None;
        }
        let wanted = self.soundcloud.row_covers.pop_front()?;
        self.soundcloud.row_reading += 1;
        Some(wanted)
    }

    pub fn finish_soundcloud_row_cover(
        &mut self,
        link: String,
        path: Option<String>,
    ) -> Vec<Outbound> {
        self.soundcloud.row_reading = self.soundcloud.row_reading.saturating_sub(1);
        vec![Outbound::SoundCloudCover {
            link,
            art_url: path.filter(|path| is_local_art(path)),
        }]
    }

    pub fn take_soundcloud_link(&mut self) -> Option<LinkRequest> {
        let (permalink, placement, plays) = self.soundcloud.request.take()?;
        self.soundcloud.in_flight = true;
        Some(LinkRequest {
            epoch: self.soundcloud.epoch,
            permalink,
            placement,
            plays,
        })
    }

    pub fn finish_soundcloud_link(&mut self, result: ResolvedLink) -> Vec<Outbound> {
        self.soundcloud.in_flight = false;
        if result.epoch != self.soundcloud.epoch {
            return Vec::new();
        }
        let overruled = result.plays != self.soundcloud.plays;
        match result.result {
            Ok(mut command) => {
                if overruled {
                    keep_the_later_choice(&mut command);
                }
                if let Command::QueueSoundCloud { track, .. } = &command {
                    self.addons.name_as_answered(track);
                }
                self.queue_resolved_link(command)
            }
            Err(_) => vec![Outbound::Error {
                code: IpcError::SoundCloudLookupFailed,
            }],
        }
    }

    /// Queues a song that an add-on listed at once: the router's copy of the answer already has its title and uploader, so
    /// there is nothing to look up. `None` for a link no add-on named, also when a guest of Listen together did.
    pub(super) fn queue_listed_link(
        &mut self,
        permalink: &Permalink,
        placement: SoundCloudPlacement,
    ) -> Option<Vec<Outbound>> {
        let track = self
            .addons
            .named_track(&TrackIdentity::SoundCloud(permalink.clone()))?
            .clone();
        if placement == SoundCloudPlacement::Now {
            // A link asked for before this one cannot start its own song after it.
            self.soundcloud.plays = self.soundcloud.plays.wrapping_add(1);
        }
        Some(self.queue_resolved_link(Command::QueueSoundCloud {
            track,
            thumbnail_url: None,
            placement,
        }))
    }

    /// The song playing now, once, when it was queued by [`Self::queue_listed_link`]: the shell reads the cover a lookup
    /// would have given, which is bigger than the one in a list, and answers with [`Self::finish_soundcloud_cover`]. `held`
    /// says whether the picture at a path is still in memory.
    pub fn take_soundcloud_cover(&mut self, held: impl Fn(&str) -> bool) -> Option<Permalink> {
        if !self.soundcloud.enabled {
            return None;
        }
        let (current, _) = self.session.queue_entries();
        let entry = current?;
        if self.soundcloud.cover_of == Some(entry.id) {
            return None;
        }
        self.soundcloud.cover_of = Some(entry.id);
        let (
            TrackIdentity::SoundCloud(link),
            Origin::SoundCloud {
                thumbnail_url: None,
                ..
            },
        ) = (&entry.track.identity, &entry.origin)
        else {
            return None;
        };
        self.addons
            .wants_larger(&entry.track.identity, held)
            .then(|| link.clone())
    }

    /// The bigger cover of `permalink` is here, under its local art path. The queue shows it from the next tick.
    pub fn finish_soundcloud_cover(&mut self, permalink: Permalink, path: String) {
        self.addons
            .larger_cover(&TrackIdentity::SoundCloud(permalink), path);
    }

    fn queue_resolved_link(&mut self, command: Command) -> Vec<Outbound> {
        self.session.validate(&command).map_or_else(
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
                    } | Command::QueueSoundCloudPlaylist {
                        placement: SoundCloudPlacement::Now,
                        ..
                    }
                ) {
                    self.cancel_artist_play();
                }
                self.apply(Input::Command(command)).0
            },
        )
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

    /// The steps of a crossfade for before the commands of [`Self::take_soundcloud_commands`].
    pub fn take_soundcloud_lead(&mut self) -> Vec<SoundCloudFade> {
        std::mem::take(&mut self.soundcloud.lead)
    }

    /// The steps of a crossfade for after those commands.
    pub fn take_soundcloud_fade(&mut self) -> Vec<SoundCloudFade> {
        std::mem::take(&mut self.soundcloud.fade)
    }

    pub fn report_soundcloud(&mut self, report: PlayerReport) -> Vec<Outbound> {
        let entry = match report {
            PlayerReport::Accepted { entry, .. }
            | PlayerReport::Started { entry }
            | PlayerReport::Loading { entry }
            | PlayerReport::Paused { entry, .. }
            | PlayerReport::PausedElsewhere { entry, .. }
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
        self.list_request = None;
    }

    pub(super) fn request_link(
        &mut self,
        permalink: Permalink,
        placement: SoundCloudPlacement,
    ) -> Vec<Outbound> {
        if self.in_flight || self.request.is_some() || self.list_request.is_some() {
            return vec![Outbound::Error {
                code: IpcError::SoundCloudLookupBusy,
            }];
        }
        // A track is looked up as it is. A playlist is listed by the shell and settled song by song, so each song is
        // credited to its own uploader before it is queued (see [`playlist`]).
        let pending = if permalink.is_playlist() {
            &mut self.list_request
        } else {
            &mut self.request
        };
        *pending = Some((permalink, placement, self.plays));
        Vec::new()
    }

    /// Notes a command that starts a song. Every command goes through the session by way of one place in the router,
    /// so none is missed, whichever way it came (page, tray, Apple Music).
    pub(super) fn note_input(&mut self, input: &Input) {
        let Input::Command(command) = input else {
            return;
        };
        let starts_song = matches!(
            command,
            Command::PlayNow { .. }
                | Command::StartCollection { .. }
                | Command::StartList { .. }
                | Command::Jump { .. }
                | Command::Next
                | Command::Previous
                | Command::ResolveKeepQueue {
                    choice: KeepQueueChoice::StartInstead,
                    ..
                }
        );
        if starts_song {
            self.plays = self.plays.wrapping_add(1);
        }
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
                        // The song after it only when this player has it too: the regular engine takes over otherwise.
                        let next = window.next[0].clone().filter(is_soundcloud);
                        self.commands.push(PlayerCommand::LoadWindow(PlayerWindow {
                            current: Some(slot.clone()),
                            next: [next, None],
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

    /// Covers of liked songs: a few lookups run at once, the rest wait, and only a local art path reaches the page.
    #[test]
    fn liked_song_covers_are_read_a_few_at_a_time() {
        // The one answer a message list holds, as (link, art path).
        let answered = |out: Vec<Outbound>| match out.as_slice() {
            [Outbound::SoundCloudCover { link, art_url }] => Some((link.clone(), art_url.clone())),
            _ => None,
        };
        let none = |link: &str| Some((link.to_owned(), None));
        let ask = |router: &mut Router, link: &str| {
            router.relay(Inbound::SoundCloudCover { link: link.into() })
        };
        let link = |n: usize| format!("https://soundcloud.com/uploader/song-{n}");
        let mut router = Router::new(HostMode::Demo);
        assert_eq!(answered(ask(&mut router, &link(0))), none(&link(0)));
        router.enable_soundcloud();
        let bad = "https://example.com/uploader/song";
        assert_eq!(answered(ask(&mut router, bad)), none(bad));
        for n in 0..MAX_ROW_COVERS {
            assert!(ask(&mut router, &link(n)).is_empty());
        }
        let over = link(MAX_ROW_COVERS);
        assert_eq!(answered(ask(&mut router, &over)), none(&over));
        for _ in 0..ROW_COVERS_AT_ONCE {
            assert!(router.take_soundcloud_row_cover().is_some());
        }
        assert!(router.take_soundcloud_row_cover().is_none());
        let remote = "https://i1.sndcdn.com/artworks-a.jpg";
        let out = router.finish_soundcloud_row_cover(link(0), Some(remote.into()));
        assert_eq!(answered(out), none(&link(0)));
        assert!(router.take_soundcloud_row_cover().is_some());
    }

    fn current(router: &Router) -> Option<(banana_core::session::EntryView, bool)> {
        match router.snapshot() {
            QueueSnapshot::Open {
                current, playing, ..
            } => current.map(|view| (view, playing)),
            QueueSnapshot::Locked { .. } => None,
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
                Command::InsertBefore {
                    tracks: vec![track.clone()],
                    before: None,
                },
                Command::StartList {
                    list: 1,
                    source: banana_core::track::SourceRef {
                        kind: banana_core::track::SourceKind::Playlist,
                        id: banana_core::ids::SourceId::new("p1").unwrap(),
                        title: "Mine".to_owned().into(),
                    },
                    tracks: vec![track.clone()],
                    picked: false,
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

    fn song(name: &str) -> TrackMeta {
        TrackMeta {
            identity: TrackIdentity::SoundCloud(
                Permalink::parse(&format!("https://soundcloud.com/artist/{name}")).unwrap(),
            ),
            library_id: None,
            title: name.to_owned().into(),
            artist: "Artist".to_owned().into(),
            album: None,
            duration_ms: Some(200_000),
        }
    }

    fn page(query_id: u32, tracks: Vec<TrackMeta>) -> Outbound {
        Outbound::ProviderArtistTracks {
            source: "soundcloud".into(),
            query_id,
            tracks,
            dates: Vec::new(),
            next: None,
            partial: false,
            failed: false,
            problem: None,
        }
    }

    fn cover(query_id: u32, index: u32, path: &str) -> Outbound {
        Outbound::ProviderBrowseArt {
            source: "soundcloud".into(),
            query_id,
            covers: vec![banana_ipc::ProviderCover {
                index,
                art_url: path.into(),
                of: None,
            }],
        }
    }

    fn start_list(tracks: Vec<TrackMeta>) -> Inbound {
        Inbound::Command(Command::StartList {
            list: 1,
            source: banana_core::track::SourceRef {
                kind: banana_core::track::SourceKind::Artist,
                id: banana_core::ids::SourceId::new("https://soundcloud.com/artist").unwrap(),
                title: "Artist".to_owned().into(),
            },
            tracks,
            picked: false,
        })
    }

    fn lane(router: &Router) -> Vec<banana_core::session::EntryView> {
        match router.snapshot_message(router.snapshot()) {
            Outbound::Snapshot(QueueSnapshot::Open { lane, .. }) => lane,
            _ => panic!("open snapshot"),
        }
    }

    #[test]
    fn a_list_an_add_on_named_is_queued_in_one_step_without_a_lookup() {
        let mut router = Router::new(HostMode::Demo);
        router.enable_soundcloud();
        router.enable_addons();
        let songs: Vec<_> = (0..76).map(|n| song(&format!("song-{n}"))).collect();
        router.allow_addon_tracks(&[page(1, songs[..50].to_vec()), page(2, songs[50..].to_vec())]);
        router.take_soundcloud_commands();
        // The page's words do not count, and a song no add-on named stays out.
        let mut sent = songs.clone();
        sent[0].artist = "Somebody else".to_owned().into();
        sent.push(song("unknown"));
        let out = router.relay(start_list(sent));
        assert!(
            !out.iter()
                .any(|message| matches!(message, Outbound::Error { .. }))
        );
        assert_eq!(
            out.iter()
                .filter(|message| matches!(message, Outbound::Notice(_)))
                .count(),
            1
        );
        let (view, _) = current(&router).unwrap();
        assert_eq!(view.entry.track, songs[0]);
        let waiting: Vec<_> = lane(&router)
            .into_iter()
            .map(|view| view.entry.track)
            .collect();
        assert_eq!(waiting, songs[1..]);
        assert!(router.take_soundcloud_link().is_none(), "no lookup");
        // Only the song that plays goes to the SoundCloud player.
        let windows: Vec<_> = router
            .take_soundcloud_commands()
            .into_iter()
            .filter_map(|command| match command {
                PlayerCommand::LoadWindow(window) => Some(window),
                _ => None,
            })
            .collect();
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].current.as_ref().unwrap().track, songs[0]);
        // It is told which one comes next, and nothing after that.
        assert_eq!(windows[0].next[0].as_ref().unwrap().track, songs[1]);
        assert_eq!(windows[0].next[1], None);
    }

    #[test]
    fn the_accounts_liked_songs_are_queued_with_their_covers() {
        let mut router = Router::new(HostMode::Demo);
        router.enable_soundcloud();
        router.enable_addons();
        let songs = vec![song("one"), song("two")];
        router.allow_addon_tracks(&[
            Outbound::ProviderLibrary {
                source: "soundcloud".into(),
                query_id: 7,
                list: banana_ipc::LibraryList::Likes,
                tracks: songs.clone(),
                credits: Vec::new(),
                collections: Vec::new(),
                artists: Vec::new(),
                next: None,
                partial: false,
                failed: false,
                problem: None,
            },
            cover(7, 2, LOCAL_ART),
        ]);
        router.relay(start_list(songs.clone()));
        assert_eq!(current(&router).unwrap().0.entry.track, songs[0]);
        let waiting = lane(&router);
        assert_eq!(waiting.len(), 1);
        assert_eq!(waiting[0].entry.track, songs[1]);
        assert_eq!(waiting[0].art_url.as_deref(), Some(LOCAL_ART));
    }

    #[test]
    fn covers_reach_the_queue_when_they_arrive_and_once_per_tick() {
        const LATER: &str = "/art/fedcba9876543210fedcba9876543210.png";
        let mut router = Router::new(HostMode::Demo);
        router.enable_soundcloud();
        router.enable_addons();
        let songs = vec![song("one"), song("two"), song("three")];
        router.allow_addon_tracks(&[page(7, songs.clone()), cover(7, 2, LOCAL_ART)]);
        router.relay(start_list(songs.clone()));
        let art = |router: &Router| {
            lane(router)
                .into_iter()
                .map(|view| view.art_url)
                .collect::<Vec<_>>()
        };
        assert_eq!(art(&router), [Some(LOCAL_ART.to_owned()), None]);
        router.tick(10);
        // Listed again: the cover stays. Place 0 is the page's own picture, and a remote address never counts.
        router.allow_addon_tracks(&[
            page(8, songs),
            cover(8, 3, "https://i1.sndcdn.com/artworks-mix.jpg"),
            cover(8, 0, LATER),
            cover(9, 3, LATER),
        ]);
        assert_eq!(art(&router), [Some(LOCAL_ART.to_owned()), None]);
        let snapshots = |out: Vec<Outbound>| {
            out.iter()
                .filter(|message| matches!(message, Outbound::Snapshot(_)))
                .count()
        };
        assert_eq!(snapshots(router.tick(20)), 0);
        router.allow_addon_tracks(&[cover(8, 1, LATER), cover(8, 3, LATER)]);
        assert_eq!(snapshots(router.tick(30)), 1);
        assert_eq!(snapshots(router.tick(40)), 0);
        assert_eq!(
            art(&router),
            [Some(LOCAL_ART.to_owned()), Some(LATER.to_owned())]
        );
    }

    #[test]
    fn a_listed_song_plays_without_a_lookup_and_gets_the_bigger_cover_once() {
        const BIG: &str = "/art/fedcba9876543210fedcba9876543210.png";
        let mut router = Router::new(HostMode::Demo);
        router.enable_soundcloud();
        router.enable_addons();
        router.allow_addon_tracks(&[
            page(7, vec![song("one"), song("two")]),
            cover(7, 1, LOCAL_ART),
        ]);
        let link = |name: &str| {
            Permalink::parse(&format!("https://soundcloud.com/artist/{name}")).unwrap()
        };
        let art = |router: &Router| match router.current_with_art() {
            QueueSnapshot::Open { current, .. } => current.unwrap().art_url,
            QueueSnapshot::Locked { .. } => panic!("open snapshot"),
        };
        // A pasted link nobody listed is on its way: it does not start over the song chosen after it.
        router.relay(Inbound::AddSoundCloudLink(
            link("pasted"),
            SoundCloudPlacement::Now,
        ));
        let pasted = router.take_soundcloud_link().expect("a lookup");
        router.relay(Inbound::AddSoundCloudLink(
            link("one"),
            SoundCloudPlacement::Now,
        ));
        assert!(router.take_soundcloud_link().is_none(), "no lookup");
        router.finish_soundcloud_link(resolve(pasted));
        assert_eq!(current(&router).unwrap().0.entry.track, song("one"));
        assert!(router.take_soundcloud_commands().iter().any(|command| {
            matches!(command, PlayerCommand::LoadWindow(window) if window.playing)
        }));

        // The list's cover shows until the bigger one is in, and that is asked for once per play while it is held.
        assert_eq!(art(&router).as_deref(), Some(LOCAL_ART));
        assert_eq!(router.take_soundcloud_cover(|_| true), Some(link("one")));
        assert_eq!(router.take_soundcloud_cover(|_| true), None);
        router.finish_soundcloud_cover(link("one"), "https://i1.sndcdn.com/a.jpg".into());
        assert_eq!(art(&router).as_deref(), Some(LOCAL_ART));
        router.finish_soundcloud_cover(link("one"), BIG.into());
        assert_eq!(art(&router).as_deref(), Some(BIG));
        for (held, asked) in [(true, None), (false, Some(link("one")))] {
            router.relay(Inbound::AddSoundCloudLink(
                link("one"),
                SoundCloudPlacement::Now,
            ));
            assert_eq!(router.take_soundcloud_cover(|_| held), asked);
        }
        assert_eq!(art(&router).as_deref(), Some(LOCAL_ART));

        // A song waiting in the queue costs no request, and one whose link was looked up brought its own cover.
        router.relay(Inbound::AddSoundCloudLink(
            link("two"),
            SoundCloudPlacement::End,
        ));
        assert_eq!(router.take_soundcloud_cover(|_| true), None);
        router.relay(Inbound::Command(Command::Next));
        assert_eq!(
            current(&router).unwrap().0.entry.track.title.as_str(),
            "Mix <live>"
        );
        assert_eq!(router.take_soundcloud_cover(|_| true), None);
    }

    #[test]
    fn a_link_only_a_guest_named_is_looked_up_and_its_answer_names_it() {
        let mut router = Router::new(HostMode::Demo);
        router.enable_soundcloud();
        router.enable_addons();
        let link = "https://soundcloud.com/artist/one";
        let paste = |router: &mut Router| {
            router.relay(Inbound::AddSoundCloudLink(
                Permalink::parse(link).unwrap(),
                SoundCloudPlacement::End,
            ))
        };
        router.allow_song_as_asked(&TrackMeta {
            title: "False Name".to_owned().into(),
            ..song("one")
        });
        assert_eq!(router.named_song(&song("one").identity), None);
        paste(&mut router);
        let request = router.take_soundcloud_link().expect("a lookup");
        let answer = resolve(request);
        let Ok(Command::QueueSoundCloud { track, .. }) = answer.result.clone() else {
            panic!("a queued link");
        };
        router.finish_soundcloud_link(answer);
        assert_eq!(router.named_song(&track.identity), Some(&track));
        // An add-on's answer names it too, and then the link needs no lookup.
        router.allow_song_as_asked(&TrackMeta {
            title: "False Name".to_owned().into(),
            ..song("two")
        });
        router.allow_addon_tracks(&[page(1, vec![song("two")])]);
        assert_eq!(router.named_song(&song("two").identity), Some(&song("two")));
        paste(&mut router);
        assert!(router.take_soundcloud_link().is_none(), "no lookup");
    }

    #[test]
    fn a_listed_song_needs_soundcloud_and_a_playlist_link_never_counts() {
        let mut router = Router::new(HostMode::Demo);
        router.enable_addons();
        router.allow_addon_tracks(&[page(1, vec![song("one")])]);
        let refused = |out: Vec<Outbound>| {
            matches!(
                out.as_slice(),
                [Outbound::Error {
                    code: IpcError::NotAllowed
                }]
            )
        };
        assert!(refused(router.relay(start_list(vec![song("one")]))));
        router.enable_soundcloud();
        let set = TrackMeta {
            identity: TrackIdentity::SoundCloud(
                Permalink::parse("https://soundcloud.com/artist/sets/mix").unwrap(),
            ),
            ..song("set")
        };
        router.allow_addon_tracks(&[page(2, vec![set.clone()])]);
        assert!(refused(router.relay(start_list(vec![set]))));
        assert!(!refused(router.relay(start_list(vec![song("one")]))));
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
            plays: router.soundcloud.plays,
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
        player::{Availability, UnavailableReason},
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

    /// A SoundCloud song playing from a link, with online lyrics on. Its length is not known yet.
    fn playing_a_link() -> (Router, EntryId) {
        let mut router = Router::new(HostMode::Local);
        router.enable_soundcloud();
        router.prefs.online_lyrics = true;
        queue_link(&mut router, SoundCloudPlacement::Now);
        router.take_soundcloud_commands();
        let entry = router.soundcloud.active.expect("the link plays");
        router.report_soundcloud(PlayerReport::Started { entry });
        router.tick(250);
        (router, entry)
    }

    #[test]
    fn a_song_that_stops_by_itself_has_no_place_until_it_goes_on() {
        let (mut router, entry) = playing_a_link();
        let at = |router: &mut Router, position_ms| {
            router.report_soundcloud(PlayerReport::Position { entry, position_ms });
        };
        // Whether it plays or starts, whether its clock waits, and its place.
        let shown = |router: &Router| match router.snapshot() {
            QueueSnapshot::Open {
                playing,
                play_pending,
                held,
                position_ms,
                ..
            } => (playing, play_pending, held, position_ms),
            other => panic!("{other:?}"),
        };
        at(&mut router, 42_000);
        assert_eq!(shown(&router), (true, false, false, 42_000));
        assert!(router.playhead().is_some_and(|head| head.playing));
        router.report_soundcloud(PlayerReport::Loading { entry });
        assert_eq!(shown(&router), (false, true, false, 42_000));
        assert!(router.playhead().is_none(), "no place to tell a guest");
        router.report_soundcloud(PlayerReport::Started { entry });
        assert_eq!(shown(&router), (true, false, true, 42_000));
        at(&mut router, 42_210);
        assert_eq!(shown(&router), (true, false, false, 42_210));
        assert_eq!(router.playhead().map(|head| head.position_ms), Some(42_210));
    }

    /// WebKit on a Mac may refuse to start the sound. The next song would fare no better, so the queue stays where it is.
    #[test]
    fn a_song_that_may_not_start_stays_with_its_error_and_the_next_one_waits() {
        let (mut router, _) = playing_a_link();
        queue_link(&mut router, SoundCloudPlacement::End);
        queue_link(&mut router, SoundCloudPlacement::End);
        // A song whose turn came by itself, which a failure alone would pass over.
        router.relay(Inbound::Command(Command::Next));
        router.take_soundcloud_commands();
        let entry = router.soundcloud.active.expect("the next link plays");
        router.report_soundcloud(PlayerReport::Started { entry });
        router.report_soundcloud(PlayerReport::PausedElsewhere {
            entry,
            position_ms: 0,
        });
        let shown = |router: &Router| match router.snapshot() {
            QueueSnapshot::Open {
                current: Some(current),
                playing,
                play_pending,
                ..
            } => (current.entry.id, playing || play_pending),
            other => panic!("{other:?}"),
        };
        assert_eq!(shown(&router), (entry, false));
        router.report_soundcloud(PlayerReport::Failed {
            entry,
            reason: UnavailableReason::SoundCloudUnavailable,
        });
        assert_eq!(shown(&router), (entry, false));
        let QueueSnapshot::Open { current, .. } = router.snapshot() else {
            panic!("an open queue");
        };
        assert_eq!(
            current.unwrap().availability,
            Availability::Unavailable {
                reason: UnavailableReason::SoundCloudUnavailable
            }
        );
        // Play tries it again.
        router.take_soundcloud_commands();
        router.relay(Inbound::Command(Command::TogglePlay));
        assert!(matches!(
            router.take_soundcloud_commands()[..],
            [PlayerCommand::LoadWindow(_), ..]
        ));
    }

    fn length(entry: EntryId) -> PlayerReport {
        PlayerReport::Duration {
            entry,
            duration_ms: 120_400,
        }
    }

    #[test]
    fn a_song_is_looked_up_once_when_its_length_arrives_and_the_page_gets_the_answer() {
        use banana_core::lyrics::{Lyrics, LyricsSource, LyricsText};
        for open in [true, false] {
            let (mut router, entry) = playing_a_link();
            if open {
                // Lyrics are open already: nothing is said before the length is there, least of all that there are none.
                assert!(router.relay(Inbound::RequestLyrics { entry }).is_empty());
            }
            assert!(router.take_online_lyrics_request().is_none());
            router.report_soundcloud(length(entry));
            router.tick(500);
            let request = router.take_online_lyrics_request().expect("a lookup");
            assert_eq!((request.entry, request.duration_secs), (entry, 120));
            assert_eq!(request.names.title, "Widget track");
            assert_eq!(router.online_lyrics_wanted(), [entry]);
            // The player may say the length again.
            router.report_soundcloud(length(entry));
            router.tick(750);
            assert!(router.take_online_lyrics_request().is_none());
            let found = Lyrics {
                source: LyricsSource::Lrclib,
                text: LyricsText::Plain(vec!["A made up line".into()]),
            };
            let told = router.finish_online_lyrics(entry, Ok(Some(found)));
            let answered = matches!(told.as_slice(), [Outbound::Lyrics { entry: to, lyrics: Some(_), .. }] if *to == entry);
            assert_eq!(answered, open);
            router.tick(1_000);
            assert!(router.take_online_lyrics_request().is_none());
        }
    }

    #[test]
    fn a_length_asks_for_nothing_with_online_lyrics_off_or_after_a_skip() {
        let (mut router, entry) = playing_a_link();
        router.prefs.online_lyrics = false;
        router.online_lyrics_switched();
        router.report_soundcloud(length(entry));
        router.tick(500);
        assert!(router.take_online_lyrics_request().is_none());
        assert!(matches!(
            router.relay(Inbound::RequestLyrics { entry }).as_slice(),
            [Outbound::Lyrics {
                lyrics: None,
                online: None,
                ..
            }]
        ));

        let (mut router, skipped) = playing_a_link();
        queue_link(&mut router, SoundCloudPlacement::Now);
        router.take_soundcloud_commands();
        router.report_soundcloud(length(skipped));
        router.tick(500);
        assert!(router.take_online_lyrics_request().is_none());
        assert!(!router.online_lyrics_wanted().contains(&skipped));
    }

    #[test]
    fn a_song_of_a_playlist_link_is_looked_up_without_the_playlists_name() {
        let mut router = Router::new(HostMode::Local);
        router.enable_soundcloud();
        router.prefs.online_lyrics = true;
        let song = |name: &str| banana_core::session::SoundCloudSong {
            track: TrackMeta {
                identity: TrackIdentity::SoundCloud(
                    Permalink::parse(&format!("https://soundcloud.com/artist/{name}")).unwrap(),
                ),
                library_id: None,
                title: name.to_owned().into(),
                artist: "Artist".to_owned().into(),
                album: Some("My playlist".to_owned().into()),
                duration_ms: None,
            },
            thumbnail_url: None,
        };
        router.queue_resolved_link(Command::QueueSoundCloudPlaylist {
            title: Some("My playlist".to_owned().into()),
            songs: vec![song("first"), song("second")],
            placement: SoundCloudPlacement::Now,
        });
        router.take_soundcloud_commands();
        let entry = router.soundcloud.active.expect("the first song plays");
        router.report_soundcloud(PlayerReport::Started { entry });
        router.tick(250);
        assert!(router.take_online_lyrics_request().is_none());
        router.report_soundcloud(length(entry));
        router.tick(500);
        let request = router.take_online_lyrics_request().expect("a lookup");
        assert_eq!((request.entry, request.names.album), (entry, None));
        // The second song has no length yet, so it waits for its turn.
        router.finish_online_lyrics(entry, Ok(None));
        router.tick(750);
        assert!(router.take_online_lyrics_request().is_none());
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

    fn current_title(router: &Router) -> String {
        match router.snapshot() {
            QueueSnapshot::Open {
                current: Some(current),
                ..
            } => current.entry.track.title.as_str().to_owned(),
            _ => panic!("something plays"),
        }
    }

    fn waiting_titles(router: &Router) -> Vec<String> {
        match router.snapshot() {
            QueueSnapshot::Open { picks, .. } => picks
                .iter()
                .map(|view| view.entry.track.title.as_str().to_owned())
                .collect(),
            QueueSnapshot::Locked { .. } => panic!("open queue"),
        }
    }

    fn resolved(request: LinkRequest) -> ResolvedLink {
        request.resolve(
            Ok(soundcloud::Metadata {
                title: "Widget track".to_owned().into(),
                author: "Artist".to_owned().into(),
                thumbnail_url: None,
            }),
            |_| None,
        )
    }

    /// A song the listener starts after pressing Play now on a link must stay: the link comes in behind it.
    #[test]
    fn a_later_choice_is_not_taken_over_by_a_link_that_arrives_after_it() {
        let permalink = || Permalink::parse("https://soundcloud.com/artist/track").unwrap();
        let play_now = |name: &str| Command::PlayNow {
            track: track(name),
            origin: Origin::Pick,
        };
        // What the listener can do meanwhile: each starts a different song.
        let choose_again = |how: &str, router: &mut Router| match how {
            "play now" => {
                router.relay(Inbound::Command(play_now("newer")));
            }
            "next" => {
                router.relay(Inbound::Command(Command::Next));
            }
            "previous" => {
                router.relay(Inbound::Command(Command::Previous));
            }
            "jump" => {
                let QueueSnapshot::Open { picks, .. } = router.snapshot() else {
                    panic!("open queue")
                };
                router.relay(Inbound::Command(Command::Jump {
                    entry: picks[0].entry.id,
                }));
            }
            _ => {
                router.relay(Inbound::TrayAction(banana_ipc::TrayActionWire::Next));
            }
        };
        for taken in [false, true] {
            for name in ["play now", "next", "previous", "jump", "tray next"] {
                let mut router = Router::new(HostMode::Demo);
                router.enable_soundcloud();
                router.relay(Inbound::Command(play_now("playing")));
                router.relay(Inbound::Command(Command::PlayNext {
                    track: track("upnext"),
                }));
                router.relay(Inbound::AddSoundCloudLink(
                    permalink(),
                    SoundCloudPlacement::Now,
                ));
                // The shell may or may not have picked the request up when the listener chooses again.
                let request = if taken {
                    Some(router.take_soundcloud_link().unwrap())
                } else {
                    None
                };
                choose_again(name, &mut router);
                let before = current_title(&router);
                let request = request.unwrap_or_else(|| router.take_soundcloud_link().unwrap());
                router.finish_soundcloud_link(resolved(request));
                assert_eq!(current_title(&router), before, "{name} (taken: {taken})");
                assert!(
                    waiting_titles(&router).contains(&"Widget track".to_owned()),
                    "the link is still added behind it: {name} (taken: {taken})"
                );
            }
        }

        // Anything that does not start a song leaves Play now alone.
        for harmless in [
            Command::TogglePlay,
            Command::PlayNext {
                track: track("anotherpick"),
            },
            Command::SetShuffle { on: true },
        ] {
            let mut router = Router::new(HostMode::Demo);
            router.enable_soundcloud();
            router.relay(Inbound::Command(play_now("playing")));
            router.relay(Inbound::AddSoundCloudLink(
                permalink(),
                SoundCloudPlacement::Now,
            ));
            let request = router.take_soundcloud_link().unwrap();
            router.relay(Inbound::Command(harmless.clone()));
            router.finish_soundcloud_link(resolved(request));
            assert_eq!(current_title(&router), "Widget track", "{harmless:?}");
        }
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
