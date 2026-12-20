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
use super::queue_art::{QueueArt, QueueArtRow};
use banana_core::account::{AccountEvidence, AccountMatch};
use banana_core::ids::{CatalogId, EntryId, TrackIdentity};
use banana_core::player::{PlayerCommand, PlayerReport, PlayerWindow, WindowSlot};
use banana_core::session::{AccountEvent, Input, QueueSnapshot};
use banana_core::track::{PlainText, TrackMeta};
use banana_ipc::{
    AppleAlbum, AppleArtistCredit, AppleArtistFailure, AppleBrowseArtKey, AppleBrowseEnabled,
    AppleBrowseFailure, AppleBrowseItem, AppleBrowseRequest, AppleBrowseView, AppleMixFailure,
    AppleReason, AppleRowAvailability, AppleSearchFailure, AppleSimilarArtist, AppleSongYear,
    AppleState, AppleTrackArtist, ArtistArtKind, CollectionScope, IpcError,
    MAX_APPLE_ARTIST_ALBUMS, MAX_APPLE_ARTIST_SIMILAR, MAX_APPLE_ARTIST_SONGS,
    MAX_APPLE_MIX_TRACKS, MAX_APPLE_RESULTS, MAX_FRAME_BYTES, MAX_QUERY_BYTES, Outbound,
    ResourceKind, ResourceNamespace, ResourceProvider, ResourceRef,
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

/// Similar-artists mix requests that may wait for an answer at once. The oldest is forgotten first.
pub const APPLE_MIX_REQUESTS: usize = 4;

/// Searches that may wait for an answer at once. The oldest is forgotten first, and its answer is then dropped.
pub const APPLE_SEARCH_REQUESTS: usize = 16;

/// How many of the latest artist pages may still receive pictures. The page keeps the same number of artists.
pub const ARTIST_ART_PAGES: usize = 8;

/// Songs per `appleTrackArtists` message. Six credits with long names per song keep ten songs well inside one frame.
pub const TRACK_ARTISTS_PER_MESSAGE: usize = 10;

/// A song's credits as the page may see them: each id once, at most [`banana_ipc::MAX_APPLE_SONG_ARTISTS`], and a name only
/// when it is not empty and within [`banana_ipc::MAX_APPLE_CREDIT_NAME_BYTES`].
fn bounded_credits(credits: Vec<AppleArtistCredit>) -> Vec<AppleArtistCredit> {
    let mut out: Vec<AppleArtistCredit> = Vec::new();
    for credit in credits {
        if out.len() == banana_ipc::MAX_APPLE_SONG_ARTISTS {
            break;
        }
        if out.iter().any(|known| known.id == credit.id) {
            continue;
        }
        let name = credit.name.filter(|n| {
            !n.as_str().is_empty() && n.as_str().len() <= banana_ipc::MAX_APPLE_CREDIT_NAME_BYTES
        });
        out.push(AppleArtistCredit {
            id: credit.id,
            name,
        });
    }
    out
}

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
    ArtistPlay {
        request: u32,
        artist: CatalogId,
    },
    CancelArtistPlay,
    /// Build a Banana Similar artists mix around one artist for the `appleMix` message with this id.
    Mix {
        request: u32,
        artist: CatalogId,
    },
    /// One read-only Apple Music Home or Library page. `id` is the inbound message id the answer carries.
    Browse {
        id: u32,
        request: AppleBrowseRequest,
    },
    /// The high-resolution form of the cover the page shows at `path`, a local art route path. `request` is the id of the
    /// page's `appleHiResArt` message. The worker derives the source from the cover it downloaded, never from the page.
    HiResArt {
        request: u32,
        path: String,
    },
    /// The Apple songs of the queue, the playing one first. Replaces the list before it. The answers carry `account`.
    QueueArt {
        account: u32,
        rows: Vec<QueueArtRow>,
    },
    /// Covers the page now shows, or no longer shows.
    ArtDemand(banana_ipc::AppleArtDemand),
    /// A cover the page could not show.
    ArtMiss(banana_ipc::AppleArtMiss),
}

/// High-resolution cover requests that may wait for an answer at once. The oldest is forgotten first, and its answer is
/// then dropped.
pub const APPLE_HIRES_REQUESTS: usize = 8;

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
    /// The page of one artist, the answer to an `Artist` request. Its songs also fill the allowlist, and the artist and the
    /// similar artists it names join the artists the page may open.
    ArtistPage {
        request: u32,
        artist: CatalogId,
        name: PlainText,
        songs: Vec<TrackMeta>,
        albums: Vec<AppleAlbum>,
        latest: Option<Box<AppleAlbum>>,
        similar: Vec<AppleSimilarArtist>,
        years: Vec<AppleSongYear>,
        play_excluded: Vec<CatalogId>,
    },
    ArtistFailed {
        request: u32,
        failure: AppleArtistFailure,
    },
    /// Another batch of an artist catalog, or the end of the read.
    ArtistPlay {
        request: u32,
        tracks: Vec<TrackMeta>,
        done: bool,
    },
    /// Top songs interleaved across the seed artist and similar artists.
    MixReady {
        request: u32,
        tracks: Vec<TrackMeta>,
    },
    MixFailed {
        request: u32,
        failure: AppleMixFailure,
    },
    /// The high-resolution cover for a page request: the path the page showed and the large image's path.
    HiResArt {
        request: u32,
        path: String,
        hires_path: String,
    },
    /// No high-resolution cover for this request: none can be derived, the download failed, or a newer request took its
    /// place. The page keeps the cover it shows.
    HiResArtFailed {
        request: u32,
    },
    /// The covers of the queue entries of the last `QueueArt` request.
    QueueArt {
        account: u32,
        items: Vec<banana_ipc::QueueArtBinding>,
    },
    /// The covers of the items of one page, sent after it. The router passes on only those of a page it still holds and of
    /// items that page named. `scope` is the worker's page record of a browse page.
    PageArt {
        account: u32,
        scope: Option<u64>,
        page: banana_ipc::ArtPage,
        items: Vec<banana_ipc::PageArtBinding>,
    },
    /// Covers somebody needs whose state changed.
    ArtState {
        account: u32,
        records: Vec<banana_ipc::ArtRecord>,
    },
    /// The credited artists of some songs, as `(song, artists)` in Apple's order. Only songs the router knows are passed
    /// on, and every artist passed on may be opened.
    TrackArtists(Vec<(CatalogId, Vec<AppleArtistCredit>)>),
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
    /// The worker's account generation for browse reads and which collections may be read.
    BrowseState {
        generation: u64,
        enabled: AppleBrowseEnabled,
    },
    /// A bounded browse page. `scope` names the worker-cached page record so its allowlist entries can be retired when
    /// the worker evicts or replaces that record; `collection` is the provider-qualified collection key and revision.
    BrowsePage {
        id: u32,
        generation: u64,
        scope: u64,
        collection: CollectionScope,
        request: AppleBrowseRequest,
        items: Vec<AppleBrowseItem>,
        next_cursor: Option<String>,
        total: Option<u32>,
    },
    /// The worker retired every cached row and detail reference of one page scope (eviction, refresh or invalidation).
    BrowseScopeRetired {
        generation: u64,
        scope: u64,
    },
    /// A real song count for one playlist card of a live browse page scope.
    BrowseMeta {
        generation: u64,
        scope: u64,
        collection: CollectionScope,
        resource_id: String,
        track_count: u32,
    },
    BrowseFailed {
        id: u32,
        generation: u64,
        view: AppleBrowseView,
        detail: Option<ResourceRef>,
        code: AppleBrowseFailure,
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
    pub(super) requests: Vec<AppleRequest>,
    /// The queue's covers: what the worker and the page were told.
    pub(super) queue_art: QueueArt,
    /// Tracks this route trusts, from search, lookup or a browse page. `scope` is `Some` only for rows that entered
    /// through a browse page and names that worker page record.
    allowed: HashMap<TrackIdentity, AllowedTrack>,
    allowed_order: VecDeque<TrackIdentity>,
    /// The latest searches and the catalog ids of their results, oldest search first. A cover is accepted only for a search
    /// and a track in here.
    pub(super) search_art: VecDeque<(u32, HashSet<String>)>,
    /// The artists the page may open, and the order to forget them in.
    artists: HashSet<CatalogId>,
    artist_order: VecDeque<CatalogId>,
    /// Searches the page made that no answer has settled yet, oldest first. Results or a failure are accepted only for a search
    /// in here, once, so a search an earlier account started cannot name songs or artists to the next one.
    search_requests: VecDeque<u32>,
    /// Artist requests the page made that no answer has settled yet, as (request id, artist asked for), oldest first. An
    /// artist page or failure is accepted only for a request in here, once, and only for the artist that was asked for.
    artist_requests: VecDeque<(u32, CatalogId)>,
    artist_play: Option<u32>,
    /// Similar-artists mix requests waiting for an answer, as (request id, seed song, credited artist), oldest first.
    mix_requests: VecDeque<(u32, CatalogId, CatalogId)>,
    /// High-resolution cover requests the page made that no answer has settled yet, as (request id, path shown), oldest
    /// first. An answer is passed on only for a request in here, once, and only for the path that was asked for.
    hires_requests: VecDeque<(u32, String)>,
    /// The latest artist pages and the pictures each can have: the artist, its albums and its songs by kind and catalog id.
    /// A picture is accepted only for a page and an item in here.
    pub(super) artist_art: VecDeque<(u32, HashSet<(ArtistArtKind, String)>)>,
    /// The worker's browse account generation and enabled collections.
    browse_generation: u64,
    browse_enabled: AppleBrowseEnabled,
    /// Live browse art bindings by page scope: the exact generation, collection scope and art key to resource id map
    /// the accepted page carried. Entries go with their scope, refresh, eviction or account generation change.
    pub(super) browse_art: HashMap<u64, BrowseArtScope>,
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
    /// A smaller frame cap for an artist page, so a test can reach the page that cannot be made to fit.
    #[cfg(test)]
    page_cap: Option<usize>,
}

/// The size of one encoded message of the page's wire, in bytes: what `banana_ipc::encode` checks against the frame cap.
fn encoded_len(message: &Outbound) -> usize {
    serde_json::to_vec(message).map_or(usize::MAX, |body| body.len())
}

/// Cuts one step off an `AppleArtistPage`, the least important part first: the song years, then the similar artists one at a
/// time, the latest release, the albums one at a time and last the songs one at a time. `false` when nothing is left to cut.
fn trim_artist_page(page: &mut Outbound) -> bool {
    let Outbound::AppleArtistPage {
        songs,
        albums,
        latest,
        similar,
        years,
        ..
    } = page
    else {
        return false;
    };
    if !years.is_empty() {
        years.clear();
        return true;
    }
    similar.pop().is_some()
        || latest.take().is_some()
        || albums.pop().is_some()
        || songs.pop().is_some()
}

/// Makes an `AppleArtistPage` fit `cap` encoded bytes, escaping included, by [`trim_artist_page`]. `None` when it does not
/// fit even with nothing left to cut.
fn fit_artist_page(mut page: Outbound, cap: usize) -> Option<Outbound> {
    while encoded_len(&page) > cap {
        if !trim_artist_page(&mut page) {
            return None;
        }
    }
    Some(page)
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

/// One live browse page scope's art bindings: a page's art key names one row occurrence key or card reference id.
#[derive(Clone, Debug)]
pub(super) struct BrowseArtScope {
    pub(super) generation: u64,
    pub(super) collection: CollectionScope,
    pub(super) keys: HashMap<AppleBrowseArtKey, String>,
    /// Library playlist card reference ids of this page, the only ids a track count metadata event may name.
    playlists: HashSet<String>,
}

/// One allowlisted Apple track and every live origin that still exposes it.
#[derive(Clone, Debug)]
struct AllowedTrack {
    track: TrackMeta,
    /// `true` when search or lookup admitted this identity. Such admissions survive browse page retirement and are
    /// cleared only with the whole account.
    trusted: bool,
    /// Every live browse page scope that has exposed this identity. The entry stays playable while any of them is
    /// live, even if the most recent one is retired or evicted.
    browse_scopes: HashSet<u64>,
}

/// A Catalog identity is the only kind the Apple route plays. `LibraryUpload` stays refused until it is proven to play.
pub(super) fn is_apple(slot: &WindowSlot) -> bool {
    matches!(slot.track.identity, TrackIdentity::Catalog(_))
}

/// An art route path: `/art/` then 32 lowercase hex digits and `.jpg` or `.png`, nothing else.
pub(super) fn is_art_path(path: &str) -> bool {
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
                let artist_play = if state != AppleState::Connected {
                    self.apple.artist_play
                } else {
                    None
                };
                if artist_play.is_some() {
                    self.cancel_artist_play();
                }
                self.apple.state = Some((state, reason));
                // Every helper status ends a sign-in attempt and starts the refresh count again.
                self.apple.signing_in = false;
                self.apple.click_refreshes = 0;
                // A new value every time the button may render; an older one is no longer accepted.
                self.apple.click = (state == AppleState::SignedOut).then(one_shot);
                self.apple_status()
                    .into_iter()
                    .chain(artist_play.map(|request| Outbound::AppleArtistPlay {
                        request,
                        tracks: Vec::new(),
                        done: true,
                    }))
                    .collect()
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
            AppleEvent::ArtistPage {
                request,
                artist,
                name,
                songs,
                albums,
                latest,
                similar,
                years,
                play_excluded,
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
                // Similar artists: never the artist itself or one twice, and only as many as one message may carry. Each joins
                // the artists the page may open, so a circle on the page can open it.
                let mut similar_seen = HashSet::new();
                let similar: Vec<AppleSimilarArtist> = similar
                    .into_iter()
                    .filter(|other| {
                        other.id != artist && similar_seen.insert(other.id.as_str().to_owned())
                    })
                    .take(MAX_APPLE_ARTIST_SIMILAR)
                    .collect();
                // A year only goes with a song the page gets, once.
                let mut year_seen = HashSet::new();
                let years: Vec<AppleSongYear> = years
                    .into_iter()
                    .filter(|entry| {
                        songs.iter().any(|track| {
                            matches!(&track.identity, TrackIdentity::Catalog(id) if *id == entry.id)
                        }) && year_seen.insert(entry.id.as_str().to_owned())
                    })
                    .collect();
                // The whole encoded page must fit one frame. What does not is cut, the optional parts first, and what is cut
                // is never allowed, so the page and the allowlist say the same. A page that cannot be made to fit ends the
                // request with a failure that names it, never silently.
                let cap = self.apple_page_cap();
                let Some(Outbound::AppleArtistPage {
                    songs,
                    albums,
                    latest,
                    similar,
                    years,
                    play_excluded,
                    ..
                }) = fit_artist_page(
                    Outbound::AppleArtistPage {
                        request,
                        artist: artist.clone(),
                        name: name.clone(),
                        songs,
                        albums,
                        latest: latest.map(|album| *album),
                        similar,
                        years,
                        play_excluded,
                    },
                    cap,
                )
                else {
                    return vec![Outbound::AppleArtistFailed {
                        request,
                        code: AppleArtistFailure::AppleUnavailable,
                    }];
                };
                self.allow_apple_tracks(songs.iter().cloned());
                self.allow_apple_artist(artist.clone());
                for other in &similar {
                    self.allow_apple_artist(other.id.clone());
                }
                let mut pictures = HashSet::new();
                pictures.insert((ArtistArtKind::Artist, artist.as_str().to_owned()));
                pictures.insert((ArtistArtKind::Banner, artist.as_str().to_owned()));
                pictures.insert((ArtistArtKind::Logo, artist.as_str().to_owned()));
                pictures.extend(
                    albums
                        .iter()
                        .chain(latest.iter())
                        .map(|a| (ArtistArtKind::Album, a.id.as_str().to_owned())),
                );
                pictures.extend(
                    similar
                        .iter()
                        .map(|a| (ArtistArtKind::Similar, a.id.as_str().to_owned())),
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
                    latest,
                    similar,
                    years,
                    play_excluded,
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
            AppleEvent::ArtistPlay {
                request,
                tracks,
                done,
            } => {
                if self.apple.artist_play != Some(request) {
                    return Vec::new();
                }
                if done {
                    self.apple.artist_play = None;
                }
                self.allow_apple_tracks(tracks.iter().cloned());
                vec![Outbound::AppleArtistPlay {
                    request,
                    tracks,
                    done,
                }]
            }
            AppleEvent::MixReady { request, tracks } => {
                let Some((seed, _)) = self.take_mix_request(request) else {
                    return Vec::new();
                };
                // Songs already current or upcoming are dropped so a mix adds something new; the seed song stays first.
                let queued: HashSet<TrackIdentity> = match self.session.snapshot() {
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
                        .map(|view| view.entry.track.identity)
                        .filter(|identity| matches!(identity, TrackIdentity::Catalog(_)))
                        .collect(),
                    QueueSnapshot::Locked { .. } => HashSet::new(),
                };
                let mut seen = HashSet::new();
                let mut mix = Vec::new();
                if let Some(track) = self
                    .apple
                    .allowed
                    .get(&TrackIdentity::Catalog(seed))
                    .map(|entry| entry.track.clone())
                {
                    seen.insert(track.identity.clone());
                    mix.push(track);
                }
                for track in tracks {
                    if !matches!(track.identity, TrackIdentity::Catalog(_)) {
                        continue;
                    }
                    if queued.contains(&track.identity) || !seen.insert(track.identity.clone()) {
                        continue;
                    }
                    mix.push(track);
                    if mix.len() >= MAX_APPLE_MIX_TRACKS {
                        break;
                    }
                }
                if mix.is_empty() {
                    return vec![Outbound::AppleMixFailed {
                        request,
                        code: AppleMixFailure::Empty,
                    }];
                }
                self.allow_apple_tracks(mix.iter().cloned());
                vec![Outbound::AppleMix {
                    request,
                    tracks: mix,
                }]
            }
            AppleEvent::MixFailed { request, failure } => {
                if self.take_mix_request(request).is_none() {
                    return Vec::new();
                }
                vec![Outbound::AppleMixFailed {
                    request,
                    code: failure,
                }]
            }
            AppleEvent::HiResArt {
                request,
                path,
                hires_path,
            } => {
                let Some(at) = self
                    .apple
                    .hires_requests
                    .iter()
                    .position(|(id, asked)| *id == request && *asked == path)
                else {
                    return Vec::new();
                };
                self.apple.hires_requests.remove(at);
                if !is_art_path(&hires_path) {
                    return Vec::new();
                }
                vec![Outbound::AppleHiResArt {
                    request,
                    art_url: path,
                    hires_url: hires_path,
                }]
            }
            AppleEvent::QueueArt { account, items } => self.queue_art_bindings(account, items),
            AppleEvent::PageArt {
                account,
                scope,
                page,
                items,
            } => self.page_art(account, scope, &page, items),
            AppleEvent::ArtState { account, records } => self.art_state(account, records),
            AppleEvent::HiResArtFailed { request } => {
                self.apple.hires_requests.retain(|(id, _)| *id != request);
                Vec::new()
            }
            AppleEvent::TrackArtists(pairs) => {
                let mut tracks = Vec::new();
                for (song, credits) in pairs {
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
                    let artists = bounded_credits(credits);
                    let Some(first) = artists.first().map(|a| a.id.clone()) else {
                        continue;
                    };
                    // Every credited artist may be opened from the page, not only the first.
                    for credit in &artists {
                        self.allow_apple_artist(credit.id.clone());
                    }
                    tracks.push(AppleTrackArtist {
                        id: song,
                        artist: first,
                        artists,
                    });
                }
                // A few songs per message, so the largest credit lists still fit one transport frame.
                tracks
                    .chunks(TRACK_ARTISTS_PER_MESSAGE)
                    .map(|chunk| Outbound::AppleTrackArtists {
                        tracks: chunk.to_vec(),
                    })
                    .collect()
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
            AppleEvent::BrowseState {
                generation,
                enabled,
            } => {
                if generation != self.apple.browse_generation {
                    // A new account generation: nothing a browse page gave the allowlist may be played any more.
                    self.retire_all_browse();
                    self.apple.browse_generation = generation;
                }
                self.apple.browse_enabled = enabled;
                vec![Outbound::AppleBrowseState {
                    provider: ResourceProvider::AppleMusic,
                    generation,
                    enabled,
                }]
            }
            AppleEvent::BrowsePage {
                id,
                generation,
                scope,
                collection,
                request,
                items,
                next_cursor,
                total,
            } => {
                if generation != self.apple.browse_generation
                    || !self.apple.browse_enabled.is_enabled(request.view)
                {
                    return Vec::new();
                }
                let items = bounded_browse_items(request.view, items);
                let Some((items, next_cursor)) = fit_browse_page(
                    id,
                    generation,
                    &request,
                    &collection,
                    items,
                    next_cursor,
                    total,
                ) else {
                    return vec![Outbound::AppleBrowseFailed {
                        id,
                        provider: ResourceProvider::AppleMusic,
                        generation,
                        view: request.view,
                        detail: request.detail,
                        code: AppleBrowseFailure::Malformed,
                    }];
                };
                self.remember_browse_art(scope, generation, &collection, &items);
                let tracks = playable_browse_tracks(&items);
                self.allow_apple_browse_tracks(scope, tracks);
                vec![Outbound::AppleBrowsePage {
                    id,
                    provider: ResourceProvider::AppleMusic,
                    generation,
                    view: request.view,
                    detail: request.detail,
                    collection,
                    items,
                    next_cursor,
                    total,
                }]
            }
            AppleEvent::BrowseScopeRetired { generation, scope } => {
                if generation == self.apple.browse_generation {
                    self.retire_browse_scope(scope);
                }
                Vec::new()
            }
            AppleEvent::BrowseMeta {
                generation,
                scope,
                collection,
                resource_id,
                track_count,
            } => {
                if generation != self.apple.browse_generation
                    || collection.provider != ResourceProvider::AppleMusic
                    || track_count > 1_000_000
                {
                    return Vec::new();
                }
                let live = self.apple.browse_art.get(&scope).is_some_and(|binding| {
                    binding.generation == generation
                        && binding.collection == collection
                        && binding.playlists.contains(&resource_id)
                });
                if !live {
                    return Vec::new();
                }
                vec![Outbound::AppleBrowseMeta {
                    provider: ResourceProvider::AppleMusic,
                    generation,
                    collection,
                    resource_id,
                    track_count,
                }]
            }
            AppleEvent::BrowseFailed {
                id,
                generation,
                view,
                detail,
                code,
            } => vec![Outbound::AppleBrowseFailed {
                id,
                provider: ResourceProvider::AppleMusic,
                generation,
                view,
                detail,
                code,
            }],
        }
    }

    /// Records the art keys of one accepted page, nested shelf items included: each key binds to that row's occurrence
    /// key or that card's opaque reference id for the lifetime of this page scope.
    fn remember_browse_art(
        &mut self,
        scope: u64,
        generation: u64,
        collection: &CollectionScope,
        items: &[AppleBrowseItem],
    ) {
        fn collect(
            items: &[AppleBrowseItem],
            keys: &mut HashMap<AppleBrowseArtKey, String>,
            playlists: &mut HashSet<String>,
        ) {
            for item in items {
                match item {
                    AppleBrowseItem::Song(row) => {
                        if let Some(key) = &row.art_key {
                            keys.entry(key.clone())
                                .or_insert_with(|| row.occurrence_key.clone());
                        }
                    }
                    AppleBrowseItem::Card(card) => {
                        if let Some(key) = &card.art_key {
                            keys.entry(key.clone())
                                .or_insert_with(|| card.reference.id.clone());
                        }
                        if card.reference.namespace == ResourceNamespace::Library
                            && card.reference.kind == ResourceKind::Playlist
                        {
                            playlists.insert(card.reference.id.clone());
                        }
                    }
                    AppleBrowseItem::Shelf(shelf) => collect(&shelf.items, keys, playlists),
                }
            }
        }
        if collection.provider != ResourceProvider::AppleMusic {
            self.apple.browse_art.remove(&scope);
            return;
        }
        let mut keys = HashMap::new();
        let mut playlists = HashSet::new();
        collect(items, &mut keys, &mut playlists);
        self.apple.browse_art.insert(
            scope,
            BrowseArtScope {
                generation,
                collection: collection.clone(),
                keys,
                playlists,
            },
        );
    }

    /// Removes one worker page record from the allowlist and drops its art bindings. A track stays while another live
    /// browse scope or a search or lookup admission still covers it.
    fn retire_browse_scope(&mut self, scope: u64) {
        self.apple.browse_art.remove(&scope);
        let Apple {
            allowed,
            allowed_order,
            ..
        } = &mut self.apple;
        allowed.retain(|_, entry| {
            entry.browse_scopes.remove(&scope);
            entry.trusted || !entry.browse_scopes.is_empty()
        });
        allowed_order.retain(|identity| allowed.contains_key(identity));
    }

    /// Removes every browse page origin (any generation) and its art bindings. Tracks admitted by search or lookup stay
    /// allowlisted.
    fn retire_all_browse(&mut self) {
        self.apple.browse_art.clear();
        let Apple {
            allowed,
            allowed_order,
            ..
        } = &mut self.apple;
        allowed.retain(|_, entry| {
            entry.browse_scopes.clear();
            entry.trusted
        });
        allowed_order.retain(|identity| allowed.contains_key(identity));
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
            match apple.allowed.get_mut(&identity) {
                Some(existing) => {
                    // Search or lookup is a trusted admission and is never revoked by browse page retirement.
                    existing.track = track;
                    existing.trusted = true;
                }
                None => {
                    apple.allowed.insert(
                        identity.clone(),
                        AllowedTrack {
                            track,
                            trusted: true,
                            browse_scopes: HashSet::new(),
                        },
                    );
                    apple.allowed_order.push_back(identity);
                }
            }
            while apple.allowed_order.len() > APPLE_ALLOWLIST_CAP {
                if let Some(oldest) = apple.allowed_order.pop_front() {
                    apple.allowed.remove(&oldest);
                }
            }
        }
    }

    /// Adds the playable catalog rows of one browse page to the allowlist, recording this page scope as one of the
    /// track's live origins without replacing the page scopes that already cover it.
    fn allow_apple_browse_tracks(
        &mut self,
        scope: u64,
        tracks: impl IntoIterator<Item = TrackMeta>,
    ) {
        let apple = &mut self.apple;
        for track in tracks.into_iter().take(MAX_APPLE_RESULTS) {
            if !matches!(track.identity, TrackIdentity::Catalog(_)) {
                continue;
            }
            let identity = track.identity.clone();
            match apple.allowed.get_mut(&identity) {
                Some(existing) => {
                    existing.browse_scopes.insert(scope);
                    if !existing.trusted {
                        existing.track = track;
                    }
                }
                None => {
                    apple.allowed.insert(
                        identity.clone(),
                        AllowedTrack {
                            track,
                            trusted: false,
                            browse_scopes: HashSet::from([scope]),
                        },
                    );
                    apple.allowed_order.push_back(identity);
                }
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

    /// The most encoded bytes an artist page may have: one frame.
    fn apple_page_cap(&self) -> usize {
        #[cfg(test)]
        if let Some(cap) = self.apple.page_cap {
            return cap;
        }
        MAX_FRAME_BYTES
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

    /// The seed song and credited artist of a live mix request; the request is over.
    fn take_mix_request(&mut self, request: u32) -> Option<(CatalogId, CatalogId)> {
        let at = self
            .apple
            .mix_requests
            .iter()
            .position(|(known, _, _)| *known == request)?;
        self.apple
            .mix_requests
            .remove(at)
            .map(|(_, seed, artist)| (seed, artist))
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
            .then(|| self.apple.allowed.get(identity).map(|entry| &entry.track))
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
                self.queue_art_due();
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
        let artist_play = self.apple.artist_play;
        self.cancel_artist_play();
        self.apple.allowed.clear();
        self.apple.allowed_order.clear();
        // Covers of an earlier account's searches are not sent on, and its artists can no longer be opened.
        self.apple.search_art.clear();
        self.apple.artists.clear();
        self.apple.artist_order.clear();
        self.apple.artist_art.clear();
        self.apple.browse_art.clear();
        // A large cover the old account asked for is never answered: the page keeps the cover it shows.
        self.apple.hires_requests.clear();
        self.apple.browse_enabled = AppleBrowseEnabled::NONE;
        let covers = self.forget_queue_art();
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
        let mixes =
            self.apple
                .mix_requests
                .drain(..)
                .map(|(request, _, _)| Outbound::AppleMixFailed {
                    request,
                    code: AppleMixFailure::AppleUnavailable,
                });
        covers
            .into_iter()
            .chain(searches)
            .chain(artists)
            .chain(mixes)
            .chain(artist_play.map(|request| Outbound::AppleArtistPlay {
                request,
                tracks: Vec::new(),
                done: true,
            }))
            .collect()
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

    pub(super) fn cancel_artist_play(&mut self) {
        if self.apple.artist_play.take().is_some() {
            self.apple.requests.push(AppleRequest::CancelArtistPlay);
        }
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
            Inbound::AppleArtistPlay { artist } => {
                self.cancel_artist_play();
                if self.apple.artists.contains(artist)
                    && matches!(self.apple.state, Some((AppleState::Connected, _)))
                {
                    self.apple.artist_play = Some(id);
                    self.apple.requests.push(AppleRequest::ArtistPlay {
                        request: id,
                        artist: artist.clone(),
                    });
                    Vec::new()
                } else {
                    vec![Outbound::AppleArtistPlay {
                        request: id,
                        tracks: Vec::new(),
                        done: true,
                    }]
                }
            }
            Inbound::AppleMix { seed, artist } => {
                // Seed song and credited artist must both be ids the host already gave the page.
                if !self.apple.artists.contains(artist)
                    || !self
                        .apple
                        .allowed
                        .contains_key(&TrackIdentity::Catalog(seed.clone()))
                {
                    return Some(vec![Outbound::AppleMixFailed {
                        request: id,
                        code: AppleMixFailure::NotListed,
                    }]);
                }
                if !matches!(self.apple.state, Some((AppleState::Connected, _))) {
                    return Some(vec![Outbound::AppleMixFailed {
                        request: id,
                        code: AppleMixFailure::AppleUnavailable,
                    }]);
                }
                self.apple
                    .mix_requests
                    .push_back((id, seed.clone(), artist.clone()));
                while self.apple.mix_requests.len() > APPLE_MIX_REQUESTS {
                    self.apple.mix_requests.pop_front();
                }
                self.apple.requests.push(AppleRequest::Mix {
                    request: id,
                    artist: artist.clone(),
                });
                Vec::new()
            }
            Inbound::AppleBrowse(request) => {
                if let Err(code) = request.validate() {
                    return Some(vec![Outbound::Error { code }]);
                }
                let generation = self.apple.browse_generation;
                let failure = |code| {
                    vec![Outbound::AppleBrowseFailed {
                        id,
                        provider: ResourceProvider::AppleMusic,
                        generation,
                        view: request.view,
                        detail: request.detail.clone(),
                        code,
                    }]
                };
                if !matches!(self.apple.state, Some((AppleState::Connected, _)))
                    || self.apple.browse_enabled == AppleBrowseEnabled::NONE
                {
                    return Some(failure(AppleBrowseFailure::NotConnected));
                }
                // This adapter owns Apple Music only; another provider's reference is refused as a cross-provider read.
                if request
                    .detail
                    .as_ref()
                    .is_some_and(|detail| detail.provider != ResourceProvider::AppleMusic)
                {
                    return Some(failure(AppleBrowseFailure::InvalidRequest));
                }
                if !self.apple.browse_enabled.is_enabled(request.view) {
                    let code = match request.view {
                        AppleBrowseView::Favorites => AppleBrowseFailure::FavoritesUnavailable,
                        _ => AppleBrowseFailure::Unavailable,
                    };
                    return Some(failure(code));
                }
                self.apple.requests.push(AppleRequest::Browse {
                    id,
                    request: request.clone(),
                });
                Vec::new()
            }
            Inbound::AppleHiResArt { art_url } => {
                // Nothing to answer while Apple Music is not connected: the page keeps the cover it shows.
                if !is_art_path(art_url)
                    || !matches!(self.apple.state, Some((AppleState::Connected, _)))
                {
                    return Some(Vec::new());
                }
                self.apple.hires_requests.push_back((id, art_url.clone()));
                while self.apple.hires_requests.len() > APPLE_HIRES_REQUESTS {
                    self.apple.hires_requests.pop_front();
                }
                self.apple.requests.push(AppleRequest::HiResArt {
                    request: id,
                    path: art_url.clone(),
                });
                Vec::new()
            }
            Inbound::AppleArtDemand(demand) => {
                self.art_demand(demand);
                Vec::new()
            }
            Inbound::AppleArtMiss(miss) => {
                self.art_miss(miss);
                Vec::new()
            }
            _ => return None,
        })
    }
}

/// Clips display text on a character boundary so it fits the byte bound.
fn clip_text(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_owned();
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

/// Keeps a typed art key only when it still matches the closed handle alphabet and length bound. The serde type already
/// enforces this; the explicit check makes the host strip any malformed key before it can reach a binding or the page.
fn valid_browse_art_key(key: Option<AppleBrowseArtKey>) -> Option<AppleBrowseArtKey> {
    key.filter(|key| AppleBrowseArtKey::new(key.as_str()).is_some())
}

/// The most rows a page handed to the page carries, nested shelf items included per shelf, with row and card text
/// clamped so the encoded message stays inside one transport frame.
///
/// A search page is a few typed shelves of up to [`MAX_APPLE_SEARCH_SHELF_ITEMS`] each; its catalog artist, album and
/// playlist cards keep Apple's catalog id (the page opens an artist by it and merges results by it), and album cards a
/// plausible year. Cards of every other view keep a catalog id only on catalog playlists and never a year.
///
/// [`MAX_APPLE_SEARCH_SHELF_ITEMS`]: banana_ipc::MAX_APPLE_SEARCH_SHELF_ITEMS
fn bounded_browse_items(
    view: AppleBrowseView,
    items: Vec<AppleBrowseItem>,
) -> Vec<AppleBrowseItem> {
    use banana_core::track::PlainText;
    use banana_ipc::{
        AppleRowAvailability, MAX_APPLE_BROWSE_ROWS, MAX_APPLE_CARD_TEXT_BYTES,
        MAX_APPLE_ROW_TEXT_BYTES, MAX_APPLE_SEARCH_SHELF_ITEMS, MAX_APPLE_SHELF_ITEMS,
    };
    let search = view == AppleBrowseView::Search;
    fn bound_item(search: bool, item: AppleBrowseItem) -> AppleBrowseItem {
        match item {
            AppleBrowseItem::Song(mut row) => {
                let clip = |text: &PlainText| {
                    PlainText::sanitize(&clip_text(text.as_str(), MAX_APPLE_ROW_TEXT_BYTES))
                };
                row.track.title = clip(&row.track.title);
                row.track.artist = clip(&row.track.artist);
                row.track.album = row.track.album.as_ref().map(clip);
                if matches!(row.track.identity, TrackIdentity::Catalog(_))
                    && matches!(
                        row.availability,
                        AppleRowAvailability::Unavailable | AppleRowAvailability::UploadOnly
                    )
                {
                    row.availability = AppleRowAvailability::Unavailable;
                }
                row.art_key = valid_browse_art_key(row.art_key);
                AppleBrowseItem::Song(row)
            }
            AppleBrowseItem::Card(mut card) => {
                card.title = clip_text(&card.title, MAX_APPLE_CARD_TEXT_BYTES);
                card.subtitle = card
                    .subtitle
                    .map(|text| clip_text(&text, MAX_APPLE_CARD_TEXT_BYTES));
                let catalog = card.reference.provider == ResourceProvider::AppleMusic
                    && card.reference.namespace == ResourceNamespace::Catalog;
                let kind = card.reference.kind;
                let carries_id = kind == ResourceKind::Playlist
                    || (search && matches!(kind, ResourceKind::Artist | ResourceKind::Album));
                card.catalog_id = card
                    .catalog_id
                    .filter(|id| catalog && carries_id && banana_ipc::is_apple_path_id(id));
                card.year = card.year.filter(|year| {
                    search && catalog && kind == ResourceKind::Album && (1000..=2999).contains(year)
                });
                card.art_key = valid_browse_art_key(card.art_key);
                AppleBrowseItem::Card(card)
            }
            AppleBrowseItem::Shelf(mut shelf) => {
                shelf.title = clip_text(&shelf.title, MAX_APPLE_CARD_TEXT_BYTES);
                shelf.items.truncate(if search {
                    MAX_APPLE_SEARCH_SHELF_ITEMS
                } else {
                    MAX_APPLE_SHELF_ITEMS
                });
                shelf.items = shelf
                    .items
                    .into_iter()
                    .map(|item| bound_item(search, item))
                    .collect();
                AppleBrowseItem::Shelf(shelf)
            }
        }
    }
    items
        .into_iter()
        .take(MAX_APPLE_BROWSE_ROWS)
        .map(|item| bound_item(search, item))
        .collect()
}

/// Removes one display item from the tail of a page, preferring nested shelf rows so a long shelf is shortened before
/// whole items disappear. Returns false when nothing is left to trim.
fn trim_browse_item_tail(items: &mut Vec<AppleBrowseItem>) -> bool {
    if let Some(AppleBrowseItem::Shelf(shelf)) = items.last_mut()
        && !shelf.items.is_empty()
    {
        shelf.items.pop();
        return true;
    }
    items.pop().is_some()
}

/// Returns the longest prefix of a bounded page that encodes inside one transport frame, with the cursor to forward.
/// Per-row and per-card text limits alone do not bound the encoded JSON because escaping expands quote-heavy text
/// and shelves nest rows, so the real IPC encoder is the authority.
///
/// The worker's opaque cursor names the page after its own full upstream page, not a position inside a trimmed one.
/// Once any row is trimmed, forwarding that cursor would make Load more skip the trimmed rows, and the host cannot
/// mint a mid-page cursor; the cursor is cleared instead, so the list ends cleanly at the forwarded rows with no Load
/// more and no repeated or skipped page. `None` means even an empty page cannot fit and the caller must fail correlated.
fn fit_browse_page(
    id: u32,
    generation: u64,
    request: &AppleBrowseRequest,
    collection: &CollectionScope,
    mut items: Vec<AppleBrowseItem>,
    next_cursor: Option<String>,
    total: Option<u32>,
) -> Option<(Vec<AppleBrowseItem>, Option<String>)> {
    let mut cursor = next_cursor;
    loop {
        let candidate = Outbound::AppleBrowsePage {
            id,
            provider: ResourceProvider::AppleMusic,
            generation,
            view: request.view,
            detail: request.detail.clone(),
            collection: collection.clone(),
            items: items.clone(),
            next_cursor: cursor.clone(),
            total,
        };
        match banana_ipc::encode(&candidate) {
            Ok(_) => return Some((items, cursor)),
            Err(IpcError::TooLarge) => {
                if cursor.is_some() {
                    // Drop the cursor before trimming: sometimes its bytes alone pushed an otherwise whole page over
                    // the frame cap. If rows still do not fit, the cursor is already gone when trimming begins.
                    cursor = None;
                    continue;
                }
                if !trim_browse_item_tail(&mut items) {
                    return None;
                }
            }
            Err(_) => return None,
        }
    }
}

/// The playable catalog tracks of a browse page, nested shelf rows included.
fn playable_browse_tracks(items: &[AppleBrowseItem]) -> Vec<TrackMeta> {
    fn collect(items: &[AppleBrowseItem], out: &mut Vec<TrackMeta>) {
        for item in items {
            match item {
                AppleBrowseItem::Song(row) => {
                    if row.availability == AppleRowAvailability::Playable
                        && matches!(row.track.identity, TrackIdentity::Catalog(_))
                    {
                        out.push(row.track.clone());
                    }
                }
                AppleBrowseItem::Shelf(shelf) => collect(&shelf.items, out),
                AppleBrowseItem::Card(_) => {}
            }
        }
    }
    let mut out = Vec::new();
    collect(items, &mut out);
    out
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
mod tests;
