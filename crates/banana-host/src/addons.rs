//! The router's side of add-ons. The router does no I/O and starts nothing: it only checks that the desktop has an
//! add-on supervisor, then queues the page's requests for it. The desktop takes them with
//! [`crate::Router::take_addon_requests`] and answers with `addons` and `providerSearchResults` itself.
//!
//! A track that an add-on plays takes the same kind of route as a SoundCloud item: its player commands go to the
//! supervisor ([`crate::Router::take_addon_commands`]), which reports back with [`crate::Router::report_addon`]. The
//! page may only queue such a track from the router's own copy of an add-on search result.
//!
//! The same holds for a SoundCloud song that an add-on listed: the copy has the credit the song plays with, so it needs no
//! lookup before it is queued. Its cover arrives after the answer, and the router puts it on the queue entries itself. The
//! page keeps the covers of other add-on songs, and the router knows them for the song that plays ([`Addons::addon_art`]).

use std::collections::{HashMap, VecDeque};

use banana_core::{
    ids::{EntryId, TrackIdentity},
    player::{PlayerCommand, PlayerReport, PlayerWindow, WindowSlot},
    queue::Origin,
    session::{EntryView, Input, QueueSnapshot},
    soundcloud::Permalink,
    track::TrackMeta,
};
use banana_ipc::{HomeShelf, LibraryList, Outbound, ProviderCover};

use crate::{Router, apple::is_art_path};

/// The most add-on tracks kept for queueing. A long SoundCloud catalog alone can bring 2000.
pub(crate) const MAX_ALLOWED_TRACKS: usize = 5000;
/// The most answers whose covers may still arrive.
const MAX_COVER_ANSWERS: usize = 100;

/// One page request for the add-on supervisor, in the order the page sent them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AddonRequest {
    /// Search `source` for `query`. The answer is a `providerSearchResults` with `query_id`.
    Search {
        query_id: u32,
        source: String,
        query: String,
    },
    /// Find the artists, albums and playlists of `query`. The answer is a `providerSearchCatalog` with `query_id`.
    SearchCatalog {
        query_id: u32,
        source: String,
        query: String,
    },
    /// Look up one song of `source` by its reference, for a song kept from an earlier run that the listener pressed. The
    /// answer is a `providerLookup` with `query_id`; the song it gives may play.
    Lookup {
        query_id: u32,
        source: String,
        target: String,
    },
    /// Load an artist page from an add-on with `browse`. Answered by `providerArtist` with `query_id`. `shelf`: Home asked for
    /// it by itself, so it waits out a slow-down of the service.
    Artist {
        query_id: u32,
        source: String,
        target: String,
        shelf: bool,
    },
    /// Load an album or playlist page from an add-on with `browse`. Answered by `providerCollection` with `query_id`. With
    /// `cover_only` its tracks are left out and only its own picture is downloaded.
    Collection {
        query_id: u32,
        source: String,
        target: String,
        cover_only: bool,
    },
    /// Load one page of all an artist's tracks from an add-on with `browseTracks`. Answered by `providerArtistTracks`.
    ArtistTracks {
        query_id: u32,
        source: String,
        target: String,
        cursor: Option<String>,
    },
    /// Load one page of a list of the signed-in account from an add-on with `library`. Answered by `providerLibrary`.
    Library {
        query_id: u32,
        source: String,
        list: LibraryList,
        cursor: Option<String>,
    },
    /// Load one shelf of Home from an add-on with `home`. Answered by `providerHome`.
    Home {
        query_id: u32,
        source: String,
        shelf: HomeShelf,
    },
    /// Ask an add-on with `related` for songs similar to one track. Answered by `providerRelated`.
    Related {
        query_id: u32,
        source: String,
        target: String,
    },
    /// Turn an add-on on or off.
    SetEnabled { id: String, enabled: bool },
    /// Install an official add-on, or update it to its newest release.
    Install { id: String },
    /// Remove an installed add-on and its data.
    Uninstall { id: String },
    /// Sign in to, or out of, a running add-on's account. Signing out also cancels a waiting sign-in.
    Account { id: String, sign_in: bool },
    /// Open the sign-in link a running add-on gave. `auto`: without a click on Open link, which is only for the signed
    /// Last.fm add-on and Last.fm's own sign-in page.
    OpenSignIn { id: String, auto: bool },
    /// Debug builds only: look for newer releases of the installed official add-ons now.
    CheckUpdates,
    /// Settings opened: look for added or removed add-ons and send the list.
    Refresh,
}

#[derive(Debug, Default)]
pub(crate) struct Addons {
    /// The desktop runs a supervisor. Without one both add-on ops are refused, and Settings asks for nothing.
    pub(crate) enabled: bool,
    pub(crate) requests: Vec<AddonRequest>,
    /// Soloist's setup steps and switch, which go to the desktop's Spotify route and not to the supervisor.
    pub(crate) soloist: Vec<banana_ipc::SoloistOp>,
    /// The entry an add-on plays now.
    pub(crate) active: Option<EntryId>,
    commands: Vec<PlayerCommand>,
    tracks: HashMap<TrackIdentity, Listed>,
    /// Counts the tracks an answer named, so the one named longest ago is dropped first.
    named: u64,
    answers: VecDeque<Answer>,
    /// A cover arrived for a SoundCloud song, so the queue may look different.
    covers_due: bool,
}

#[derive(Debug)]
struct Listed {
    track: TrackMeta,
    named: u64,
    /// The local path of the cover, once it is here.
    art: Option<String>,
    /// The local path of the bigger cover a SoundCloud song got when it played (see [`Router::take_soundcloud_cover`]).
    larger: Option<String>,
    /// Only a guest of Listen together named it (see [`Router::allow_song_as_asked`]).
    as_asked: bool,
}

/// Which song each cover of an answer belongs to, by the place `providerSearchArt` or `providerBrowseArt` gives.
#[derive(Debug)]
struct Answer {
    source: String,
    query_id: u32,
    browse: bool,
    songs: Vec<Option<TrackIdentity>>,
}

impl Addons {
    /// Puts the volume first among the commands, for the supervisor's first play.
    pub(crate) fn start_at_volume(&mut self, percent: u8, muted: bool) {
        self.commands
            .push(PlayerCommand::SetVolume { percent, muted });
    }

    /// The router's copy of an add-on track, or `None` for one no add-on search gave.
    pub(crate) fn allowed_track(&self, identity: &TrackIdentity) -> Option<&TrackMeta> {
        self.tracks.get(identity).map(|listed| &listed.track)
    }

    /// The same, but only in the words of an answer, never in those of a guest.
    pub(crate) fn named_track(&self, identity: &TrackIdentity) -> Option<&TrackMeta> {
        self.tracks
            .get(identity)
            .filter(|listed| !listed.as_asked)
            .map(|listed| &listed.track)
    }

    /// Takes the words of an answer for a song that only a guest named so far.
    pub(crate) fn name_as_answered(&mut self, track: &TrackMeta) {
        if self
            .tracks
            .get(&track.identity)
            .is_some_and(|listed| listed.as_asked)
        {
            self.allow(track);
        }
    }

    /// Takes a song in an answer's words, which replace a guest's.
    fn allow(&mut self, track: &TrackMeta) {
        match &track.identity {
            TrackIdentity::Addon(_) => {}
            TrackIdentity::SoundCloud(link) if !link.is_playlist() => {}
            _ => return,
        }
        self.named += 1;
        let (art, larger) = self
            .tracks
            .remove(&track.identity)
            .map(|old| (old.art, old.larger))
            .unwrap_or_default();
        if self.tracks.len() >= MAX_ALLOWED_TRACKS
            && let Some(oldest) = self
                .tracks
                .iter()
                .min_by_key(|(_, listed)| listed.named)
                .map(|(identity, _)| identity.clone())
        {
            self.tracks.remove(&oldest);
        }
        self.tracks.insert(
            track.identity.clone(),
            Listed {
                track: track.clone(),
                named: self.named,
                art,
                larger,
                as_asked: false,
            },
        );
    }

    /// The SoundCloud song behind a link, when an answer named it since Banana started: a list of saved songs that plays
    /// again asks its add-on for none of them twice. It counts as named now, so it is not the next one dropped. A song that
    /// only a guest of Listen together named is asked for.
    pub(crate) fn named_song(&mut self, source: &str, link: &str) -> Option<TrackMeta> {
        if source != "soundcloud" {
            return None;
        }
        // Only the link as the page wrote it: the page takes no other for an answer.
        let permalink = Permalink::parse(link)
            .ok()
            .filter(|parsed| parsed.as_str() == link)?;
        let track = self
            .named_track(&TrackIdentity::SoundCloud(permalink))?
            .clone();
        self.allow(&track);
        Some(track)
    }

    /// Remembers which songs the covers of an answer will be for.
    fn expect_covers(&mut self, source: &str, query_id: u32, browse: bool, tracks: &[TrackMeta]) {
        // Place 0 of a page is its own picture.
        let songs: Vec<_> = std::iter::repeat_n(None, usize::from(browse))
            .chain(tracks.iter().map(|track| {
                matches!(
                    track.identity,
                    TrackIdentity::SoundCloud(_) | TrackIdentity::Addon(_)
                )
                .then(|| track.identity.clone())
            }))
            .collect();
        if songs.iter().all(Option::is_none) {
            return;
        }
        if self.answers.len() >= MAX_COVER_ANSWERS {
            self.answers.pop_front();
        }
        self.answers.push_back(Answer {
            source: source.to_owned(),
            query_id,
            browse,
            songs,
        });
    }

    fn take_covers(&mut self, source: &str, query_id: u32, browse: bool, covers: &[ProviderCover]) {
        let Some(answer) = self.answers.iter().rev().find(|answer| {
            answer.source == source && answer.query_id == query_id && answer.browse == browse
        }) else {
            return;
        };
        for cover in covers {
            let song = answer.songs.get(cover.index as usize);
            if cover.of.is_none()
                && is_art_path(&cover.art_url)
                && let Some(listed) = song
                    .and_then(Option::as_ref)
                    .and_then(|song| self.tracks.get_mut(song))
                && listed.art.as_ref() != Some(&cover.art_url)
            {
                listed.art = Some(cover.art_url.clone());
                // The page draws the queue of any other add-on with the covers it was sent itself.
                self.covers_due |= matches!(listed.track.identity, TrackIdentity::SoundCloud(_));
            }
        }
    }

    /// Gives the current song the cover its add-on listed for it, for what Banana shows outside the page. SoundCloud songs
    /// have theirs from [`Addons::soundcloud_art`].
    pub(crate) fn addon_art(&self, snapshot: &mut QueueSnapshot) {
        if let QueueSnapshot::Open {
            current: Some(view),
            ..
        } = snapshot
            && view.art_url.is_none()
            && matches!(view.entry.track.identity, TrackIdentity::Addon(_))
            && let Some(listed) = self.tracks.get(&view.entry.track.identity)
        {
            view.art_url.clone_from(&listed.art);
        }
    }

    /// Puts the covers of SoundCloud songs that an add-on listed on their queue entries. A link that was looked up has its
    /// own. A song queued by its link gets the bigger cover once that is here, the size a lookup gives.
    pub(crate) fn soundcloud_art(&self, snapshot: &mut QueueSnapshot) {
        let QueueSnapshot::Open {
            current,
            picks,
            lane,
            tail,
            ..
        } = snapshot
        else {
            return;
        };
        for view in current.iter_mut().chain(picks).chain(lane).chain(tail) {
            if let EntryView {
                entry,
                art_url: art_url @ None,
                ..
            } = view
                && matches!(entry.track.identity, TrackIdentity::SoundCloud(_))
                && let Some(listed) = self.tracks.get(&entry.track.identity)
            {
                *art_url = match (&entry.origin, &listed.larger) {
                    (
                        Origin::SoundCloud {
                            thumbnail_url: Some(_),
                            ..
                        },
                        _,
                    ) => None,
                    (Origin::SoundCloud { .. }, Some(path)) => Some(path.clone()),
                    _ => listed.art.clone(),
                };
            }
        }
    }

    /// True for a listed song whose bigger cover is not here, or not `held` any more.
    pub(crate) fn wants_larger(
        &mut self,
        song: &TrackIdentity,
        held: impl Fn(&str) -> bool,
    ) -> bool {
        self.tracks.get_mut(song).is_some_and(|listed| {
            listed.larger = listed.larger.take().filter(|path| held(path));
            listed.larger.is_none()
        })
    }

    pub(crate) fn larger_cover(&mut self, song: &TrackIdentity, path: String) {
        if is_art_path(&path)
            && let Some(listed) = self.tracks.get_mut(song)
        {
            listed.larger = Some(path);
            self.covers_due = true;
        }
    }

    /// The same split as the SoundCloud route: an add-on item goes to the supervisor, and the engine sees only the
    /// contiguous prefix before one, so it can neither buffer past it nor report a start for it.
    pub(crate) fn route(
        &mut self,
        command: &PlayerCommand,
        unavailable: bool,
    ) -> Option<PlayerCommand> {
        match command {
            PlayerCommand::LoadWindow(window) => {
                let current = window.current.as_ref().filter(|slot| is_addon(slot));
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
                    .position(|slot| slot.as_ref().is_some_and(is_addon))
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
            // The supervisor keeps the volume for the next play.
            PlayerCommand::SetVolume { .. } => {
                self.commands.push(command.clone());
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

fn is_addon(slot: &WindowSlot) -> bool {
    matches!(slot.track.identity, TrackIdentity::Addon(_))
}

impl Router {
    /// Remembers one add-on track that the listener's own add-on gave for Listen together, so it may play like a search
    /// result. Tracks of no add-on are not taken.
    pub fn allow_addon_track(&mut self, track: &TrackMeta) {
        self.addons.allow(track);
    }

    /// Takes in a service's song in the words of a Listen together guest, because no answer named it here. It may play like
    /// a search result, but its words are never given as the service's, and the next answer replaces them.
    pub fn allow_song_as_asked(&mut self, track: &TrackMeta) {
        if matches!(track.identity, TrackIdentity::Catalog(_)) {
            self.allow_apple_song_as_asked(track);
            return;
        }
        self.addons.allow(track);
        if let Some(listed) = self.addons.tracks.get_mut(&track.identity) {
            listed.as_asked = true;
        }
    }

    /// Remembers the add-on tracks of search and browse results on their way to the page.
    pub fn allow_addon_tracks(&mut self, messages: &[Outbound]) {
        for message in messages {
            let (source, query_id, browse, tracks) = match message {
                Outbound::ProviderSearchResults {
                    source,
                    query_id,
                    tracks,
                    ..
                } => (source, *query_id, false, tracks),
                Outbound::ProviderArtist {
                    source,
                    query_id,
                    tracks,
                    ..
                }
                | Outbound::ProviderCollection {
                    source,
                    query_id,
                    tracks,
                    ..
                }
                | Outbound::ProviderArtistTracks {
                    source,
                    query_id,
                    tracks,
                    ..
                }
                | Outbound::ProviderLibrary {
                    source,
                    query_id,
                    tracks,
                    ..
                }
                | Outbound::ProviderHome {
                    source,
                    query_id,
                    tracks,
                    ..
                }
                | Outbound::ProviderRelated {
                    source,
                    query_id,
                    tracks,
                    ..
                } => (source, *query_id, true, tracks),
                Outbound::ProviderLookup {
                    source,
                    query_id,
                    track: Some(track),
                    ..
                } => {
                    // The add-on's own answer, as for a search result: the song may play from now on.
                    self.addons.allow(track);
                    // A SoundCloud song gets a cover of its own as it starts.
                    if matches!(track.identity, TrackIdentity::Addon(_)) {
                        let one = std::slice::from_ref(track);
                        self.addons.expect_covers(source, *query_id, true, one);
                    }
                    continue;
                }
                Outbound::ProviderSearchArt {
                    source,
                    query_id,
                    covers,
                    ..
                } => {
                    self.addons.take_covers(source, *query_id, false, covers);
                    continue;
                }
                Outbound::ProviderBrowseArt {
                    source,
                    query_id,
                    covers,
                    ..
                } => {
                    self.addons.take_covers(source, *query_id, true, covers);
                    continue;
                }
                _ => continue,
            };
            for track in tracks {
                self.addons.allow(track);
            }
            self.addons.expect_covers(source, query_id, browse, tracks);
        }
    }

    /// The queue again when covers of its SoundCloud songs arrived since the last call. Asked once per tick, so covers
    /// that come one by one do not each send the whole queue.
    pub(crate) fn soundcloud_covers(&mut self) -> Option<Outbound> {
        if !std::mem::take(&mut self.addons.covers_due) {
            return None;
        }
        let (current, upcoming) = self.session.queue_entries();
        current
            .into_iter()
            .chain(upcoming)
            .any(|entry| matches!(entry.track.identity, TrackIdentity::SoundCloud(_)))
            .then(|| self.snapshot_message(self.session.snapshot()))
    }

    pub fn take_addon_commands(&mut self) -> Vec<PlayerCommand> {
        std::mem::take(&mut self.addons.commands)
    }

    /// What the add-on playing the current entry did. A report for any other entry is stale.
    pub fn report_addon(&mut self, report: PlayerReport) -> Vec<Outbound> {
        let entry = match report {
            PlayerReport::Accepted { entry, .. }
            | PlayerReport::Started { entry }
            | PlayerReport::Loading { entry }
            | PlayerReport::Paused { entry, .. }
            | PlayerReport::PausedElsewhere { entry, .. }
            | PlayerReport::Duration { entry, .. }
            | PlayerReport::Position { entry, .. }
            | PlayerReport::Ended { entry }
            | PlayerReport::Failed { entry, .. } => entry,
            _ => return Vec::new(),
        };
        if self.addons.active != Some(entry) {
            return Vec::new();
        }
        if matches!(report, PlayerReport::Failed { .. }) {
            self.addons.commands.push(PlayerCommand::ResetSession);
        }
        self.apply(Input::Player(report)).0
    }
}

#[cfg(test)]
mod cover_tests {
    use super::*;
    use crate::HostMode;
    use banana_core::{ids::AddonTrackRef, session::Command};
    use banana_ipc::{CoverOf, Inbound};

    fn track_meta(identity: TrackIdentity) -> TrackMeta {
        TrackMeta {
            identity,
            library_id: None,
            title: "S".to_owned().into(),
            artist: "B".to_owned().into(),
            album: None,
            duration_ms: Some(200_000),
        }
    }
    fn spotify_track(n: usize) -> TrackMeta {
        track_meta(TrackIdentity::Addon(
            AddonTrackRef::new("spotify", &format!("spotify:track:{n:022}")).unwrap(),
        ))
    }
    fn soundcloud_track(n: usize) -> TrackMeta {
        track_meta(TrackIdentity::SoundCloud(
            Permalink::parse(&format!("https://soundcloud.com/artist/song-{n}")).unwrap(),
        ))
    }
    fn path(n: usize) -> String {
        format!("/art/{n:032x}.jpg")
    }
    fn router() -> Router {
        let mut r = Router::new(HostMode::Demo);
        r.enable_soundcloud();
        r.enable_addons();
        r
    }
    fn play(r: &mut Router, t: &TrackMeta) {
        r.relay(Inbound::Command(Command::PlayNow {
            track: t.clone(),
            origin: Origin::Pick,
        }));
        let QueueSnapshot::Open {
            current: Some(v), ..
        } = r.snapshot()
        else {
            panic!("no current track")
        };
        assert_eq!(v.entry.track.identity, t.identity);
    }
    /// Not by way of the queue: the SoundCloud song is played at once.
    #[test]
    fn a_soundcloud_song_played_over_one_from_spotify_stops_spotify() {
        let mut r = router();
        let (spotify, soundcloud) = (spotify_track(1), soundcloud_track(1));
        r.allow_addon_track(&spotify);
        r.allow_addon_track(&soundcloud);
        play(&mut r, &spotify);
        let loads = |command: &PlayerCommand| matches!(command, PlayerCommand::LoadWindow(w) if w.current.is_some());
        assert!(r.take_addon_commands().iter().any(loads));
        play(&mut r, &soundcloud);
        assert_eq!(r.take_addon_commands(), [PlayerCommand::ResetSession]);
        assert!(r.take_soundcloud_commands().iter().any(loads));
    }
    fn current_art(r: &Router) -> Option<String> {
        match r.current_with_art() {
            QueueSnapshot::Open { current, .. } => current.unwrap().art_url,
            _ => panic!(),
        }
    }
    fn covers(
        source: &str,
        query_id: u32,
        browse: bool,
        of: Option<CoverOf>,
        list: &[(u32, usize)],
    ) -> Outbound {
        let covers = list
            .iter()
            .map(|(index, n)| ProviderCover {
                index: *index,
                art_url: path(*n),
                of,
            })
            .collect();
        if browse {
            Outbound::ProviderBrowseArt {
                source: source.into(),
                query_id,
                covers,
            }
        } else {
            Outbound::ProviderSearchArt {
                source: source.into(),
                query_id,
                covers,
            }
        }
    }
    /// The reply from each route, by name.
    fn answer(way: &str, source: &str, query_id: u32, tracks: Vec<TrackMeta>) -> Outbound {
        let source = source.to_owned();
        match way {
            "search" => Outbound::ProviderSearchResults {
                source,
                query_id,
                tracks,
                credits: vec![],
                dates: vec![],
                failed: false,
                problem: None,
            },
            "artist" => Outbound::ProviderArtist {
                source,
                query_id,
                artist: None,
                tracks,
                credits: vec![],
                dates: vec![],
                collections: vec![],
                failed: false,
                problem: None,
            },
            "album" => Outbound::ProviderCollection {
                source,
                query_id,
                collection: None,
                tracks,
                credits: vec![],
                dates: vec![],
                failed: false,
                problem: None,
            },
            "playlist" => Outbound::ProviderArtistTracks {
                source,
                query_id,
                tracks,
                dates: vec![],
                next: None,
                partial: false,
                failed: false,
                problem: None,
            },
            "likes" => Outbound::ProviderLibrary {
                source,
                query_id,
                list: LibraryList::Likes,
                tracks,
                credits: vec![],
                collections: vec![],
                artists: vec![],
                next: None,
                partial: false,
                failed: false,
                problem: None,
            },
            "home" => Outbound::ProviderHome {
                source,
                query_id,
                shelf: HomeShelf::Picks,
                tracks,
                rows: vec![],
                failed: false,
                problem: None,
            },
            "related" => Outbound::ProviderRelated {
                source,
                query_id,
                tracks,
                failed: false,
            },
            _ => panic!("{way}"),
        }
    }
    const WAYS: [&str; 7] = [
        "search", "artist", "album", "playlist", "likes", "home", "related",
    ];

    #[test]
    fn each_add_on_browse_route_matches_covers_to_the_right_songs() {
        for (w, way) in WAYS.iter().enumerate() {
            let mut r = router();
            let q = u32::try_from(w).unwrap() + 1;
            let first = u32::from(*way != "search");
            let songs: Vec<_> = (0..5).map(spotify_track).collect();
            r.allow_addon_tracks(&[answer(way, "spotify", q, songs.clone())]);
            // Covers arrive out of order, with the page cover (0) and one past the end. Song 3 has none.
            for n in [4u32, 0, 2, 1] {
                r.allow_addon_tracks(&[covers(
                    "spotify",
                    q,
                    first == 1,
                    None,
                    &[(n + first, 100 + n as usize)],
                )]);
            }
            if first == 1 {
                r.allow_addon_tracks(&[covers("spotify", q, true, None, &[(0, 900)])]);
            }
            r.allow_addon_tracks(&[covers("spotify", q, first == 1, None, &[(5 + first, 901)])]);
            for round in 0..3 {
                for (n, song) in songs.iter().enumerate() {
                    play(&mut r, song);
                    assert_eq!(
                        current_art(&r),
                        (n != 3).then(|| path(100 + n)),
                        "{way} {n} round {round}"
                    );
                }
            }
        }
        // Liked and recently played songs are looked up one at a time, each with its own number.
        let mut r = router();
        for n in 0..3u32 {
            r.allow_addon_tracks(&[Outbound::ProviderLookup {
                source: "spotify".into(),
                query_id: 50 + n,
                track: Some(spotify_track(n as usize)),
                problem: None,
            }]);
        }
        for n in [2u32, 0] {
            r.allow_addon_tracks(&[covers(
                "spotify",
                50 + n,
                true,
                None,
                &[(1, 200 + n as usize)],
            )]);
        }
        for n in 0..3 {
            play(&mut r, &spotify_track(n));
            assert_eq!(
                current_art(&r),
                (n != 1).then(|| path(200 + n)),
                "lookup {n}"
            );
        }
    }

    #[test]
    fn overlapping_query_ids_and_catalog_art_do_not_mix_songs() {
        let mut r = router();
        r.allow_addon_tracks(&[
            answer(
                "search",
                "spotify",
                7,
                vec![spotify_track(1), spotify_track(2)],
            ),
            answer(
                "playlist",
                "spotify",
                7,
                vec![spotify_track(3), spotify_track(4)],
            ),
            answer(
                "search",
                "soundcloud",
                7,
                vec![soundcloud_track(1), soundcloud_track(2)],
            ),
            answer(
                "playlist",
                "soundcloud",
                7,
                vec![soundcloud_track(3), soundcloud_track(4)],
            ),
            covers("spotify", 7, false, None, &[(1, 12)]),
            covers("soundcloud", 7, false, None, &[(1, 22)]),
            covers("spotify", 7, true, None, &[(1, 13)]),
            covers("soundcloud", 7, true, None, &[(1, 23)]),
            // Artist and album pictures from the same search must leave the bare song alone.
            covers("spotify", 7, false, Some(CoverOf::Artist), &[(0, 98)]),
            covers("spotify", 7, false, Some(CoverOf::Collection), &[(0, 99)]),
        ]);
        for (t, want) in [
            (spotify_track(1), None),
            (spotify_track(2), Some(12)),
            (spotify_track(3), Some(13)),
            (spotify_track(4), None),
            (soundcloud_track(1), None),
            (soundcloud_track(2), Some(22)),
            (soundcloud_track(3), Some(23)),
            (soundcloud_track(4), None),
        ] {
            play(&mut r, &t);
            assert_eq!(current_art(&r), want.map(path), "{:?}", t.identity);
        }
    }

    #[test]
    fn spotify_covers_do_not_send_the_queue_to_the_page_again() {
        let mut r = router();
        r.allow_addon_tracks(&[
            answer(
                "playlist",
                "spotify",
                1,
                vec![spotify_track(1), spotify_track(2)],
            ),
            covers("spotify", 1, true, None, &[(1, 11), (2, 12)]),
            answer("playlist", "soundcloud", 2, vec![soundcloud_track(1)]),
            covers("soundcloud", 2, true, None, &[(1, 21)]),
        ]);
        play(&mut r, &spotify_track(1));
        r.tick(5);
        for t in [spotify_track(2), soundcloud_track(1)] {
            r.relay(Inbound::Command(Command::PlayNext { track: t }));
        }
        let all = |s: QueueSnapshot| match s {
            QueueSnapshot::Open {
                current,
                picks,
                lane,
                tail,
                ..
            } => current
                .into_iter()
                .chain(picks)
                .chain(lane)
                .chain(tail)
                .map(|v| (v.entry.track.identity, v.art_url))
                .collect::<Vec<_>>(),
            _ => panic!(),
        };
        let Outbound::Snapshot(page) = r.snapshot_message(r.snapshot()) else {
            panic!()
        };
        for (id, art) in all(page) {
            assert_eq!(
                art,
                matches!(id, TrackIdentity::SoundCloud(_)).then(|| path(21)),
                "page snapshot: {id:?}"
            );
        }
        // A new Spotify cover is for the playing song alone. A SoundCloud cover still sends the queue.
        r.allow_addon_tracks(&[covers("spotify", 1, true, None, &[(1, 31)])]);
        assert!(r.soundcloud_covers().is_none());
        assert_eq!(current_art(&r), Some(path(31)));
        r.allow_addon_tracks(&[covers("soundcloud", 2, true, None, &[(1, 32)])]);
        assert!(r.soundcloud_covers().is_some());
    }

    #[test]
    fn long_add_on_browsing_keeps_bounded_answer_and_track_lists() {
        let mut r = router();
        for page in 0..300usize {
            let tracks = (page * 50..page * 50 + 50).map(spotify_track).collect();
            let q = u32::try_from(page).unwrap();
            r.allow_addon_tracks(&[
                answer("playlist", "spotify", q, tracks),
                covers("spotify", q, true, None, &[(1, page)]),
            ]);
            r.allow_addon_tracks(&[Outbound::ProviderLookup {
                source: "spotify".into(),
                query_id: 10_000 + q,
                track: Some(spotify_track(page)),
                problem: None,
            }]);
            assert!(
                r.addons.answers.len() <= MAX_COVER_ANSWERS
                    && r.addons.tracks.len() <= MAX_ALLOWED_TRACKS
            );
        }
        assert_eq!((r.addons.answers.len(), r.addons.tracks.len()), (100, 5000));
    }
}
