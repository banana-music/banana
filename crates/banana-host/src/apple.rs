//! The Apple Music route: the router side of the one-item Apple engine (W2).
//!
//! The router never talks to the helper. It queues [`AppleRequest`]s for the desktop's Apple worker and takes back
//! [`AppleEvent`]s, the way the SoundCloud route queues widget commands. It keeps the host-side allowlist of Apple tracks,
//! so a catalog identity from the page is accepted only when Apple search or lookup results named it first.
//!
//! The route sits after the SoundCloud route in `apply_engine_command`. An Apple `current` goes to the Apple engine and the
//! base engine gets an empty window; the base engine's `next` is cut before the first Apple item; transport commands go to
//! the engine that owns `current`; `SetVolume` and `ResetSession` go to every engine.

use super::Router;
use banana_core::account::{AccountEvidence, AccountMatch};
use banana_core::ids::{CatalogId, EntryId, TrackIdentity};
use banana_core::player::{PlayerCommand, PlayerReport, PlayerWindow, WindowSlot};
use banana_core::session::{AccountEvent, Input, QueueSnapshot};
use banana_core::track::{PlainText, TrackMeta};
use banana_ipc::{
    AppleAlbum, AppleArtistFailure, AppleReason, AppleSearchFailure, AppleState, AppleTrackArtist,
    ArtistArtKind, IpcError, MAX_APPLE_ARTIST_ALBUMS, MAX_APPLE_ARTIST_SONGS, MAX_APPLE_RESULTS,
    MAX_QUERY_BYTES, Outbound,
};
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{BuildHasher, Hasher};

/// Apple tracks the router remembers from search and lookup results. The oldest are forgotten first.
pub const APPLE_ALLOWLIST_CAP: usize = 2_048;

/// How many of the latest searches may still receive covers. The page keeps the same number of searches.
pub const SEARCH_ART_QUERIES: usize = 8;

/// Apple artists the router remembers from search, lookup and artist page answers. The page may open only these. The oldest
/// are forgotten first.
pub const APPLE_ARTIST_CAP: usize = 512;

/// Artist requests that may wait for an answer at once. The oldest is forgotten first, and its answer is then dropped.
pub const APPLE_ARTIST_REQUESTS: usize = 16;

/// Searches that may wait for an answer at once. The oldest is forgotten first, and its answer is then dropped.
pub const APPLE_SEARCH_REQUESTS: usize = 16;

/// How many of the latest artist pages may still receive pictures. The page keeps the same number of artists.
pub const ARTIST_ART_PAGES: usize = 8;

/// Work for the Apple worker, in order.
#[derive(Clone, Debug, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "player commands are the common case and travel inline, as in the core contract"
)]
pub enum AppleRequest {
    /// For the Apple engine. A `LoadWindow` carries only Apple slots: `current` when it is an Apple item, and the Apple
    /// items among `next` (other slots are `None`).
    Player(PlayerCommand),
    /// Ask the helper to sign in. Sent only for a Sign in click that carried the current one-shot value.
    SignIn,
    SignOut,
    Retry,
    Search {
        query_id: u32,
        query: String,
    },
    /// Read the page of an artist the router handed out. `request` is the id of the page's `appleArtist` message.
    Artist {
        request: u32,
        artist: CatalogId,
    },
}

/// What the Apple worker reports back.
#[derive(Clone, Debug, PartialEq)]
pub enum AppleEvent {
    /// From the Apple engine, about an item it was given.
    Report(PlayerReport),
    Status {
        state: AppleState,
        reason: Option<AppleReason>,
    },
    /// Results of an `appleSearch`. They also fill the allowlist.
    SearchResults {
        query_id: u32,
        tracks: Vec<TrackMeta>,
    },
    SearchFailed {
        query_id: u32,
        busy: bool,
    },
    /// The cover of one result of an earlier `SearchResults`, as an `/art/` route path. The router sends it on only for a
    /// track of that search, once, and while that search is among the latest [`SEARCH_ART_QUERIES`].
    SearchArt {
        query_id: u32,
        id: CatalogId,
        path: String,
    },
    /// The page of one artist, the answer to an `Artist` request. Its songs also fill the allowlist, and the artist joins the
    /// artists the page may open.
    ArtistPage {
        request: u32,
        artist: CatalogId,
        name: PlainText,
        songs: Vec<TrackMeta>,
        albums: Vec<AppleAlbum>,
    },
    ArtistFailed {
        request: u32,
        failure: AppleArtistFailure,
    },
    /// A picture on an artist page, as an `/art/` route path. The router sends it on only for the artist, an album or a song
    /// that page named, once, and while that page is among the latest [`ARTIST_ART_PAGES`].
    ArtistArt {
        request: u32,
        kind: ArtistArtKind,
        id: CatalogId,
        path: String,
    },
    /// The first artist of some songs, as `(song, artist)`. Only songs the router knows are passed on.
    TrackArtists(Vec<(CatalogId, CatalogId)>),
    /// Playable tracks from a lookup. They only fill the allowlist.
    Tracks(Vec<TrackMeta>),
    Account(AppleAccount),
    /// A play, pause or seek for the Apple item never reached the helper: busy, or the helper is not available now. The
    /// page shows a calm failure; nothing is retried by the page.
    CommandFailed {
        busy: bool,
    },
    /// Artwork for an Apple entry, as an `/art/` route path. Shown only while that entry is current.
    Art {
        entry: EntryId,
        path: String,
    },
}

/// The Apple account, as the helper reports it.
#[derive(Clone, Debug, PartialEq)]
pub enum AppleAccount {
    /// Signed in. The evidence is `None` when the storefront or the library fingerprint could not be read.
    SignedIn(Option<AccountEvidence>),
    /// Signed out, by the user or by Apple.
    SignedOut,
    /// The authorization expired or was revoked while signed in.
    Expired,
}

#[derive(Default)]
pub(super) struct Apple {
    pub(super) enabled: bool,
    /// The Apple entry that is `current`, when there is one.
    pub(super) active: Option<EntryId>,
    /// Apple entries in the windows the engine was given, whose `Accepted` or `Rejected` the core may take.
    handed: HashSet<EntryId>,
    requests: Vec<AppleRequest>,
    allowed: HashMap<TrackIdentity, TrackMeta>,
    allowed_order: VecDeque<TrackIdentity>,
    /// The latest searches and the catalog ids of their results that have no cover sent yet, oldest search first. A cover
    /// is accepted only for a search and a track in here, and once.
    search_art: VecDeque<(u32, HashSet<String>)>,
    /// The artists the page may open, and the order to forget them in.
    artists: HashSet<CatalogId>,
    artist_order: VecDeque<CatalogId>,
    /// Searches the page made that no answer has settled yet, oldest first. Results or a failure are accepted only for a search
    /// in here, once, so a search an earlier account started cannot name songs or artists to the next one.
    search_requests: VecDeque<u32>,
    /// Artist requests the page made that no answer has settled yet, as (request id, artist asked for), oldest first. An
    /// artist page or failure is accepted only for a request in here, once, and only for the artist that was asked for.
    artist_requests: VecDeque<(u32, CatalogId)>,
    /// The latest artist pages and the pictures of each that are not sent yet: the artist, its albums and its songs by kind
    /// and catalog id. A picture is accepted only for a page and an item in here, and once.
    artist_art: VecDeque<(u32, HashSet<(ArtistArtKind, String)>)>,
    state: Option<(AppleState, Option<AppleReason>)>,
    click: Option<u32>,
    /// An accepted Sign in click is waiting for the worker's status.
    signing_in: bool,
    /// Fresh Sign in values given after refused clicks since the last helper status.
    click_refreshes: u8,
    signed_in: bool,
    evidence: Option<AccountEvidence>,
    /// Artwork of the current Apple entry.
    art: Option<(EntryId, String)>,
}

impl std::fmt::Debug for Apple {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Apple")
            .field("enabled", &self.enabled)
            .field("active", &self.active)
            .field("allowed", &self.allowed.len())
            .finish_non_exhaustive()
    }
}

/// A Catalog identity is the only kind the Apple route plays. `LibraryUpload` stays refused until it is proven to play.
pub(super) fn is_apple(slot: &WindowSlot) -> bool {
    matches!(slot.track.identity, TrackIdentity::Catalog(_))
}

/// An art route path: `/art/` then 32 lowercase hex digits and `.jpg` or `.png`, nothing else.
fn is_art_path(path: &str) -> bool {
    let Some(rest) = path.strip_prefix("/art/") else {
        return false;
    };
    let Some((hex, extension)) = rest.split_once('.') else {
        return false;
    };
    hex.len() == 32
        && hex
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && matches!(extension, "jpg" | "png")
}

/// How many times the card gets a fresh Sign in value after a refused click, between two helper statuses.
pub const MAX_CLICK_REFRESHES: u8 = 3;

/// An unpredictable value for the Sign in button, from the standard library's per-process random hash keys. A render
/// proof: it shows the page was given the button, not that a person clicked it.
fn one_shot() -> u32 {
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u64(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64),
    );
    (hasher.finish() as u32).max(1)
}

impl Router {
    /// Turns the Apple route on. Only in Local mode, so Apple items never mix with Demo's mock catalog; returns whether it
    /// is on. The mode does not change afterwards while the route is on.
    pub fn enable_apple(&mut self) -> bool {
        self.apple.enabled = self.mode == super::HostMode::Local;
        self.apple.enabled
    }

    /// Startup with Apple Music available (route on, a stored token): Local mode even with no folders, then the route.
    /// Decided once, at startup. The page has not loaded yet, so the messages of the switch are not needed.
    pub fn start_apple_route(&mut self) -> bool {
        let _ = self.enter_local();
        self.enable_apple()
    }

    pub fn apple_enabled(&self) -> bool {
        self.apple.enabled
    }

    /// Queues the saved volume and mute for the Apple engine once the route is on, so the first Apple play uses the
    /// same level the local engine already has. The base engine keeps its own copy of both preferences.
    pub fn sync_apple_volume(&mut self) {
        if self.apple.enabled {
            self.apple
                .requests
                .push(AppleRequest::Player(PlayerCommand::SetVolume {
                    percent: self.prefs.volume,
                    muted: self.prefs.muted,
                }));
        }
    }

    /// Work for the Apple worker since the last call, in order.
    pub fn take_apple_requests(&mut self) -> Vec<AppleRequest> {
        std::mem::take(&mut self.apple.requests)
    }

    /// The Apple card's status message, when the route is on and the worker has reported one.
    pub fn apple_status(&self) -> Option<Outbound> {
        let (state, reason) = self.apple.state.filter(|_| self.apple.enabled)?;
        Some(Outbound::AppleStatus {
            state,
            reason,
            click: self.apple.click,
        })
    }

    /// Feeds one report from the Apple worker.
    pub fn apple_event(&mut self, event: AppleEvent) -> Vec<Outbound> {
        if !self.apple.enabled {
            return Vec::new();
        }
        match event {
            AppleEvent::Report(report) => self.report_apple(report),
            AppleEvent::Status { state, reason } => {
                self.apple.state = Some((state, reason));
                // Every helper status ends a sign-in attempt and starts the refresh count again.
                self.apple.signing_in = false;
                self.apple.click_refreshes = 0;
                // A new value every time the button may render; an older one is no longer accepted.
                self.apple.click = (state == AppleState::SignedOut).then(one_shot);
                self.apple_status().into_iter().collect()
            }
            AppleEvent::SearchResults { query_id, tracks } => {
                // Only the answer to a live search: a late one (after a sign out or an account change) changes nothing.
                if !self.take_search_request(query_id) {
                    return Vec::new();
                }
                let tracks: Vec<TrackMeta> = tracks
                    .into_iter()
                    .filter(|track| matches!(track.identity, TrackIdentity::Catalog(_)))
                    .take(MAX_APPLE_RESULTS)
                    .collect();
                self.allow_apple_tracks(tracks.iter().cloned());
                let ids = tracks
                    .iter()
                    .filter_map(|track| match &track.identity {
                        TrackIdentity::Catalog(id) => Some(id.as_str().to_owned()),
                        _ => None,
                    })
                    .collect();
                // An answer for a search id that is already listed replaces it.
                self.apple
                    .search_art
                    .retain(|(known, _)| *known != query_id);
                self.apple.search_art.push_back((query_id, ids));
                while self.apple.search_art.len() > SEARCH_ART_QUERIES {
                    self.apple.search_art.pop_front();
                }
                vec![Outbound::AppleSearchResults { query_id, tracks }]
            }
            AppleEvent::SearchArt { query_id, id, path } => {
                // The path is checked first, so a refused one does not use up the track's one cover.
                if !is_art_path(&path) {
                    return Vec::new();
                }
                let waiting = self
                    .apple
                    .search_art
                    .iter_mut()
                    .find(|(known, _)| *known == query_id)
                    .is_some_and(|(_, ids)| ids.remove(id.as_str()));
                if !waiting {
                    return Vec::new();
                }
                vec![Outbound::AppleSearchArt {
                    query_id,
                    id: id.as_str().to_owned(),
                    art_url: path,
                }]
            }
            AppleEvent::ArtistPage {
                request,
                artist,
                name,
                songs,
                albums,
            } => {
                // Only the answer to a live request: a late one (after a sign out) or one nobody asked for changes nothing.
                let Some(asked) = self.take_artist_request(request) else {
                    return Vec::new();
                };
                // The page of another artist than the one asked for is no answer: it ends the request as not found.
                if asked != artist {
                    return vec![Outbound::AppleArtistFailed {
                        request,
                        code: AppleArtistFailure::NotFound,
                    }];
                }
                let songs: Vec<TrackMeta> = songs
                    .into_iter()
                    .filter(|track| matches!(track.identity, TrackIdentity::Catalog(_)))
                    .take(MAX_APPLE_ARTIST_SONGS)
                    .collect();
                let albums: Vec<AppleAlbum> =
                    albums.into_iter().take(MAX_APPLE_ARTIST_ALBUMS).collect();
                self.allow_apple_tracks(songs.iter().cloned());
                self.allow_apple_artist(artist.clone());
                let mut pictures = HashSet::new();
                pictures.insert((ArtistArtKind::Artist, artist.as_str().to_owned()));
                pictures.extend(
                    albums
                        .iter()
                        .map(|a| (ArtistArtKind::Album, a.id.as_str().to_owned())),
                );
                pictures.extend(songs.iter().filter_map(|track| match &track.identity {
                    TrackIdentity::Catalog(id) => {
                        Some((ArtistArtKind::Song, id.as_str().to_owned()))
                    }
                    _ => None,
                }));
                // An answer for a request id that is already listed replaces it.
                self.apple.artist_art.retain(|(known, _)| *known != request);
                self.apple.artist_art.push_back((request, pictures));
                while self.apple.artist_art.len() > ARTIST_ART_PAGES {
                    self.apple.artist_art.pop_front();
                }
                vec![Outbound::AppleArtistPage {
                    request,
                    artist,
                    name,
                    songs,
                    albums,
                }]
            }
            AppleEvent::ArtistArt {
                request,
                kind,
                id,
                path,
            } => {
                // The path is checked first, so a refused one does not use up the picture's one message.
                if !is_art_path(&path) {
                    return Vec::new();
                }
                let waiting = self
                    .apple
                    .artist_art
                    .iter_mut()
                    .find(|(known, _)| *known == request)
                    .is_some_and(|(_, pictures)| pictures.remove(&(kind, id.as_str().to_owned())));
                if !waiting {
                    return Vec::new();
                }
                vec![Outbound::AppleArtistArt {
                    request,
                    kind,
                    id,
                    art_url: path,
                }]
            }
            AppleEvent::ArtistFailed { request, failure } => {
                if self.take_artist_request(request).is_none() {
                    return Vec::new();
                }
                vec![Outbound::AppleArtistFailed {
                    request,
                    code: failure,
                }]
            }
            AppleEvent::TrackArtists(pairs) => {
                let mut tracks = Vec::new();
                for (song, artist) in pairs {
                    if tracks.len() == MAX_APPLE_RESULTS {
                        break;
                    }
                    // Only songs the router handed to the page: the allowlist is the one list of what is known.
                    if !self
                        .apple
                        .allowed
                        .contains_key(&TrackIdentity::Catalog(song.clone()))
                    {
                        continue;
                    }
                    self.allow_apple_artist(artist.clone());
                    tracks.push(AppleTrackArtist { id: song, artist });
                }
                if tracks.is_empty() {
                    Vec::new()
                } else {
                    vec![Outbound::AppleTrackArtists { tracks }]
                }
            }
            AppleEvent::SearchFailed { query_id, busy } => {
                if !self.take_search_request(query_id) {
                    return Vec::new();
                }
                vec![Outbound::AppleSearchFailed {
                    query_id,
                    code: if busy {
                        AppleSearchFailure::AppleBusy
                    } else {
                        AppleSearchFailure::AppleUnavailable
                    },
                }]
            }
            AppleEvent::Tracks(tracks) => {
                self.allow_apple_tracks(tracks);
                Vec::new()
            }
            AppleEvent::Account(account) => self.apple_account(account),
            AppleEvent::CommandFailed { busy } => vec![Outbound::Error {
                code: if busy {
                    IpcError::AppleBusy
                } else {
                    IpcError::AppleUnavailable
                },
            }],
            AppleEvent::Art { entry, path } => {
                if self.apple.active != Some(entry) || !is_art_path(&path) {
                    return Vec::new();
                }
                self.apple.art = Some((entry, path));
                vec![self.snapshot_message(self.session.snapshot())]
            }
        }
    }

    /// Adds the current Apple entry's artwork to its view.
    pub(super) fn apple_art(&self, snapshot: &mut QueueSnapshot) {
        let Some((entry, path)) = self.apple.art.as_ref().filter(|_| self.apple.enabled) else {
            return;
        };
        if let QueueSnapshot::Open {
            current: Some(view),
            ..
        } = snapshot
            && view.entry.id == *entry
        {
            view.art_url = Some(path.clone());
        }
    }

    fn allow_apple_tracks(&mut self, tracks: impl IntoIterator<Item = TrackMeta>) {
        let apple = &mut self.apple;
        for track in tracks {
            if !matches!(track.identity, TrackIdentity::Catalog(_)) {
                continue;
            }
            let identity = track.identity.clone();
            if apple.allowed.insert(identity.clone(), track).is_none() {
                apple.allowed_order.push_back(identity);
            }
            while apple.allowed_order.len() > APPLE_ALLOWLIST_CAP {
                if let Some(oldest) = apple.allowed_order.pop_front() {
                    apple.allowed.remove(&oldest);
                }
            }
        }
    }

    /// Whether a live search has this id; the search is over.
    fn take_search_request(&mut self, query_id: u32) -> bool {
        let Some(at) = self
            .apple
            .search_requests
            .iter()
            .position(|known| *known == query_id)
        else {
            return false;
        };
        self.apple.search_requests.remove(at);
        true
    }

    /// The artist a live request asked for, and the request is over.
    fn take_artist_request(&mut self, request: u32) -> Option<CatalogId> {
        let at = self
            .apple
            .artist_requests
            .iter()
            .position(|(known, _)| *known == request)?;
        self.apple
            .artist_requests
            .remove(at)
            .map(|(_, artist)| artist)
    }

    fn allow_apple_artist(&mut self, artist: CatalogId) {
        let apple = &mut self.apple;
        if apple.artists.insert(artist.clone()) {
            apple.artist_order.push_back(artist);
        }
        while apple.artist_order.len() > APPLE_ARTIST_CAP {
            if let Some(oldest) = apple.artist_order.pop_front() {
                apple.artists.remove(&oldest);
            }
        }
    }

    /// The metadata the router trusts for an Apple identity from the page: only what Apple results gave it.
    pub(super) fn allowed_apple_track(&self, identity: &TrackIdentity) -> Option<&TrackMeta> {
        self.apple
            .enabled
            .then(|| self.apple.allowed.get(identity))
            .flatten()
    }

    fn report_apple(&mut self, report: PlayerReport) -> Vec<Outbound> {
        let accepted = match &report {
            PlayerReport::Accepted { entry, .. } | PlayerReport::Rejected { entry, .. } => {
                self.apple.handed.contains(entry)
            }
            PlayerReport::Started { entry }
            | PlayerReport::Paused { entry, .. }
            | PlayerReport::Position { entry, .. }
            | PlayerReport::Ended { entry }
            | PlayerReport::Failed { entry, .. } => self.apple.active == Some(*entry),
            // Only when the supervisor gave up or a restore was dropped; nothing to restart while no Apple item plays.
            PlayerReport::EngineRestarted => self.apple.active.is_some(),
            PlayerReport::Ready | PlayerReport::Duration { .. } | PlayerReport::Sound { .. } => {
                false
            }
        };
        if !accepted {
            return Vec::new();
        }
        self.apply(Input::Player(report)).0
    }

    fn apple_account(&mut self, account: AppleAccount) -> Vec<Outbound> {
        match account {
            AppleAccount::SignedIn(evidence) => {
                let first = !self.apple.signed_in && self.apple.evidence.is_none();
                self.apple.signed_in = true;
                if first {
                    // The first sign-in of this run has nothing to compare with.
                    self.apple.evidence = evidence;
                    return Vec::new();
                }
                let result = match (&self.apple.evidence, &evidence) {
                    (Some(known), Some(newer)) => known.compare(newer),
                    _ => AccountMatch::Unknown,
                };
                let mut outbound = if result != AccountMatch::Confirmed {
                    self.forget_apple_account()
                } else {
                    Vec::new()
                };
                self.apple.evidence = evidence;
                outbound.extend(
                    self.apply(Input::Account(AccountEvent::Reauthorized { result }))
                        .0,
                );
                outbound.push(self.snapshot_message(self.session.snapshot()));
                outbound
            }
            AppleAccount::SignedOut => {
                if !std::mem::take(&mut self.apple.signed_in) {
                    return Vec::new();
                }
                self.apple_wipe()
            }
            AppleAccount::Expired => {
                if !self.apple.signed_in {
                    return Vec::new();
                }
                let mut outbound = self.apply(Input::Account(AccountEvent::Suspended)).0;
                outbound.push(self.snapshot_message(self.session.snapshot()));
                outbound
            }
        }
    }

    /// Account data the route holds: the remembered tracks and artists. The evidence stays, to compare the next sign-in with.
    /// The searches and artist requests still waiting end with a calm failure each, so a page does not wait for an answer that
    /// is dropped.
    fn forget_apple_account(&mut self) -> Vec<Outbound> {
        self.apple.allowed.clear();
        self.apple.allowed_order.clear();
        // Covers of an earlier account's searches are not sent on, and its artists can no longer be opened.
        self.apple.search_art.clear();
        self.apple.artists.clear();
        self.apple.artist_order.clear();
        self.apple.artist_art.clear();
        let searches =
            self.apple
                .search_requests
                .drain(..)
                .map(|query_id| Outbound::AppleSearchFailed {
                    query_id,
                    code: AppleSearchFailure::AppleUnavailable,
                });
        let artists =
            self.apple
                .artist_requests
                .drain(..)
                .map(|(request, _)| Outbound::AppleArtistFailed {
                    request,
                    code: AppleArtistFailure::AppleUnavailable,
                });
        searches.chain(artists).collect()
    }

    /// The existing wipe order for a sign-out, then the queue opens again empty so local music keeps working.
    fn apple_wipe(&mut self) -> Vec<Outbound> {
        let mut outbound = self.forget_apple_account();
        self.apple.signed_in = false;
        self.apple.evidence = None;
        outbound.extend(self.apply(Input::Account(AccountEvent::SignedOut)).0);
        outbound.extend(
            self.apply(Input::Account(AccountEvent::Reauthorized {
                result: AccountMatch::Confirmed,
            }))
            .0,
        );
        outbound.push(self.snapshot_message(self.session.snapshot()));
        outbound
    }

    /// An Apple message from the page. `None` when the route is off, so the caller refuses it as before.
    pub(super) fn apple_inbound(
        &mut self,
        id: u32,
        message: &banana_ipc::Inbound,
    ) -> Option<Vec<Outbound>> {
        use banana_ipc::Inbound;
        if !self.apple.enabled {
            return None;
        }
        Some(match message {
            Inbound::AppleSignIn { click } => {
                let ready = matches!(self.apple.state, Some((AppleState::SignedOut, _)));
                if ready && self.apple.click.take() == Some(*click) {
                    self.apple.requests.push(AppleRequest::SignIn);
                    self.apple.signing_in = true;
                    return Some(Vec::new());
                }
                let mut out = vec![Outbound::Error {
                    code: IpcError::NotAllowed,
                }];
                // The value stays burned. A click that came after a newer status (a legitimate but late one) would leave
                // the card with no usable value, so it gets a fresh one, a few times per helper status. An accepted attempt
                // under way ends with its own status instead.
                if ready
                    && !self.apple.signing_in
                    && self.apple.click_refreshes < MAX_CLICK_REFRESHES
                {
                    self.apple.click_refreshes += 1;
                    self.apple.click = Some(one_shot());
                    out.extend(self.apple_status());
                }
                out
            }
            // Both get the card's status at once, also when nothing changed: the page waits for one before it turns these
            // buttons on again. The worker's status that follows replaces it.
            Inbound::AppleSignOut => {
                self.apple.requests.push(AppleRequest::SignOut);
                let mut out = self.apple_wipe();
                out.extend(self.apple_status());
                out
            }
            Inbound::AppleRetry => {
                self.apple.requests.push(AppleRequest::Retry);
                self.apple_status().into_iter().collect()
            }
            Inbound::AppleSearch { query } => {
                if query.len() > MAX_QUERY_BYTES {
                    return Some(vec![Outbound::Error {
                        code: IpcError::Bounds,
                    }]);
                }
                if !matches!(self.apple.state, Some((AppleState::Connected, _))) {
                    return Some(vec![Outbound::AppleSearchFailed {
                        query_id: id,
                        code: AppleSearchFailure::AppleUnavailable,
                    }]);
                }
                self.apple.search_requests.push_back(id);
                while self.apple.search_requests.len() > APPLE_SEARCH_REQUESTS {
                    self.apple.search_requests.pop_front();
                }
                self.apple.requests.push(AppleRequest::Search {
                    query_id: id,
                    query: query.clone(),
                });
                Vec::new()
            }
            Inbound::AppleArtist { artist } => {
                // Only an artist this router handed to the page: the same rule as for a catalog track. One it no longer holds
                // (forgotten after the cap) ends the request with its own code, so the page can say so at once.
                if !self.apple.artists.contains(artist) {
                    return Some(vec![Outbound::AppleArtistFailed {
                        request: id,
                        code: AppleArtistFailure::NotListed,
                    }]);
                }
                if !matches!(self.apple.state, Some((AppleState::Connected, _))) {
                    return Some(vec![Outbound::AppleArtistFailed {
                        request: id,
                        code: AppleArtistFailure::AppleUnavailable,
                    }]);
                }
                self.apple.artist_requests.push_back((id, artist.clone()));
                while self.apple.artist_requests.len() > APPLE_ARTIST_REQUESTS {
                    self.apple.artist_requests.pop_front();
                }
                self.apple.requests.push(AppleRequest::Artist {
                    request: id,
                    artist: artist.clone(),
                });
                Vec::new()
            }
            _ => return None,
        })
    }
}

impl Apple {
    /// The SoundCloud route owns this window and keeps it from the base engine. The Apple engine still gets the Apple
    /// items coming up, with nothing current, so they are checked before they are promoted.
    pub(super) fn lookahead_only(&mut self, window: &PlayerWindow) {
        self.active = None;
        self.art = None;
        let next = window.next.clone().map(|slot| slot.filter(is_apple));
        self.handed = next.iter().flatten().map(|slot| slot.entry).collect();
        self.requests
            .push(AppleRequest::Player(PlayerCommand::LoadWindow(
                PlayerWindow {
                    current: None,
                    next,
                    ..window.clone()
                },
            )));
    }

    /// Splits one engine command between the Apple engine (queued) and the base engine (returned).
    pub(super) fn route(
        &mut self,
        command: &PlayerCommand,
        unavailable: bool,
        lookahead: Option<&[Option<WindowSlot>; 2]>,
    ) -> Option<PlayerCommand> {
        match command {
            PlayerCommand::LoadWindow(window) => {
                let current = window.current.as_ref().filter(|slot| is_apple(slot));
                let previous = std::mem::replace(&mut self.active, current.map(|slot| slot.entry));
                if self.active != previous {
                    self.art = None;
                }
                let apple_next = lookahead
                    .unwrap_or(&window.next)
                    .clone()
                    .map(|slot| slot.filter(is_apple));
                self.handed = current
                    .into_iter()
                    .chain(apple_next.iter().flatten())
                    .map(|slot| slot.entry)
                    .collect();
                // The Apple engine always sees the window: it plays an Apple `current`, stops when there is none, and
                // checks the Apple items coming up.
                self.requests
                    .push(AppleRequest::Player(PlayerCommand::LoadWindow(
                        PlayerWindow {
                            current: current.filter(|_| !unavailable).cloned(),
                            next: apple_next,
                            ..window.clone()
                        },
                    )));
                if current.is_some() {
                    return previous
                        .is_none()
                        .then_some(PlayerCommand::LoadWindow(PlayerWindow {
                            current: None,
                            next: [None, None],
                            playing: false,
                            position_ms: 0,
                            rev: window.rev,
                        }));
                }
                let mut window = window.clone();
                if let Some(index) = window
                    .next
                    .iter()
                    .position(|slot| slot.as_ref().is_some_and(is_apple))
                {
                    window.next[index..].fill(None);
                }
                Some(PlayerCommand::LoadWindow(window))
            }
            PlayerCommand::ResetSession => {
                self.active = None;
                self.art = None;
                self.handed.clear();
                self.requests.push(AppleRequest::Player(command.clone()));
                Some(command.clone())
            }
            PlayerCommand::SetVolume { .. } => {
                self.requests.push(AppleRequest::Player(command.clone()));
                Some(command.clone())
            }
            _ if self.active.is_some() => {
                if !unavailable {
                    self.requests.push(AppleRequest::Player(command.clone()));
                }
                None
            }
            _ => Some(command.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HostMode;
    use banana_core::account::WipeReason;
    use banana_core::ids::{CatalogId, LibraryId, LocalId};
    use banana_core::player::{Availability, UnavailableReason, WindowRev};
    use banana_core::queue::Origin;
    use banana_core::session::{Command, QueueSnapshot};
    use banana_core::soundcloud::Permalink;
    use banana_core::track::PlainText;
    use banana_ipc::{Inbound, LibAlbum, LibArtist, LibSong, LocalLibrary};
    use banana_playback::{EngineError, EngineKind, PlaybackEngine};
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    /// A local engine that records what it is given, confirms its window at once and reports what a test pushes.
    #[derive(Clone, Default)]
    struct Recorder {
        applied: Arc<Mutex<Vec<PlayerCommand>>>,
        reports: Arc<Mutex<Vec<PlayerReport>>>,
    }

    impl PlaybackEngine for Recorder {
        fn kind(&self) -> EngineKind {
            EngineKind::Fake
        }
        fn apply(&mut self, command: &PlayerCommand) -> Result<(), EngineError> {
            if let PlayerCommand::LoadWindow(window) = command {
                let mut reports = self.reports.lock().unwrap();
                for slot in window.current.iter().chain(window.next.iter().flatten()) {
                    reports.push(PlayerReport::Accepted {
                        rev: window.rev,
                        entry: slot.entry,
                    });
                }
            }
            self.applied.lock().unwrap().push(command.clone());
            Ok(())
        }
        fn drain_reports(&mut self) -> Vec<PlayerReport> {
            std::mem::take(&mut *self.reports.lock().unwrap())
        }
    }

    impl Recorder {
        fn take(&self) -> Vec<PlayerCommand> {
            std::mem::take(&mut *self.applied.lock().unwrap())
        }
        fn last_window(&self) -> Option<PlayerWindow> {
            self.take()
                .into_iter()
                .rev()
                .find_map(|command| match command {
                    PlayerCommand::LoadWindow(window) => Some(window),
                    _ => None,
                })
        }
        fn push(&self, report: PlayerReport) {
            self.reports.lock().unwrap().push(report);
        }
    }

    const ARTIST: &str = "ar.0000000000000001";
    const ALBUM: &str = "al.0000000000000001";

    fn local_id(n: u8) -> LocalId {
        LocalId::from_bytes(u128::from(n).to_be_bytes())
    }

    fn library() -> LocalLibrary {
        let songs: Vec<LibSong> = (1..=3)
            .map(|n| LibSong {
                id: local_id(n).as_str().into(),
                title: PlainText::sanitize(&format!("Local {n}")),
                artist_id: ARTIST.into(),
                album_id: ALBUM.into(),
                duration_ms: 60_000,
                identity: TrackIdentity::Local(local_id(n)),
            })
            .collect();
        let ids: Vec<String> = songs.iter().map(|song| song.id.clone()).collect();
        LocalLibrary {
            artists: vec![LibArtist {
                id: ARTIST.into(),
                name: PlainText::sanitize("Local artist"),
                avatar: ["#111111".into(), "#222222".into(), "#333333".into()],
                banner: None,
                art: None,
            }],
            albums: vec![LibAlbum {
                id: ALBUM.into(),
                title: PlainText::sanitize("Local album"),
                artist_id: ARTIST.into(),
                released: "2026".into(),
                genre: PlainText::sanitize("Indie"),
                added: String::new(),
                cover: vec!["orb".into(), "#123abc".into()],
                song_ids: ids.clone(),
                collection: true,
                art: None,
            }],
            songs,
            playlists: Vec::new(),
            artist_order: BTreeMap::from([(ARTIST.into(), ids.clone())]),
            library_order: ids,
        }
    }

    fn local(n: u8) -> TrackMeta {
        TrackMeta {
            identity: TrackIdentity::Local(local_id(n)),
            library_id: None,
            title: PlainText::sanitize("page title"),
            artist: PlainText::sanitize("page artist"),
            album: None,
            duration_ms: None,
        }
    }

    fn apple(id: &str, title: &str) -> TrackMeta {
        TrackMeta {
            identity: TrackIdentity::Catalog(CatalogId::new(id).unwrap()),
            library_id: None,
            title: PlainText::sanitize(title),
            artist: PlainText::sanitize("Apple artist"),
            album: Some(PlainText::sanitize("Apple album")),
            duration_ms: Some(180_000),
        }
    }

    /// A Local router with the Apple route on, its recording engine and Apple Music connected.
    fn router() -> (Router, Recorder) {
        let engine = Recorder::default();
        let mut router = Router::with_local(Box::new(engine.clone()), library());
        assert!(router.enable_apple());
        router.apple_event(AppleEvent::Status {
            state: AppleState::Connected,
            reason: None,
        });
        router.take_apple_requests();
        engine.take();
        (router, engine)
    }

    /// The page searches: the search is live until an answer settles it.
    fn ask_search(router: &mut Router, query_id: u32) {
        // Not asked while the route is off or not connected: the answer is then dropped, as it should be.
        router.relay_with_id(
            query_id,
            Inbound::AppleSearch {
                query: "song".into(),
            },
        );
        router.take_apple_requests();
    }

    /// The results of a live search.
    fn search_results(router: &mut Router, query_id: u32, tracks: Vec<TrackMeta>) -> Vec<Outbound> {
        ask_search(router, query_id);
        router.apple_event(AppleEvent::SearchResults { query_id, tracks })
    }

    fn found(router: &mut Router, tracks: &[TrackMeta]) {
        search_results(router, 1, tracks.to_vec());
    }

    fn command(router: &mut Router, command: Command) -> Vec<Outbound> {
        router.relay(Inbound::Command(command))
    }

    fn play_now(router: &mut Router, track: TrackMeta) -> Vec<Outbound> {
        command(
            router,
            Command::PlayNow {
                track,
                origin: Origin::Pick,
            },
        )
    }

    fn apple_players(router: &mut Router) -> Vec<PlayerCommand> {
        router
            .take_apple_requests()
            .into_iter()
            .filter_map(|request| match request {
                AppleRequest::Player(command) => Some(command),
                _ => None,
            })
            .collect()
    }

    fn apple_window(router: &mut Router) -> PlayerWindow {
        apple_players(router)
            .into_iter()
            .rev()
            .find_map(|command| match command {
                PlayerCommand::LoadWindow(window) => Some(window),
                _ => None,
            })
            .expect("an Apple window")
    }

    fn open(
        router: &Router,
    ) -> (
        Option<banana_core::session::EntryView>,
        bool,
        Vec<banana_core::session::EntryView>,
    ) {
        match router.snapshot() {
            QueueSnapshot::Open {
                current,
                playing,
                picks,
                ..
            } => (current, playing, picks),
            QueueSnapshot::Locked { .. } => panic!("the queue is locked"),
        }
    }

    fn title(view: &banana_core::session::EntryView) -> &str {
        view.entry.track.title.as_str()
    }

    fn refused(outbound: &[Outbound], code: IpcError) -> bool {
        matches!(outbound, [Outbound::Error { code: got }] if *got == code)
    }

    fn art_in(outbound: &[Outbound]) -> Option<Option<String>> {
        outbound.iter().find_map(|message| match message {
            Outbound::Snapshot(QueueSnapshot::Open { current, .. }) => {
                Some(current.as_ref().and_then(|view| view.art_url.clone()))
            }
            _ => None,
        })
    }

    #[test]
    fn only_the_current_apple_entry_shows_its_art() {
        const ART: &str = "/art/0123456789abcdef0123456789abcdef.jpg";
        let (mut router, _) = router();
        found(&mut router, &[apple("1", "One"), apple("2", "Two")]);
        play_now(&mut router, apple("1", "One"));
        let entry = apple_window(&mut router).current.expect("current").entry;
        let art = |entry, path: &str| AppleEvent::Art {
            entry,
            path: path.into(),
        };
        // Another entry, or anything that is not an art route path, is ignored.
        let other = EntryId::from_raw(999_999);
        assert!(router.apple_event(art(other, ART)).is_empty());
        for bad in [
            "https://is1-ssl.mzstatic.com/a.jpg",
            "/art/0123456789ABCDEF0123456789abcdef.jpg",
            "/art/0123456789abcdef0123456789abcdef.gif",
            "/art/../0123456789abcdef0123456789abcd.jpg",
        ] {
            assert!(router.apple_event(art(entry, bad)).is_empty(), "{bad}");
        }
        let shown = router.apple_event(art(entry, ART));
        assert_eq!(art_in(&shown), Some(Some(ART.into())));
        // Later snapshots keep it while the entry is current.
        let paused = command(&mut router, Command::TogglePlay);
        assert_eq!(art_in(&paused), Some(Some(ART.into())));
        // The next item has none until its own art arrives.
        let moved = play_now(&mut router, apple("2", "Two"));
        assert_eq!(art_in(&moved), Some(None));
    }

    #[test]
    fn a_refused_apple_command_reaches_the_page_as_a_calm_error() {
        let (mut router, _) = router();
        for (busy, code) in [
            (true, IpcError::AppleBusy),
            (false, IpcError::AppleUnavailable),
        ] {
            let out = router.apple_event(AppleEvent::CommandFailed { busy });
            assert!(refused(&out, code), "{out:?}");
        }
    }

    #[test]
    fn the_route_is_off_until_enabled_and_only_in_local_mode() {
        let mut demo = Router::new(HostMode::Demo);
        assert!(!demo.enable_apple());
        let mut router = Router::with_local(Box::new(Recorder::default()), library());
        for message in [
            Inbound::AppleSignIn { click: 1 },
            Inbound::AppleSignOut,
            Inbound::AppleRetry,
            Inbound::AppleSearch { query: "x".into() },
            Inbound::AppleArtist {
                artist: CatalogId::new("5").unwrap(),
            },
        ] {
            assert!(refused(&router.relay(message), IpcError::NotAllowed));
        }
        found(&mut router, &[apple("1", "One")]);
        assert!(refused(
            &play_now(&mut router, apple("1", "One")),
            IpcError::NotAllowed
        ));
        assert!(router.take_apple_requests().is_empty());
        assert!(router.apple_status().is_none());
    }

    #[test]
    fn saving_a_level_before_the_route_is_on_is_seeded_once_apple_starts() {
        use banana_store::Preferences;
        let engine = Recorder::default();
        let mut router = Router::with_local(Box::new(engine.clone()), library());
        router.set_preferences(Preferences {
            volume: 25,
            muted: true,
            ..Preferences::default()
        });
        // The route is off, so only the local engine gets the saved gain.
        let local: Vec<_> = engine
            .take()
            .into_iter()
            .filter(|command| matches!(command, PlayerCommand::SetVolume { .. }))
            .collect();
        assert_eq!(
            local.last(),
            Some(&PlayerCommand::SetVolume {
                percent: 25,
                muted: true
            })
        );
        assert!(router.enable_apple());
        assert!(apple_players(&mut router).is_empty());
        router.sync_apple_volume();
        assert_eq!(
            apple_players(&mut router),
            [PlayerCommand::SetVolume {
                percent: 25,
                muted: true
            }]
        );
        // Apple's seed does not rewrite the saved settings or apply the local gain a second time.
        assert_eq!(router.settings_snapshot().volume, 25);
        assert!(router.settings_snapshot().muted);
        assert!(
            engine
                .take()
                .iter()
                .all(|command| !matches!(command, PlayerCommand::SetVolume { .. }))
        );
    }

    #[test]
    fn startup_with_apple_is_local_and_stays_local_without_folders() {
        let mut router = Router::with_engines(Box::new(Recorder::default()));
        assert_eq!(router.mode(), HostMode::Demo);
        assert!(router.start_apple_route());
        assert_eq!(router.mode(), HostMode::Local);
        router.set_roots(vec![PlainText::sanitize("C:/Music")]);
        router.set_roots(Vec::new());
        assert_eq!(
            router.mode(),
            HostMode::Local,
            "no switch back to Demo mid-session"
        );
    }

    #[test]
    fn page_metadata_for_an_unknown_catalog_id_is_refused() {
        let (mut router, _) = router();
        assert!(refused(
            &play_now(&mut router, apple("7", "Page title")),
            IpcError::NotAllowed
        ));
        let library = TrackMeta {
            identity: TrackIdentity::LibraryUpload(LibraryId::new("i.AbC").unwrap()),
            ..apple("7", "x")
        };
        assert!(refused(
            &play_now(&mut router, library),
            IpcError::NotAllowed
        ));
        found(&mut router, &[apple("7", "Trusted title")]);
        play_now(&mut router, apple("7", "Spoofed <title>"));
        let (current, _, _) = open(&router);
        assert_eq!(
            title(&current.unwrap()),
            "Trusted title",
            "the router's metadata, not the page's"
        );
        // Results carry only catalog songs; anything else never enters the allowlist.
        router.apple_event(AppleEvent::Tracks(vec![TrackMeta {
            identity: TrackIdentity::Local(local_id(9)),
            ..apple("8", "x")
        }]));
        assert_eq!(router.apple.allowed.len(), 1);
    }

    #[test]
    fn the_allowlist_is_bounded_and_forgets_the_oldest_first() {
        let (mut router, _) = router();
        let tracks: Vec<TrackMeta> = (0..=APPLE_ALLOWLIST_CAP)
            .map(|n| apple(&n.to_string(), "t"))
            .collect();
        router.apple_event(AppleEvent::Tracks(tracks));
        assert_eq!(router.apple.allowed.len(), APPLE_ALLOWLIST_CAP);
        assert!(refused(
            &play_now(&mut router, apple("0", "t")),
            IpcError::NotAllowed
        ));
        assert!(!refused(
            &play_now(&mut router, apple("1", "t")),
            IpcError::NotAllowed
        ));
    }

    #[test]
    fn an_apple_item_plays_pauses_seeks_and_ends_on_the_apple_engine() {
        let (mut router, engine) = router();
        found(&mut router, &[apple("1", "One")]);
        play_now(&mut router, apple("1", "One"));
        let window = apple_window(&mut router);
        let slot = window.current.clone().expect("the Apple engine plays it");
        assert!(window.playing);
        let base = engine.last_window().expect("the base engine is told");
        assert!(
            base.current.is_none() && base.next == [None, None],
            "{base:?}"
        );
        let entry = slot.entry;
        router.apple_event(AppleEvent::Report(PlayerReport::Accepted {
            rev: window.rev,
            entry,
        }));
        router.apple_event(AppleEvent::Report(PlayerReport::Started { entry }));
        router.apple_event(AppleEvent::Report(PlayerReport::Position {
            entry,
            position_ms: 31_000,
        }));
        let (current, playing, _) = open(&router);
        let current = current.unwrap();
        assert_eq!(current.availability, Availability::Confirmed);
        assert!(playing);

        command(&mut router, Command::TogglePlay);
        assert_eq!(apple_players(&mut router), [PlayerCommand::Pause]);
        assert!(
            engine
                .take()
                .iter()
                .all(|c| !matches!(c, PlayerCommand::Pause)),
            "not the base engine"
        );
        command(
            &mut router,
            Command::SeekCommit {
                position_ms: 40_000,
            },
        );
        assert!(apple_players(&mut router).contains(&PlayerCommand::Seek {
            position_ms: 40_000
        }));
        command(
            &mut router,
            Command::SetVolume {
                percent: 30,
                muted: false,
            },
        );
        assert!(
            apple_players(&mut router).contains(&PlayerCommand::SetVolume {
                percent: 30,
                muted: false
            })
        );
        assert!(engine.take().contains(&PlayerCommand::SetVolume {
            percent: 30,
            muted: false
        }));

        router.apple_event(AppleEvent::Report(PlayerReport::Ended { entry }));
        router.tick(1_000);
        let (_, playing, _) = open(&router);
        assert!(!playing, "the queue ran out and nothing plays");
    }

    #[test]
    fn auto_advance_goes_apple_to_local_to_apple() {
        let (mut router, engine) = router();
        found(&mut router, &[apple("1", "One"), apple("2", "Two")]);
        play_now(&mut router, apple("1", "One"));
        command(
            &mut router,
            Command::PlayNext {
                track: apple("2", "Two"),
            },
        );
        command(&mut router, Command::PlayNext { track: local(1) });
        // Queue: One (Apple), Local 1, Two (Apple).
        let window = apple_window(&mut router);
        let one = window.current.clone().unwrap().entry;
        assert!(
            window.next[0].is_none(),
            "a local slot is not the Apple engine's"
        );
        let two = window.next[1]
            .clone()
            .expect("the Apple engine checks Two ahead")
            .entry;
        router.apple_event(AppleEvent::Report(PlayerReport::Accepted {
            rev: window.rev,
            entry: two,
        }));
        let (_, _, picks) = open(&router);
        let two_view = picks.iter().find(|view| view.entry.id == two).unwrap();
        assert_eq!(two_view.availability, Availability::Confirmed);

        router.apple_event(AppleEvent::Report(PlayerReport::Ended { entry: one }));
        router.tick(1_000);
        let (current, _, _) = open(&router);
        assert_eq!(title(current.as_ref().unwrap()), "Local 1");
        let base = engine
            .last_window()
            .expect("the base engine plays the local item");
        assert!(
            base.current
                .as_ref()
                .is_some_and(|slot| matches!(slot.track.identity, TrackIdentity::Local(_)))
        );
        assert_eq!(base.next, [None, None], "cut before the Apple item");
        let window = apple_window(&mut router);
        assert!(window.current.is_none(), "the Apple engine stops");
        let local_entry = base.current.unwrap().entry;

        engine.push(PlayerReport::Ended { entry: local_entry });
        router.tick(2_000);
        router.tick(3_000);
        let (current, _, _) = open(&router);
        assert_eq!(title(current.as_ref().unwrap()), "Two");
        assert_eq!(apple_window(&mut router).current.unwrap().entry, two);
    }

    #[test]
    fn reports_count_only_for_items_the_apple_engine_was_given() {
        let (mut router, _) = router();
        found(&mut router, &[apple("1", "One")]);
        command(&mut router, Command::PlayNext { track: local(1) });
        command(&mut router, Command::TogglePlay);
        let (current, _, _) = open(&router);
        let local_entry = current.unwrap().entry.id;
        let before = router.snapshot();
        for report in [
            PlayerReport::Ended { entry: local_entry },
            PlayerReport::Failed {
                entry: local_entry,
                reason: UnavailableReason::Connection,
            },
            PlayerReport::Accepted {
                rev: WindowRev(1),
                entry: local_entry,
            },
            PlayerReport::EngineRestarted,
        ] {
            assert!(router.apple_event(AppleEvent::Report(report)).is_empty());
        }
        assert_eq!(router.snapshot(), before);
    }

    fn fresh_click(out: &[Outbound]) -> Option<u32> {
        out.iter().find_map(|m| match m {
            Outbound::AppleStatus {
                state: AppleState::SignedOut,
                click,
                ..
            } => *click,
            _ => None,
        })
    }

    /// Sol (98ec8ea) finding 1: a legitimate click that arrives after a newer status burned that status's value. The card
    /// gets a fresh value so Sign in works again, a bounded number of times per helper status, so a loop cannot farm them.
    #[test]
    fn a_stale_click_gets_a_fresh_sign_in_value_a_few_times() {
        let (mut router, _) = router();
        let status = router.apple_event(AppleEvent::Status {
            state: AppleState::SignedOut,
            reason: None,
        });
        let old = fresh_click(&status).expect("a value");
        let status = router.apple_event(AppleEvent::Status {
            state: AppleState::SignedOut,
            reason: None,
        });
        let current = fresh_click(&status).expect("a newer value");
        // The click of the older button arrives late.
        let out = router.relay(Inbound::AppleSignIn { click: old });
        assert!(matches!(
            out.first(),
            Some(Outbound::Error {
                code: IpcError::NotAllowed
            })
        ));
        let fresh = fresh_click(&out).expect("a fresh value after the refusal");
        assert_ne!(fresh, current);
        assert!(router.take_apple_requests().is_empty());
        // The fresh value signs in.
        assert!(
            router
                .relay(Inbound::AppleSignIn { click: fresh })
                .is_empty()
        );
        assert_eq!(router.take_apple_requests(), [AppleRequest::SignIn]);
        // The burned value stays refused, also once the attempt ended.
        router.apple_event(AppleEvent::Status {
            state: AppleState::SignedOut,
            reason: None,
        });
        assert!(matches!(
            router
                .relay(Inbound::AppleSignIn { click: current })
                .first(),
            Some(Outbound::Error {
                code: IpcError::NotAllowed
            })
        ));
        assert!(router.take_apple_requests().is_empty());
        // Bounded: after a few refreshes without a helper status, a refusal is only an error.
        let (mut router, _) = self::router();
        router.apple_event(AppleEvent::Status {
            state: AppleState::SignedOut,
            reason: None,
        });
        let mut refreshed = 0;
        for _ in 0..10 {
            if fresh_click(&router.relay(Inbound::AppleSignIn { click: 0 })).is_some() {
                refreshed += 1;
            }
        }
        assert_eq!(refreshed, MAX_CLICK_REFRESHES);
        assert!(router.take_apple_requests().is_empty());
        // A helper status starts the count again.
        router.apple_event(AppleEvent::Status {
            state: AppleState::SignedOut,
            reason: None,
        });
        assert!(fresh_click(&router.relay(Inbound::AppleSignIn { click: 0 })).is_some());
        // Not while signed in, and not while an accepted attempt is under way: that attempt ends with its own status.
        let (mut router, _) = self::router();
        assert!(refused(
            &router.relay(Inbound::AppleSignIn { click: 0 }),
            IpcError::NotAllowed
        ));
        let status = router.apple_event(AppleEvent::Status {
            state: AppleState::SignedOut,
            reason: None,
        });
        let click = fresh_click(&status).unwrap();
        assert!(router.relay(Inbound::AppleSignIn { click }).is_empty());
        assert!(refused(
            &router.relay(Inbound::AppleSignIn { click }),
            IpcError::NotAllowed
        ));
    }

    #[test]
    fn a_click_value_signs_in_once_and_only_while_signed_out() {
        let (mut router, _) = router();
        assert!(
            refused(
                &router.relay(Inbound::AppleSignIn { click: 5 }),
                IpcError::NotAllowed
            ),
            "connected"
        );
        let status = router.apple_event(AppleEvent::Status {
            state: AppleState::SignedOut,
            reason: None,
        });
        let [
            Outbound::AppleStatus {
                click: Some(click), ..
            },
        ] = status.as_slice()
        else {
            panic!("a click value with the Sign in button: {status:?}");
        };
        let click = *click;
        // A wrong value is refused and burns the current one; the card gets a fresh value (see the stale click test).
        let out = router.relay(Inbound::AppleSignIn { click: click ^ 1 });
        assert!(matches!(
            out.first(),
            Some(Outbound::Error {
                code: IpcError::NotAllowed
            })
        ));
        assert!(router.take_apple_requests().is_empty());
        // The burned value stays burned, so it cannot be guessed in a loop.
        assert!(matches!(
            router.relay(Inbound::AppleSignIn { click }).first(),
            Some(Outbound::Error {
                code: IpcError::NotAllowed
            })
        ));
        assert!(router.take_apple_requests().is_empty());
        let status = router.apple_event(AppleEvent::Status {
            state: AppleState::SignedOut,
            reason: None,
        });
        let [
            Outbound::AppleStatus {
                click: Some(click), ..
            },
        ] = status.as_slice()
        else {
            panic!("a new value");
        };
        let click = *click;
        assert!(router.relay(Inbound::AppleSignIn { click }).is_empty());
        assert_eq!(router.take_apple_requests(), [AppleRequest::SignIn]);
        assert!(
            refused(
                &router.relay(Inbound::AppleSignIn { click }),
                IpcError::NotAllowed
            ),
            "one shot; the attempt under way ends with its own status"
        );
        // Other states carry no value.
        let status = router.apple_event(AppleEvent::Status {
            state: AppleState::Connected,
            reason: None,
        });
        assert!(matches!(
            status.as_slice(),
            [Outbound::AppleStatus { click: None, .. }]
        ));
    }

    #[test]
    fn search_runs_only_when_connected_and_fills_the_allowlist() {
        let (mut router, _) = router();
        assert!(
            router
                .relay_with_id(
                    4,
                    Inbound::AppleSearch {
                        query: "song".into()
                    }
                )
                .is_empty()
        );
        assert_eq!(
            router.take_apple_requests(),
            [AppleRequest::Search {
                query_id: 4,
                query: "song".into()
            }]
        );
        let mut tracks: Vec<TrackMeta> = (0..30).map(|n| apple(&n.to_string(), "t")).collect();
        tracks.insert(0, local(1));
        let results = search_results(&mut router, 4, tracks);
        let [
            Outbound::AppleSearchResults {
                query_id: 4,
                tracks,
            },
        ] = results.as_slice()
        else {
            panic!("{results:?}");
        };
        assert_eq!(tracks.len(), MAX_APPLE_RESULTS);
        assert!(
            tracks
                .iter()
                .all(|t| matches!(t.identity, TrackIdentity::Catalog(_)))
        );
        assert!(
            router
                .allowed_apple_track(&apple("0", "t").identity)
                .is_some()
        );
        // S5 contract: a failed search answers with `appleSearchFailed` and the id of the search it answers.
        ask_search(&mut router, 5);
        let out = router.apple_event(AppleEvent::SearchFailed {
            query_id: 5,
            busy: true,
        });
        assert!(
            matches!(
                out.as_slice(),
                [Outbound::AppleSearchFailed {
                    query_id: 5,
                    code: AppleSearchFailure::AppleBusy
                }]
            ),
            "{out:?}"
        );
        ask_search(&mut router, 6);
        let out = router.apple_event(AppleEvent::SearchFailed {
            query_id: 6,
            busy: false,
        });
        assert!(
            matches!(
                out.as_slice(),
                [Outbound::AppleSearchFailed {
                    query_id: 6,
                    code: AppleSearchFailure::AppleUnavailable
                }]
            ),
            "{out:?}"
        );
        router.apple_event(AppleEvent::Status {
            state: AppleState::Recovering,
            reason: None,
        });
        let out = router.relay_with_id(
            7,
            Inbound::AppleSearch {
                query: "song".into(),
            },
        );
        assert!(
            matches!(
                out.as_slice(),
                [Outbound::AppleSearchFailed {
                    query_id: 7,
                    code: AppleSearchFailure::AppleUnavailable
                }]
            ),
            "{out:?}"
        );
        // A query over the bound stays a plain error.
        assert!(refused(
            &router.relay_with_id(
                8,
                Inbound::AppleSearch {
                    query: "x".repeat(MAX_QUERY_BYTES + 1)
                }
            ),
            IpcError::Bounds
        ));
        assert!(router.take_apple_requests().is_empty());
    }

    const COVER: &str = "/art/0123456789abcdef0123456789abcdef.jpg";

    fn cover(router: &mut Router, query_id: u32, id: &str, path: &str) -> Vec<Outbound> {
        router.apple_event(AppleEvent::SearchArt {
            query_id,
            id: CatalogId::new(id).unwrap(),
            path: path.to_owned(),
        })
    }

    #[test]
    fn a_cover_goes_to_the_page_only_for_a_listed_search_and_track_and_only_once() {
        let (mut router, _) = router();
        // Nothing is listed yet: a cover for a search nobody answered is dropped.
        assert!(cover(&mut router, 4, "10", COVER).is_empty());
        search_results(&mut router, 4, vec![apple("10", "t"), apple("11", "u")]);
        let out = cover(&mut router, 4, "10", COVER);
        assert!(
            matches!(
                out.as_slice(),
                [Outbound::AppleSearchArt { query_id: 4, id, art_url }] if id == "10" && art_url == COVER
            ),
            "{out:?}"
        );
        // The same cover again, a track the search did not return and another search: all dropped.
        assert!(cover(&mut router, 4, "10", COVER).is_empty(), "once");
        assert!(
            cover(&mut router, 4, "99", COVER).is_empty(),
            "not a result"
        );
        assert!(
            cover(&mut router, 5, "11", COVER).is_empty(),
            "not that search"
        );
        // The other track of the search still gets its cover.
        assert_eq!(cover(&mut router, 4, "11", COVER).len(), 1);
    }

    #[test]
    fn a_cover_must_be_a_local_art_path_and_a_refused_one_does_not_use_up_the_track() {
        let (mut router, _) = router();
        search_results(&mut router, 4, vec![apple("10", "t")]);
        for bad in [
            "https://is1-ssl.mzstatic.com/image/a.jpg",
            "//is1-ssl.mzstatic.com/image/a.jpg",
            "http://localhost/art/0123456789abcdef0123456789abcdef.jpg",
            "banana://localhost/art/0123456789abcdef0123456789abcdef.jpg",
            "/art/0123456789ABCDEF0123456789abcdef.jpg",
            "/art/0123456789abcdef0123456789abcdef.gif",
            "/art/0123456789abcdef.jpg",
            "/art/../0123456789abcdef0123456789abcdef.jpg",
            "/art/0123456789abcdef0123456789abcdef.jpg?x=1",
            "/art/0123456789abcdef0123456789abcdef.jpg ",
            "javascript:alert(1)",
            "data:image/png;base64,AAAA",
            "",
        ] {
            assert!(cover(&mut router, 4, "10", bad).is_empty(), "{bad}");
        }
        // The track is still waiting for a good one.
        assert_eq!(
            cover(
                &mut router,
                4,
                "10",
                "/art/0123456789abcdef0123456789abcdef.png"
            )
            .len(),
            1
        );
    }

    #[test]
    fn covers_are_kept_for_the_latest_searches_only_and_a_new_answer_replaces_its_search() {
        let (mut router, _) = router();
        for query_id in 1..=SEARCH_ART_QUERIES as u32 {
            search_results(&mut router, query_id, vec![apple("10", "t")]);
        }
        // One more search pushes out the oldest one.
        let newest = SEARCH_ART_QUERIES as u32 + 1;
        search_results(&mut router, newest, vec![apple("10", "t")]);
        assert!(
            cover(&mut router, 1, "10", COVER).is_empty(),
            "the oldest search"
        );
        assert_eq!(cover(&mut router, 2, "10", COVER).len(), 1);
        assert_eq!(cover(&mut router, newest, "10", COVER).len(), 1);
        assert!(router.apple.search_art.len() <= SEARCH_ART_QUERIES);
        // An answer for a search id that is listed replaces it, so its covers are asked for again.
        search_results(&mut router, 3, vec![apple("20", "t")]);
        assert!(
            cover(&mut router, 3, "10", COVER).is_empty(),
            "the old answer is gone"
        );
        assert_eq!(cover(&mut router, 3, "20", COVER).len(), 1);
    }

    #[test]
    fn a_search_answer_keeps_at_most_the_allowed_results_for_covers() {
        let (mut router, _) = router();
        let mut tracks: Vec<TrackMeta> = (0..40).map(|n| apple(&n.to_string(), "t")).collect();
        tracks.insert(0, local(1));
        search_results(&mut router, 4, tracks);
        let waiting = router
            .apple
            .search_art
            .iter()
            .find(|(known, _)| *known == 4)
            .map(|(_, ids)| ids.len());
        assert_eq!(waiting, Some(MAX_APPLE_RESULTS));
        // Result number 26 was cut from the answer, so it gets no cover either.
        assert!(cover(&mut router, 4, "30", COVER).is_empty());
        assert_eq!(cover(&mut router, 4, "24", COVER).len(), 1);
    }

    #[test]
    fn covers_stop_when_the_route_is_off_and_after_a_sign_out_or_another_account() {
        let (mut router, _) = router();
        search_results(&mut router, 4, vec![apple("10", "t"), apple("11", "u")]);
        router.relay(Inbound::AppleSignOut);
        assert!(
            cover(&mut router, 4, "10", COVER).is_empty(),
            "a sign out forgets the searches"
        );
        let mut off = Router::new(HostMode::Demo);
        assert!(!off.apple_enabled());
        assert!(cover(&mut off, 4, "10", COVER).is_empty());
    }

    // ---------- artist pages ----------

    fn cid(id: &str) -> CatalogId {
        CatalogId::new(id).unwrap()
    }

    fn album(id: &str) -> AppleAlbum {
        AppleAlbum {
            id: cid(id),
            name: PlainText::sanitize("Album"),
            year: Some(2020),
            track_count: Some(10),
        }
    }

    fn artist_page(
        router: &mut Router,
        request: u32,
        songs: Vec<TrackMeta>,
        albums: Vec<AppleAlbum>,
    ) -> Vec<Outbound> {
        ask_artist(router, request, "5765");
        router.apple_event(AppleEvent::ArtistPage {
            request,
            artist: cid("5765"),
            name: PlainText::sanitize("Band"),
            songs,
            albums,
        })
    }

    /// The page asks for an artist the router knows: the request is live until an answer settles it.
    fn ask_artist(router: &mut Router, request: u32, artist: &str) {
        router.allow_apple_artist(cid(artist));
        let out = open_artist(router, request, artist);
        assert!(out.is_empty(), "{out:?}");
        router.take_apple_requests();
    }

    fn not_listed(out: &[Outbound], request: u32) -> bool {
        matches!(
            out,
            [Outbound::AppleArtistFailed { request: r, code: AppleArtistFailure::NotListed }] if *r == request
        )
    }

    fn open_artist(router: &mut Router, id: u32, artist: &str) -> Vec<Outbound> {
        router.relay_with_id(
            id,
            Inbound::AppleArtist {
                artist: cid(artist),
            },
        )
    }

    fn picture(
        router: &mut Router,
        request: u32,
        kind: ArtistArtKind,
        id: &str,
        path: &str,
    ) -> Vec<Outbound> {
        router.apple_event(AppleEvent::ArtistArt {
            request,
            kind,
            id: cid(id),
            path: path.to_owned(),
        })
    }

    #[test]
    fn the_page_may_open_only_artists_the_router_handed_out_and_only_while_connected() {
        let (mut router, _) = router();
        // Nobody has named this artist yet: the request ends at once with its own code.
        assert!(not_listed(&open_artist(&mut router, 3, "5765"), 3));
        assert!(router.take_apple_requests().is_empty());
        // The artist of a song the router knows is named by a `TrackArtists` event.
        found(&mut router, &[apple("100", "Song")]);
        let out = router.apple_event(AppleEvent::TrackArtists(vec![
            (cid("100"), cid("5765")),
            (cid("999"), cid("777")),
        ]));
        let [Outbound::AppleTrackArtists { tracks }] = out.as_slice() else {
            panic!("{out:?}");
        };
        assert_eq!(
            tracks.len(),
            1,
            "a song the router never handed out is not passed on"
        );
        assert_eq!(
            (tracks[0].id.as_str(), tracks[0].artist.as_str()),
            ("100", "5765")
        );
        assert!(not_listed(&open_artist(&mut router, 4, "777"), 4));
        assert!(open_artist(&mut router, 5, "5765").is_empty());
        assert_eq!(
            router.take_apple_requests(),
            [AppleRequest::Artist {
                request: 5,
                artist: cid("5765")
            }]
        );
        // Not connected any more: a calm failure that names the request, and nothing is sent.
        router.apple_event(AppleEvent::Status {
            state: AppleState::Recovering,
            reason: None,
        });
        let out = open_artist(&mut router, 6, "5765");
        assert!(
            matches!(
                out.as_slice(),
                [Outbound::AppleArtistFailed {
                    request: 6,
                    code: AppleArtistFailure::AppleUnavailable
                }]
            ),
            "{out:?}"
        );
        assert!(router.take_apple_requests().is_empty());
        // Nothing at all to name: no message.
        assert!(
            router
                .apple_event(AppleEvent::TrackArtists(Vec::new()))
                .is_empty()
        );
        assert!(
            router
                .apple_event(AppleEvent::TrackArtists(vec![(cid("999"), cid("1"))]))
                .is_empty()
        );
    }

    #[test]
    fn an_artist_page_fills_the_allowlist_and_is_capped() {
        let (mut router, _) = router();
        let mut songs: Vec<TrackMeta> = (0..40)
            .map(|n| apple(&format!("{}", 100 + n), "t"))
            .collect();
        songs.insert(0, local(1));
        let albums: Vec<AppleAlbum> = (0..40).map(|n| album(&format!("{}", 500 + n))).collect();
        let out = artist_page(&mut router, 5, songs, albums);
        let [
            Outbound::AppleArtistPage {
                request: 5,
                artist,
                name,
                songs,
                albums,
            },
        ] = out.as_slice()
        else {
            panic!("{out:?}");
        };
        assert_eq!((artist.as_str(), name.as_str()), ("5765", "Band"));
        assert_eq!(songs.len(), MAX_APPLE_ARTIST_SONGS);
        assert_eq!(albums.len(), MAX_APPLE_ARTIST_ALBUMS);
        assert!(
            songs
                .iter()
                .all(|t| matches!(t.identity, TrackIdentity::Catalog(_)))
        );
        // The songs may be queued now, and the artist may be opened again (a retry or a later visit).
        assert!(
            router
                .allowed_apple_track(&apple("100", "t").identity)
                .is_some()
        );
        assert!(
            router
                .allowed_apple_track(&apple("119", "t").identity)
                .is_some()
        );
        assert!(
            router
                .allowed_apple_track(&apple("120", "t").identity)
                .is_none(),
            "cut from the page"
        );
        assert!(open_artist(&mut router, 6, "5765").is_empty());
        assert_eq!(router.take_apple_requests().len(), 1);
    }

    #[test]
    fn a_picture_goes_to_the_page_only_for_a_listed_page_and_item_and_only_once() {
        let (mut router, _) = router();
        assert!(
            picture(&mut router, 5, ArtistArtKind::Artist, "5765", COVER).is_empty(),
            "no page yet"
        );
        artist_page(&mut router, 5, vec![apple("100", "t")], vec![album("500")]);
        for (kind, id) in [
            (ArtistArtKind::Artist, "5765"),
            (ArtistArtKind::Album, "500"),
            (ArtistArtKind::Song, "100"),
        ] {
            let out = picture(&mut router, 5, kind, id, COVER);
            assert!(
                matches!(out.as_slice(), [Outbound::AppleArtistArt { request: 5, kind: k, id: i, art_url }] if *k == kind && i.as_str() == id && art_url == COVER),
                "{kind:?} {id}: {out:?}"
            );
            assert!(
                picture(&mut router, 5, kind, id, COVER).is_empty(),
                "{kind:?} once"
            );
        }
        // Another page, another kind for the same id, and an id the page did not name.
        artist_page(&mut router, 6, vec![apple("100", "t")], vec![album("500")]);
        assert!(
            picture(&mut router, 7, ArtistArtKind::Album, "500", COVER).is_empty(),
            "another page"
        );
        assert!(
            picture(&mut router, 6, ArtistArtKind::Song, "500", COVER).is_empty(),
            "wrong kind"
        );
        assert!(
            picture(&mut router, 6, ArtistArtKind::Album, "501", COVER).is_empty(),
            "not on the page"
        );
        assert_eq!(
            picture(&mut router, 6, ArtistArtKind::Album, "500", COVER).len(),
            1
        );
    }

    #[test]
    fn a_picture_must_be_a_local_art_path_and_a_refused_one_does_not_use_up_its_picture() {
        let (mut router, _) = router();
        artist_page(&mut router, 5, vec![apple("100", "t")], Vec::new());
        for bad in [
            "https://is1-ssl.mzstatic.com/image/a.jpg",
            "//is1-ssl.mzstatic.com/image/a.jpg",
            "http://localhost/art/0123456789abcdef0123456789abcdef.jpg",
            "banana://localhost/art/0123456789abcdef0123456789abcdef.jpg",
            "/art/0123456789ABCDEF0123456789abcdef.jpg",
            "/art/0123456789abcdef0123456789abcdef.gif",
            "/art/0123456789abcdef.jpg",
            "/art/../0123456789abcdef0123456789abcdef.jpg",
            "/art/0123456789abcdef0123456789abcdef.jpg?x=1",
            "javascript:alert(1)",
            "data:image/png;base64,AAAA",
            "",
        ] {
            assert!(
                picture(&mut router, 5, ArtistArtKind::Song, "100", bad).is_empty(),
                "{bad}"
            );
        }
        assert_eq!(
            picture(&mut router, 5, ArtistArtKind::Song, "100", COVER).len(),
            1
        );
    }

    #[test]
    fn pictures_are_kept_for_the_latest_pages_only_and_a_new_answer_replaces_its_request() {
        let (mut router, _) = router();
        for request in 1..=ARTIST_ART_PAGES as u32 + 1 {
            artist_page(&mut router, request, vec![apple("100", "t")], Vec::new());
        }
        assert!(
            picture(&mut router, 1, ArtistArtKind::Artist, "5765", COVER).is_empty(),
            "the oldest page"
        );
        assert_eq!(
            picture(&mut router, 2, ArtistArtKind::Artist, "5765", COVER).len(),
            1
        );
        assert!(router.apple.artist_art.len() <= ARTIST_ART_PAGES);
        // The same request answered again lists its pictures again.
        artist_page(&mut router, 3, vec![apple("101", "u")], Vec::new());
        assert!(
            picture(&mut router, 3, ArtistArtKind::Song, "100", COVER).is_empty(),
            "the old answer is gone"
        );
        assert_eq!(
            picture(&mut router, 3, ArtistArtKind::Song, "101", COVER).len(),
            1
        );
    }

    #[test]
    fn a_failed_artist_page_names_its_request() {
        let (mut router, _) = router();
        for (failure, code) in [
            (AppleArtistFailure::AppleBusy, AppleArtistFailure::AppleBusy),
            (AppleArtistFailure::NotFound, AppleArtistFailure::NotFound),
            (
                AppleArtistFailure::AppleUnavailable,
                AppleArtistFailure::AppleUnavailable,
            ),
        ] {
            ask_artist(&mut router, 9, "5765");
            let out = router.apple_event(AppleEvent::ArtistFailed {
                request: 9,
                failure,
            });
            assert!(
                matches!(out.as_slice(), [Outbound::AppleArtistFailed { request: 9, code: c }] if *c == code),
                "{out:?}"
            );
            // The request is over: the same answer again, or one for a request nobody made, is dropped.
            assert!(
                router
                    .apple_event(AppleEvent::ArtistFailed {
                        request: 9,
                        failure
                    })
                    .is_empty()
            );
        }
        assert!(
            router
                .apple_event(AppleEvent::ArtistFailed {
                    request: 77,
                    failure: AppleArtistFailure::NotFound
                })
                .is_empty()
        );
    }

    #[test]
    fn artists_are_remembered_up_to_a_cap_and_forgotten_with_the_account() {
        let (mut router, _) = router();
        found(&mut router, &[apple("100", "t")]);
        let many: Vec<(CatalogId, CatalogId)> = (0..APPLE_ARTIST_CAP as u32 + 10)
            .map(|n| (cid("100"), cid(&format!("{}", 10_000 + n))))
            .collect();
        for chunk in many.chunks(MAX_APPLE_RESULTS) {
            router.apple_event(AppleEvent::TrackArtists(chunk.to_vec()));
        }
        assert_eq!(router.apple.artists.len(), APPLE_ARTIST_CAP);
        assert!(
            not_listed(&open_artist(&mut router, 1, "10000"), 1),
            "the oldest is forgotten, and the page is told so"
        );
        let newest = format!("{}", 10_000 + APPLE_ARTIST_CAP as u32 + 9);
        assert!(open_artist(&mut router, 2, &newest).is_empty());
        // Sign out wipes the artists and the waiting pictures.
        artist_page(&mut router, 7, vec![apple("100", "t")], Vec::new());
        router.relay(Inbound::AppleSignOut);
        assert!(router.apple.artists.is_empty() && router.apple.artist_art.is_empty());
        assert!(picture(&mut router, 7, ArtistArtKind::Artist, "5765", COVER).is_empty());
    }

    #[test]
    fn an_artist_page_nobody_asked_for_changes_nothing() {
        let (mut router, _) = router();
        let out = router.apple_event(AppleEvent::ArtistPage {
            request: 5,
            artist: cid("5765"),
            name: PlainText::sanitize("Band"),
            songs: vec![apple("100", "t")],
            albums: vec![album("500")],
        });
        assert!(out.is_empty(), "{out:?}");
        assert!(router.apple.artists.is_empty());
        assert!(
            router
                .allowed_apple_track(&apple("100", "t").identity)
                .is_none()
        );
        assert!(picture(&mut router, 5, ArtistArtKind::Artist, "5765", COVER).is_empty());
        // A request settles once: its page is taken, and a second answer for it is dropped.
        let out = artist_page(&mut router, 6, vec![apple("100", "t")], Vec::new());
        assert_eq!(out.len(), 1);
        let out = router.apple_event(AppleEvent::ArtistPage {
            request: 6,
            artist: cid("5765"),
            name: PlainText::sanitize("Band"),
            songs: vec![apple("101", "u")],
            albums: Vec::new(),
        });
        assert!(out.is_empty(), "{out:?}");
        assert!(
            router
                .allowed_apple_track(&apple("101", "u").identity)
                .is_none()
        );
    }

    #[test]
    fn a_page_in_flight_at_sign_out_is_dropped_and_cannot_refill_the_allowlist() {
        let (mut router, _) = router();
        ask_artist(&mut router, 5, "5765");
        ask_artist(&mut router, 6, "5766");
        // The page signs out: each waiting request ends with a calm failure that names it.
        let out = router.relay(Inbound::AppleSignOut);
        let failed: Vec<(u32, AppleArtistFailure)> = out
            .iter()
            .filter_map(|m| match m {
                Outbound::AppleArtistFailed { request, code } => Some((*request, *code)),
                _ => None,
            })
            .collect();
        assert_eq!(
            failed,
            [
                (5, AppleArtistFailure::AppleUnavailable),
                (6, AppleArtistFailure::AppleUnavailable)
            ]
        );
        // Their pages arrive late: nothing is accepted, and the artist cannot be opened after a reconnect.
        for request in [5, 6] {
            let out = router.apple_event(AppleEvent::ArtistPage {
                request,
                artist: cid("5765"),
                name: PlainText::sanitize("Band"),
                songs: vec![apple("100", "t")],
                albums: vec![album("500")],
            });
            assert!(out.is_empty(), "{out:?}");
        }
        assert!(
            router
                .apple_event(AppleEvent::ArtistFailed {
                    request: 5,
                    failure: AppleArtistFailure::NotFound
                })
                .is_empty()
        );
        router.apple_event(AppleEvent::Status {
            state: AppleState::Connected,
            reason: None,
        });
        assert!(not_listed(&open_artist(&mut router, 7, "5765"), 7));
        assert!(
            router
                .allowed_apple_track(&apple("100", "t").identity)
                .is_none()
        );
        assert!(picture(&mut router, 5, ArtistArtKind::Artist, "5765", COVER).is_empty());
    }

    #[test]
    fn another_account_ends_the_waiting_artist_requests_too() {
        let (mut router, _) = router();
        router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
            "us", "aa",
        ))));
        ask_artist(&mut router, 5, "5765");
        // The same account again keeps the request.
        let out = router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
            "us", "aa",
        ))));
        assert!(
            !out.iter()
                .any(|m| matches!(m, Outbound::AppleArtistFailed { .. }))
        );
        // Another account: the request ends, and its page is dropped when it comes.
        let out = router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
            "us", "bb",
        ))));
        assert!(
            out.iter().any(|m| matches!(
                m,
                Outbound::AppleArtistFailed {
                    request: 5,
                    code: AppleArtistFailure::AppleUnavailable
                }
            )),
            "{out:?}"
        );
        let out = router.apple_event(AppleEvent::ArtistPage {
            request: 5,
            artist: cid("5765"),
            name: PlainText::sanitize("Band"),
            songs: Vec::new(),
            albums: Vec::new(),
        });
        assert!(out.is_empty(), "{out:?}");
        assert!(router.apple.artists.is_empty());
    }

    #[test]
    fn a_page_of_another_artist_than_the_one_asked_for_is_not_an_answer() {
        let (mut router, _) = router();
        ask_artist(&mut router, 5, "5765");
        let out = router.apple_event(AppleEvent::ArtistPage {
            request: 5,
            artist: cid("9999"),
            name: PlainText::sanitize("Someone else"),
            songs: vec![apple("100", "t")],
            albums: vec![album("500")],
        });
        assert!(
            matches!(
                out.as_slice(),
                [Outbound::AppleArtistFailed {
                    request: 5,
                    code: AppleArtistFailure::NotFound
                }]
            ),
            "{out:?}"
        );
        assert!(!router.apple.artists.contains(&cid("9999")));
        assert!(
            router
                .allowed_apple_track(&apple("100", "t").identity)
                .is_none()
        );
        assert!(picture(&mut router, 5, ArtistArtKind::Artist, "9999", COVER).is_empty());
        assert!(picture(&mut router, 5, ArtistArtKind::Album, "500", COVER).is_empty());
    }

    #[test]
    fn a_search_in_flight_at_sign_out_cannot_name_songs_or_artists_to_the_next_account() {
        let (mut router, _) = router();
        ask_search(&mut router, 5);
        ask_search(&mut router, 6);
        // The page signs out: each waiting search ends with a calm failure that names it.
        let out = router.relay(Inbound::AppleSignOut);
        let failed: Vec<u32> = out
            .iter()
            .filter_map(|m| match m {
                Outbound::AppleSearchFailed {
                    query_id,
                    code: AppleSearchFailure::AppleUnavailable,
                } => Some(*query_id),
                _ => None,
            })
            .collect();
        assert_eq!(failed, [5, 6]);
        // The delayed results, their covers and their artist links arrive after the reconnect: nothing is accepted.
        router.apple_event(AppleEvent::Status {
            state: AppleState::Connected,
            reason: None,
        });
        let out = router.apple_event(AppleEvent::SearchResults {
            query_id: 5,
            tracks: vec![apple("100", "Old song")],
        });
        assert!(out.is_empty(), "{out:?}");
        assert!(
            router
                .allowed_apple_track(&apple("100", "Old song").identity)
                .is_none()
        );
        assert!(
            cover(&mut router, 5, "100", COVER).is_empty(),
            "no cover for a dropped search"
        );
        let out = router.apple_event(AppleEvent::TrackArtists(vec![(cid("100"), cid("5765"))]));
        assert!(out.is_empty(), "{out:?}");
        assert!(not_listed(&open_artist(&mut router, 7, "5765"), 7));
        assert!(
            router
                .apple_event(AppleEvent::SearchFailed {
                    query_id: 6,
                    busy: false
                })
                .is_empty()
        );
        // A search made after the reconnect works as usual, and only then is its artist openable.
        let out = search_results(&mut router, 8, vec![apple("100", "Song")]);
        assert!(matches!(
            out.as_slice(),
            [Outbound::AppleSearchResults { query_id: 8, .. }]
        ));
        let out = router.apple_event(AppleEvent::TrackArtists(vec![(cid("100"), cid("5765"))]));
        assert!(matches!(
            out.as_slice(),
            [Outbound::AppleTrackArtists { .. }]
        ));
        assert!(open_artist(&mut router, 9, "5765").is_empty());
    }

    #[test]
    fn songs_and_artists_from_a_playback_lookup_go_with_the_account_and_a_fresh_lookup_works() {
        let (mut router, _) = router();
        // A lookup on the live account: its tracks may be queued from the page, and their artists may be opened.
        router.apple_event(AppleEvent::Tracks(vec![apple("100", "Song")]));
        let out = router.apple_event(AppleEvent::TrackArtists(vec![(cid("100"), cid("5765"))]));
        assert!(matches!(
            out.as_slice(),
            [Outbound::AppleTrackArtists { .. }]
        ));
        assert!(open_artist(&mut router, 3, "5765").is_empty());
        router.take_apple_requests();
        // Signed out: the songs and the artist are forgotten, and the worker sends nothing more for the old account. A link
        // event for a song the router no longer knows is dropped, so the old artist stays closed after the reconnect.
        router.relay(Inbound::AppleSignOut);
        router.apple_event(AppleEvent::Status {
            state: AppleState::Connected,
            reason: None,
        });
        assert!(
            router
                .allowed_apple_track(&apple("100", "Song").identity)
                .is_none()
        );
        let out = router.apple_event(AppleEvent::TrackArtists(vec![(cid("100"), cid("5765"))]));
        assert!(out.is_empty(), "{out:?}");
        assert!(not_listed(&open_artist(&mut router, 4, "5765"), 4));
        // A fresh lookup of the same account works as usual.
        router.apple_event(AppleEvent::Tracks(vec![apple("100", "Song")]));
        let out = router.apple_event(AppleEvent::TrackArtists(vec![(cid("100"), cid("5765"))]));
        assert!(matches!(
            out.as_slice(),
            [Outbound::AppleTrackArtists { .. }]
        ));
        assert!(open_artist(&mut router, 5, "5765").is_empty());
    }

    #[test]
    fn a_search_nobody_asked_for_or_answered_before_changes_nothing() {
        let (mut router, _) = router();
        let out = router.apple_event(AppleEvent::SearchResults {
            query_id: 5,
            tracks: vec![apple("100", "t")],
        });
        assert!(out.is_empty(), "{out:?}");
        assert!(
            router
                .allowed_apple_track(&apple("100", "t").identity)
                .is_none()
        );
        assert!(
            router
                .apple_event(AppleEvent::SearchFailed {
                    query_id: 5,
                    busy: true
                })
                .is_empty()
        );
        // A search settles once: its answer is taken, and a second one for it is dropped.
        assert_eq!(
            search_results(&mut router, 6, vec![apple("100", "t")]).len(),
            1
        );
        let out = router.apple_event(AppleEvent::SearchResults {
            query_id: 6,
            tracks: vec![apple("101", "u")],
        });
        assert!(out.is_empty(), "{out:?}");
        assert!(
            router
                .allowed_apple_track(&apple("101", "u").identity)
                .is_none()
        );
    }

    #[test]
    fn another_account_ends_the_waiting_searches_too_and_their_number_is_capped() {
        let (mut router, _) = router();
        router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
            "us", "aa",
        ))));
        ask_search(&mut router, 5);
        let same = router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
            "us", "aa",
        ))));
        assert!(
            !same
                .iter()
                .any(|m| matches!(m, Outbound::AppleSearchFailed { .. })),
            "the same account keeps its search"
        );
        let other = router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
            "us", "bb",
        ))));
        assert!(
            other.iter().any(|m| matches!(
                m,
                Outbound::AppleSearchFailed {
                    query_id: 5,
                    code: AppleSearchFailure::AppleUnavailable
                }
            )),
            "{other:?}"
        );
        let out = router.apple_event(AppleEvent::SearchResults {
            query_id: 5,
            tracks: vec![apple("100", "t")],
        });
        assert!(out.is_empty(), "{out:?}");
        // The oldest of too many waiting searches is forgotten, and its answer is dropped.
        for n in 0..=APPLE_SEARCH_REQUESTS as u32 {
            ask_search(&mut router, 100 + n);
        }
        assert_eq!(router.apple.search_requests.len(), APPLE_SEARCH_REQUESTS);
        let results = |router: &mut Router, query_id: u32| {
            router.apple_event(AppleEvent::SearchResults {
                query_id,
                tracks: Vec::new(),
            })
        };
        assert!(results(&mut router, 100).is_empty());
        assert_eq!(results(&mut router, 101).len(), 1);
    }

    #[test]
    fn waiting_artist_requests_are_capped_and_the_oldest_answer_is_dropped() {
        let (mut router, _) = router();
        for n in 0..=APPLE_ARTIST_REQUESTS as u32 {
            ask_artist(&mut router, 100 + n, "5765");
        }
        assert_eq!(router.apple.artist_requests.len(), APPLE_ARTIST_REQUESTS);
        let page = |router: &mut Router, request: u32| {
            router.apple_event(AppleEvent::ArtistPage {
                request,
                artist: cid("5765"),
                name: PlainText::sanitize("Band"),
                songs: Vec::new(),
                albums: Vec::new(),
            })
        };
        assert!(
            page(&mut router, 100).is_empty(),
            "the oldest was forgotten"
        );
        assert_eq!(page(&mut router, 101).len(), 1);
        assert_eq!(
            router.apple.artist_requests.len(),
            APPLE_ARTIST_REQUESTS - 1
        );
    }

    /// The status in a reply, when there is exactly one.
    fn status_in(out: &[Outbound]) -> Option<(AppleState, Option<AppleReason>, Option<u32>)> {
        let mut statuses = out.iter().filter_map(|message| match message {
            Outbound::AppleStatus {
                state,
                reason,
                click,
            } => Some((*state, *reason, *click)),
            _ => None,
        });
        let status = statuses.next();
        assert!(statuses.next().is_none(), "one status: {out:?}");
        status
    }

    /// The page waits for a status after Retry and Sign out before it turns those buttons on again, so each gets the
    /// card's status at once, also when nothing changed. The worker's status that follows replaces it.
    #[test]
    fn retry_and_sign_out_always_get_a_fresh_apple_status() {
        for (state, reason) in [
            (AppleState::Connected, None),
            (AppleState::Connected, Some(AppleReason::TokenExpiring)),
            (AppleState::SignedOut, None),
            (AppleState::Unavailable, Some(AppleReason::HelperFailing)),
        ] {
            for sign_out in [false, true] {
                let message = if sign_out {
                    Inbound::AppleSignOut
                } else {
                    Inbound::AppleRetry
                };
                let (mut router, _) = router();
                let status = router.apple_event(AppleEvent::Status { state, reason });
                let (_, _, click) = status_in(&status).expect("a status");
                router.take_apple_requests();
                let out = router.relay(message);
                assert_eq!(
                    status_in(&out),
                    Some((state, reason, click)),
                    "sign out {sign_out} in {state:?}"
                );
                let expected = if sign_out {
                    AppleRequest::SignOut
                } else {
                    AppleRequest::Retry
                };
                assert_eq!(router.take_apple_requests().first(), Some(&expected));
                // The Sign in value it carries still works.
                if let Some(click) = click {
                    assert!(router.relay(Inbound::AppleSignIn { click }).is_empty());
                }
            }
        }
    }

    #[test]
    fn settings_requests_also_get_the_apple_status() {
        let (mut router, _) = router();
        let reply = router.relay(Inbound::RequestSettings);
        assert!(matches!(
            reply.as_slice(),
            [
                Outbound::Settings(_),
                Outbound::AppleStatus {
                    state: AppleState::Connected,
                    ..
                }
            ]
        ));
        let mut plain = Router::with_local(Box::new(Recorder::default()), library());
        assert!(matches!(
            plain.relay(Inbound::RequestSettings).as_slice(),
            [Outbound::Settings(_)]
        ));
    }

    fn evidence(storefront: &str, fingerprint: &str) -> Option<AccountEvidence> {
        Some(AccountEvidence {
            storefront: banana_core::ids::StorefrontId::new(storefront).unwrap(),
            library_fingerprint: Some(fingerprint.into()),
        })
    }

    #[test]
    fn the_first_sign_in_keeps_the_queue_and_a_different_account_wipes_it() {
        let (mut router, _) = router();
        found(&mut router, &[apple("1", "One")]);
        play_now(&mut router, apple("1", "One"));
        router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
            "us", "aa",
        ))));
        assert!(router.take_wiped().is_empty());
        assert!(open(&router).0.is_some());
        // The same account again: nothing changes.
        router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
            "us", "aa",
        ))));
        assert!(router.take_wiped().is_empty());
        assert!(open(&router).0.is_some());
        // Another account: wiped, and the remembered Apple tracks are gone.
        router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
            "us", "bb",
        ))));
        assert_eq!(router.take_wiped(), [WipeReason::AccountChanged]);
        assert!(open(&router).0.is_none());
        assert!(refused(
            &play_now(&mut router, apple("1", "One")),
            IpcError::NotAllowed
        ));
        // Evidence that cannot be read fails closed.
        router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(None)));
        assert_eq!(router.take_wiped(), [WipeReason::AccountUnmatched]);
        // Local music keeps working after a wipe.
        command(
            &mut router,
            Command::PlayNow {
                track: local(2),
                origin: Origin::Pick,
            },
        );
        assert_eq!(title(&open(&router).0.unwrap()), "Local 2");
    }

    #[test]
    fn signing_out_wipes_and_reopens_and_an_expiry_suspends() {
        let (mut router, _) = router();
        found(&mut router, &[apple("1", "One")]);
        play_now(&mut router, apple("1", "One"));
        // Signed out before any sign-in is the helper's starting state: nothing to wipe.
        router.apple_event(AppleEvent::Account(AppleAccount::SignedOut));
        assert!(router.take_wiped().is_empty());
        router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
            "us", "aa",
        ))));
        router.apple_event(AppleEvent::Account(AppleAccount::Expired));
        assert!(matches!(router.snapshot(), QueueSnapshot::Locked { .. }));
        router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
            "us", "aa",
        ))));
        assert!(
            open(&router).0.is_some(),
            "the same account resumes the queue"
        );
        router.apple_event(AppleEvent::Account(AppleAccount::SignedOut));
        assert_eq!(router.take_wiped(), [WipeReason::SignOut]);
        assert!(open(&router).0.is_none());
        // From Banana: the helper is told, then the same wipe.
        router.apple_event(AppleEvent::Account(AppleAccount::SignedIn(evidence(
            "us", "aa",
        ))));
        found(&mut router, &[apple("1", "One")]);
        play_now(&mut router, apple("1", "One"));
        router.take_apple_requests();
        router.relay(Inbound::AppleSignOut);
        let requests = router.take_apple_requests();
        assert_eq!(requests.first(), Some(&AppleRequest::SignOut));
        assert_eq!(router.take_wiped(), [WipeReason::SignOut]);
        assert!(open(&router).0.is_none());
        assert!(refused(
            &play_now(&mut router, apple("1", "One")),
            IpcError::NotAllowed
        ));
    }

    #[test]
    fn an_apple_item_right_after_a_playing_soundcloud_item_is_checked_before_it_plays() {
        let (mut router, _) = router();
        router.enable_soundcloud();
        found(&mut router, &[apple("1", "One")]);
        router.apply(Input::Command(Command::QueueSoundCloud {
            track: TrackMeta {
                identity: TrackIdentity::SoundCloud(
                    Permalink::parse("https://soundcloud.com/a/b").unwrap(),
                ),
                library_id: None,
                title: PlainText::sanitize("Widget track"),
                artist: PlainText::sanitize("Uploader"),
                album: None,
                duration_ms: None,
            },
            thumbnail_url: None,
        }));
        command(&mut router, Command::TogglePlay);
        apple_players(&mut router);
        command(
            &mut router,
            Command::PlayNext {
                track: apple("1", "One"),
            },
        );
        // The SoundCloud item stays current and owns transport; the Apple engine sees the Apple item coming up.
        let window = apple_window(&mut router);
        assert!(window.current.is_none(), "{window:?}");
        let upcoming = window.next[0].clone().expect("the Apple item is next");
        assert_eq!(upcoming.track.title.as_str(), "One");
        // Its catalog answer counts.
        router.apple_event(AppleEvent::Report(PlayerReport::Accepted {
            rev: window.rev,
            entry: upcoming.entry,
        }));
        let (_, _, picks) = open(&router);
        let view = picks
            .iter()
            .find(|view| view.entry.id == upcoming.entry)
            .expect("queued");
        assert_eq!(view.availability, Availability::Confirmed);
        router.take_soundcloud_commands();
        command(&mut router, Command::TogglePlay);
        assert_eq!(router.take_soundcloud_commands(), [PlayerCommand::Pause]);
        assert!(apple_players(&mut router).is_empty());
    }

    #[test]
    fn a_mixed_queue_routes_soundcloud_apple_and_local_to_their_own_engines() {
        let (mut router, engine) = router();
        router.enable_soundcloud();
        found(&mut router, &[apple("1", "One")]);
        // What a resolved link queues (the SoundCloud tests cover the lookup itself).
        router.apply(Input::Command(Command::QueueSoundCloud {
            track: TrackMeta {
                identity: TrackIdentity::SoundCloud(
                    Permalink::parse("https://soundcloud.com/a/b").unwrap(),
                ),
                library_id: None,
                title: PlainText::sanitize("Widget track"),
                artist: PlainText::sanitize("Uploader"),
                album: None,
                duration_ms: None,
            },
            thumbnail_url: None,
        }));
        command(&mut router, Command::TogglePlay);
        // Then an Apple item and a local item behind it.
        command(&mut router, Command::PlayNext { track: local(1) });
        command(
            &mut router,
            Command::PlayNext {
                track: apple("1", "One"),
            },
        );
        // The SoundCloud item plays: the Apple engine and the base engine hold nothing current.
        let (current, _, picks) = open(&router);
        let sc = current.unwrap();
        assert!(matches!(
            sc.entry.track.identity,
            TrackIdentity::SoundCloud(_)
        ));
        assert_eq!(picks.len(), 2);
        assert!(
            router
                .take_soundcloud_commands()
                .iter()
                .any(|c| matches!(c, PlayerCommand::LoadWindow(_)))
        );
        assert!(apple_players(&mut router).iter().all(|c| match c {
            PlayerCommand::LoadWindow(window) => window.current.is_none(),
            _ => true,
        }));
        assert!(
            engine.take().iter().all(|c| match c {
                PlayerCommand::LoadWindow(window) => window.current.is_none(),
                _ => true,
            }),
            "the base engine holds nothing current"
        );
        command(&mut router, Command::TogglePlay);
        assert_eq!(router.take_soundcloud_commands(), [PlayerCommand::Pause]);
        assert!(
            apple_players(&mut router).is_empty(),
            "transport goes to the owner of current only"
        );
        assert!(engine.take().is_empty());

        // The widget ends: the Apple item is next and goes to the Apple engine, the base engine gets an empty window.
        router.report_soundcloud(PlayerReport::Ended { entry: sc.entry.id });
        router.tick(1_000);
        let (current, _, _) = open(&router);
        assert_eq!(title(current.as_ref().unwrap()), "One");
        assert_eq!(
            router.take_soundcloud_commands(),
            [PlayerCommand::ResetSession]
        );
        let window = apple_window(&mut router);
        assert_eq!(window.current.unwrap().track.title.as_str(), "One");
        assert!(engine.take().iter().all(|c| match c {
            PlayerCommand::LoadWindow(window) => window.current.is_none(),
            _ => true,
        }));
    }
}
