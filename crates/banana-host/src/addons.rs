//! The router's side of add-ons. The router does no I/O and starts nothing: it only checks that the desktop has an
//! add-on supervisor, then queues the page's requests for it. The desktop takes them with
//! [`crate::Router::take_addon_requests`] and answers with `addons` and `providerSearchResults` itself.
//!
//! A track that an add-on plays takes the same kind of route as a SoundCloud item: its player commands go to the
//! supervisor ([`crate::Router::take_addon_commands`]), which reports back with [`crate::Router::report_addon`]. The
//! page may only queue such a track from the router's own copy of an add-on search result.

use std::collections::VecDeque;

use banana_addon::LibraryList;
use banana_core::{
    ids::{EntryId, TrackIdentity},
    player::{PlayerCommand, PlayerReport, PlayerWindow, WindowSlot},
    session::Input,
    track::TrackMeta,
};
use banana_ipc::Outbound;

use crate::Router;

/// The most add-on search results kept for queueing, newest last.
pub(crate) const MAX_ALLOWED_TRACKS: usize = 1000;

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
    /// Load an artist page from an add-on with `browse`. Answered by `providerArtist` with `query_id`.
    Artist {
        query_id: u32,
        source: String,
        target: String,
    },
    /// Load an album or playlist page from an add-on with `browse`. Answered by `providerCollection` with `query_id`.
    Collection {
        query_id: u32,
        source: String,
        target: String,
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
    /// Turn an add-on on or off.
    SetEnabled { id: String, enabled: bool },
    /// Install an official add-on, or update it to its newest release.
    Install { id: String },
    /// Remove an installed add-on and its data.
    Uninstall { id: String },
    /// Sign in to, or out of, a running add-on's account. Signing out also cancels a waiting sign-in.
    Account { id: String, sign_in: bool },
    /// Open the sign-in link a running add-on gave.
    OpenSignIn { id: String },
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
    /// The entry an add-on plays now.
    pub(crate) active: Option<EntryId>,
    commands: Vec<PlayerCommand>,
    tracks: VecDeque<TrackMeta>,
}

impl Addons {
    /// Puts the volume first among the commands, for the supervisor's first play.
    pub(crate) fn start_at_volume(&mut self, percent: u8, muted: bool) {
        self.commands
            .push(PlayerCommand::SetVolume { percent, muted });
    }

    /// The router's copy of an add-on track, or `None` for one no add-on search gave.
    pub(crate) fn allowed_track(&self, identity: &TrackIdentity) -> Option<&TrackMeta> {
        self.tracks.iter().find(|track| track.identity == *identity)
    }

    fn allow(&mut self, track: &TrackMeta) {
        if !matches!(track.identity, TrackIdentity::Addon(_)) {
            return;
        }
        self.tracks.retain(|kept| kept.identity != track.identity);
        if self.tracks.len() >= MAX_ALLOWED_TRACKS {
            self.tracks.pop_front();
        }
        self.tracks.push_back(track.clone());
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
    /// Remembers the add-on tracks of search and browse results on their way to the page.
    pub fn allow_addon_tracks(&mut self, messages: &[Outbound]) {
        for message in messages {
            let tracks = match message {
                Outbound::ProviderSearchResults { tracks, .. }
                | Outbound::ProviderArtist { tracks, .. }
                | Outbound::ProviderCollection { tracks, .. }
                | Outbound::ProviderArtistTracks { tracks, .. }
                | Outbound::ProviderLibrary { tracks, .. } => tracks,
                _ => continue,
            };
            for track in tracks {
                self.addons.allow(track);
            }
        }
    }

    pub fn take_addon_commands(&mut self) -> Vec<PlayerCommand> {
        std::mem::take(&mut self.addons.commands)
    }

    /// What the add-on playing the current entry did. A report for any other entry is stale.
    pub fn report_addon(&mut self, report: PlayerReport) -> Vec<Outbound> {
        let entry = match report {
            PlayerReport::Accepted { entry, .. }
            | PlayerReport::Started { entry }
            | PlayerReport::Paused { entry, .. }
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
