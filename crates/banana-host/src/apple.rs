//! The Apple Music route: the router side of the one-item Apple engine (W2).
//!
//! The router never talks to the helper. It queues [`AppleRequest`]s for the desktop's Apple worker and takes back
//! [`AppleEvent`]s, the way the SoundCloud route queues widget commands. It keeps the host-side allowlist of Apple tracks,
//! so a catalog identity from the page is accepted only when Apple search or lookup results named it first.
//!
//! The route sits after the SoundCloud route in `apply_engine_command`. An Apple `current` goes to the Apple engine and the
//! base engine gets an empty window; the base engine's `next` is cut before the first Apple item; transport commands go to
//! the engine that owns `current`; `SetVolume` and `ResetSession` go to every engine.
//!
//! This file keeps the request and event types, the route state and the switches that turn the route on. The rest of
//! the Apple side of [`Router`] is in the modules below: `events` (worker events), `inbound` (page messages),
//! `allowlist` (what the page may name), `account` (account changes) and `pages` (fitting pages into one frame).

use super::Router;
use super::queue_art::{QueueArt, QueueArtRow};
use banana_core::account::{AccountEvidence, AccountMatch};
use banana_core::ids::{CatalogId, EntryId, TrackIdentity};
use banana_core::player::{PlayerCommand, PlayerReport, PlayerWindow, WindowSlot};
use banana_core::session::{AccountEvent, Input, QueueSnapshot};
use banana_core::sound::Steps;
use banana_core::track::{PlainText, TrackMeta};
use banana_ipc::{
    AppleAlbum, AppleArtistCredit, AppleArtistFailure, AppleBrowseArtKey, AppleBrowseEnabled,
    AppleBrowseFailure, AppleBrowseItem, AppleBrowseRequest, AppleBrowseView, AppleFavoriteResult,
    AppleLibraryWrite, AppleMixFailure, AppleReason, AppleRowAvailability, AppleSearchFailure,
    AppleSimilarArtist, AppleSongYear, AppleState, AppleTrackArtist, ArtistArtKind,
    CollectionScope, IpcError, MAX_APPLE_ARTIST_ALBUMS, MAX_APPLE_ARTIST_SIMILAR,
    MAX_APPLE_ARTIST_SONGS, MAX_APPLE_MIX_TRACKS, MAX_APPLE_RESULTS, MAX_APPLE_STATION_TRACKS,
    MAX_FRAME_BYTES, MAX_QUERY_BYTES, Outbound, ResourceKind, ResourceNamespace, ResourceProvider,
    ResourceRef,
};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::hash::{BuildHasher, Hasher};

mod account;
mod allowlist;
mod events;
mod inbound;
mod listen;
mod pages;

use self::pages::*;

pub use self::listen::APPLE_LISTEN_REQUESTS;

/// Apple tracks the router remembers from search and lookup results. The oldest are forgotten first.
pub const APPLE_ALLOWLIST_CAP: usize = 6_144;

/// How many of the latest searches may still receive covers. The page keeps the same number of searches.
pub const SEARCH_ART_QUERIES: usize = 8;

/// Apple artists the router remembers from search, lookup, browse and artist page answers. The page may open only these. The
/// one seen or opened longest ago is forgotten first. A song can credit six artists, so the cap is above the number of tracks
/// remembered (`APPLE_ALLOWLIST_CAP`); an entry is a short id, under 1 MB in all.
pub const APPLE_ARTIST_CAP: usize = 8_192;

/// Artist requests that may wait for an answer at once. The oldest is forgotten first, and its answer is then dropped.
pub const APPLE_ARTIST_REQUESTS: usize = 16;

/// Similar-artists mix requests that may wait for an answer at once. The oldest is forgotten first.
pub const APPLE_MIX_REQUESTS: usize = 4;
/// Questions for the next songs of a station that may wait for an answer at once. The oldest is forgotten first.
pub const APPLE_STATION_REQUESTS: usize = 4;

/// Likes and library changes that may wait for Apple's answer at once, together. One more is refused as busy, so none is
/// dropped without an answer.
pub const APPLE_FAVORITE_REQUESTS: usize = 4;

/// Searches that may wait for an answer at once. The oldest is forgotten first, and its answer is then dropped.
pub const APPLE_SEARCH_REQUESTS: usize = 16;

/// How many of the latest artist pages may still receive pictures. The page keeps the same number of artists.
pub const ARTIST_ART_PAGES: usize = 8;

/// Songs per `appleTrackArtists` message. Six credits with long names per song keep ten songs well inside one frame.
pub const TRACK_ARTISTS_PER_MESSAGE: usize = 10;

/// Songs whose artist's picture is remembered. Past this the memory starts over.
const MAX_ARTIST_PICTURES: usize = 1024;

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
    /// How much of the listener's volume the Apple player gets, in thousandths. Less than all of it only during a fade.
    Gain(u16),
    /// The Apple song that follows the playing Apple song by itself, for the player to load early. `None` takes it back.
    PrepareNext(Option<(EntryId, CatalogId)>),
    /// The output device the Apple player should use.
    Output(banana_playback::WebOutput),
    /// The equalizer curve for the Apple player, in half decibels. Flat until the listener said yes to it.
    Equalizer(Steps),
    /// Whether Apple's player asks for its highest quality. False gives the choice back to MusicKit.
    HighestQuality(bool),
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
    /// The motion header of an artist page for the `appleArtistMotion` with this id: the still frame, then the clip
    /// unless `still_only`. It replaces the header held before.
    ArtistMotion {
        request: u32,
        artist: CatalogId,
        wide: bool,
        still_only: bool,
    },
    /// No artist page with a motion header is on screen: what is held is dropped.
    CancelArtistMotion,
    /// Build a Banana Similar artists mix around one artist for the `appleMix` message with this id.
    Mix {
        request: u32,
        artist: CatalogId,
    },
    /// Ask a station for its next songs, for the `appleStation` message with this id. `station` is the reference of its card.
    Station {
        request: u32,
        station: ResourceRef,
    },
    /// Add one song to the listener's Apple Music favorites, for the click behind the `appleFavorite` message with this id.
    Favorite {
        request: u32,
        song: CatalogId,
    },
    /// Make one change in the listener's Apple Music library, for the `appleLibraryWrite` message with this id.
    LibraryWrite {
        request: u32,
        write: AppleLibraryWrite,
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
    /// Read the lyrics of a queue entry's song. Replaces the request before it. The answer is one `Lyrics` event.
    Lyrics {
        entry: EntryId,
        song: CatalogId,
    },
    /// Nobody waits for the lyrics any more: a question that is not sent yet stays unsent.
    CancelLyrics,
    /// The Apple songs of the queue, the playing one first. Replaces the list before it. The answers carry `account`.
    QueueArt {
        account: u32,
        rows: Vec<QueueArtRow>,
    },
    /// Covers the page now shows, or no longer shows.
    ArtDemand(banana_ipc::AppleArtDemand),
    /// A cover the page could not show.
    ArtMiss(banana_ipc::AppleArtMiss),
    /// An artist picture for the Discord preview, at a public address Banana already held for Discord. Sent by the
    /// desktop shell, never by the page.
    PreviewPicture {
        address: String,
    },
    /// Listen together: the song another listener plays, by its catalog id alone, read in this listener's own storefront.
    /// The answer is one `ListenLooked`. Nothing else of the other listener reaches the worker.
    ListenLookup {
        lookup: u32,
        song: CatalogId,
    },
    /// Listen together: a song another listener plays from another service, found in this listener's own storefront by
    /// its ISRC when there is one, or else by a song search for `term` ("artist title"). The answer is one `ListenLooked`
    /// with the songs found, for Listen to pick the same recording from.
    ListenFind {
        lookup: u32,
        isrc: Option<String>,
        term: String,
    },
}

/// What a Listen together lookup found in the listener's own storefront.
#[derive(Clone, Debug, PartialEq)]
pub enum AppleListenFound {
    /// The song, or the version of it that Apple offers here. It may then play like a search result.
    Song(Box<TrackMeta>),
    /// Apple has no version of it that plays here.
    NotHere,
    /// Apple Music is off in this Banana.
    Off,
    /// Nobody is signed in to Apple Music, or the sign-in changed while the lookup waited.
    NotConnected,
    /// Apple did not answer in time or was busy, or Apple Music is still starting: another try may work.
    Failed,
    /// Apple asked Banana to slow down: nothing more is asked in this session.
    Limited,
    /// The songs a find read, each with its ISRC when Apple gave one: catalog songs only. Listen picks the recording among
    /// them, and only the one it picks may play.
    Candidates(Vec<(TrackMeta, Option<String>)>),
}

/// High-resolution cover requests that may wait for an answer at once. The oldest is forgotten first, and its answer is
/// then dropped.
pub const APPLE_HIRES_REQUESTS: usize = 8;

/// What the Apple worker reports back.
#[derive(Clone, Debug, PartialEq)]
pub enum AppleEvent {
    /// The evidence of the sign-in that is still running, read again: the listener's library changed. It is only remembered, for
    /// the comparison after the next restart of the helper. The worker sends it under strict rules, see its `refresh` module.
    AccountRefreshed(AccountEvidence),
    /// From the Apple engine, about an item it was given.
    Report(PlayerReport),
    /// Whether the Apple player plays on the output it was given as number `seq`.
    Output {
        seq: u32,
        ok: bool,
    },
    Status {
        state: AppleState,
        reason: Option<AppleReason>,
    },
    /// A Sign in that had to wait for the player to start is under way: nobody is signed in, and the card offers no second one.
    /// A `Status` ends it.
    SigningIn,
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
        motion: bool,
        banner: bool,
        /// Reads the artist's singles and EPs; `None` when browse reads are not ready.
        singles: Option<Box<ResourceRef>>,
        /// Reads the albums by others the artist appears on; `None` when browse reads are not ready.
        appears_on: Option<Box<ResourceRef>>,
    },
    /// The motion header so far, the answer to an `ArtistMotion` request: local paths, or none when there is none.
    ArtistMotion {
        request: u32,
        still: Option<String>,
        video: Option<String>,
    },
    ArtistFailed {
        request: u32,
        failure: AppleArtistFailure,
    },
    /// The answer to a `PreviewPicture`: the art path of the picture, or none. The desktop shell takes it.
    PreviewPicture {
        address: String,
        path: Option<String>,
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
    /// The next songs of a station, in Apple's order.
    StationReady {
        request: u32,
        tracks: Vec<TrackMeta>,
    },
    StationFailed {
        request: u32,
        failure: AppleMixFailure,
    },
    /// What became of a `Favorite` request.
    Favorite {
        request: u32,
        result: AppleFavoriteResult,
    },
    /// What became of a `LibraryWrite` request.
    LibraryWrite {
        request: u32,
        result: AppleFavoriteResult,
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
    /// The answer to a `Lyrics` request. None when Apple has none or could not be asked.
    Lyrics {
        entry: EntryId,
        lyrics: Option<banana_core::lyrics::LyricsText>,
    },
    /// The covers of the queue entries of the last `QueueArt` request.
    QueueArt {
        account: u32,
        items: Vec<banana_ipc::QueueArtBinding>,
    },
    /// The answer to a `ListenLookup`.
    ListenLooked {
        lookup: u32,
        found: AppleListenFound,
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
    /// The public address of a picture of the first artist of some songs, as `(song, address)`.
    ArtistPictures(Vec<(CatalogId, String)>),
    /// The reference that opens the album of some songs. It reaches the page with their artists.
    SongAlbums(Vec<(CatalogId, ResourceRef)>),
    /// Playable tracks from a lookup. They only fill the allowlist.
    Tracks(Vec<TrackMeta>),
    /// The ISRCs of catalog songs the worker read, for Listen together.
    Isrcs(Vec<(CatalogId, String)>),
    /// Apple's catalog dropped the id `from` and has the same song as `track`.
    SongMoved {
        from: CatalogId,
        track: Box<TrackMeta>,
    },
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
        playlist_genre_key: Option<Box<str>>,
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
    /// Demo with Apple Music present: the card shows its status, and nothing else of the route is on.
    status_only: bool,
    /// The Apple entry that is `current`, when there is one.
    pub(super) active: Option<EntryId>,
    /// Apple entries in the windows the engine was given, whose `Accepted` or `Rejected` the core may take.
    handed: HashSet<EntryId>,
    pub(super) requests: Vec<AppleRequest>,
    /// The worker was asked for a song's lyrics and has not answered.
    pub(super) lyrics_asked: bool,
    /// The equalizer curve the Apple engine has.
    equalizer: Steps,
    /// Whether Apple's player was told to ask for its highest quality. Until then MusicKit chooses.
    highest_quality: bool,
    /// The queue's covers: what the worker and the page were told.
    pub(super) queue_art: QueueArt,
    /// Tracks this route trusts, from search, lookup or a browse page. `scope` is `Some` only for rows that entered
    /// through a browse page and names that worker page record.
    allowed: HashMap<TrackIdentity, AllowedTrack>,
    allowed_order: VecDeque<TrackIdentity>,
    /// The latest searches and the catalog ids of their results, oldest search first. A cover is accepted only for a search
    /// and a track in here.
    pub(super) search_art: VecDeque<(u32, HashSet<String>)>,
    /// The artists the page may open, each with the turn it was last seen or opened, and those turns oldest first.
    artists: HashMap<CatalogId, u64>,
    artist_order: BTreeMap<u64, CatalogId>,
    artist_turn: u64,
    /// The address of a picture of each song's first artist (see `Router::artist_picture`).
    pub(super) artist_pictures: HashMap<CatalogId, String>,
    pub(super) song_albums: HashMap<CatalogId, ResourceRef>,
    /// Searches the page made that no answer has settled yet, oldest first. Results or a failure are accepted only for a search
    /// in here, once, so a search an earlier account started cannot name songs or artists to the next one.
    search_requests: VecDeque<u32>,
    /// Artist requests the page made that no answer has settled yet, as (request id, artist asked for), oldest first. An
    /// artist page or failure is accepted only for a request in here, once, and only for the artist that was asked for.
    artist_requests: VecDeque<(u32, CatalogId)>,
    artist_play: Option<u32>,
    /// The `appleArtistMotion` whose header the page waits for or shows. Only its answers are passed on.
    artist_motion: Option<u32>,
    /// Similar-artists mix requests waiting for an answer, as (request id, seed song, credited artist), oldest first.
    mix_requests: VecDeque<(u32, CatalogId, CatalogId)>,
    /// Questions to a station waiting for an answer, by request id, oldest first.
    station_requests: VecDeque<u32>,
    /// Likes waiting for Apple's answer, by request id, oldest first.
    favorite_requests: VecDeque<u32>,
    /// Library changes waiting for Apple's answer, by request id, oldest first.
    library_requests: VecDeque<u32>,
    /// High-resolution cover requests the page made that no answer has settled yet, as (request id, path shown), oldest
    /// first. An answer is passed on only for a request in here, once, and only for the path that was asked for.
    hires_requests: VecDeque<(u32, String)>,
    /// Listen together lookups sent to the worker and not answered yet, oldest first.
    listen_asks: VecDeque<u32>,
    /// Answers for Listen together the desktop shell has not taken yet.
    listen_looked: Vec<(u32, AppleListenFound)>,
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
    /// Only a guest of Listen together named it (see [`Router::allow_song_as_asked`]).
    as_asked: bool,
}

/// A Catalog identity is the only kind the Apple route plays. `LibraryUpload` stays refused until it is proven to play.
pub(super) fn is_apple(slot: &WindowSlot) -> bool {
    matches!(slot.track.identity, TrackIdentity::Catalog(_))
}

/// An art route path: `/art/` then 32 lowercase hex digits and `.jpg` or `.png`, nothing else.
pub(super) fn is_media_path(path: &str) -> bool {
    path.strip_prefix("/media/")
        .and_then(|rest| rest.strip_suffix(".mp4"))
        .is_some_and(|hex| {
            hex.len() == 32
                && hex
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
}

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
    /// is on. The mode does not change afterwards while the route is on. In Demo the card still shows its status and setup
    /// line (status only: no sign in, search or Apple items), so someone with no music folders is not left without it.
    pub fn enable_apple(&mut self) -> bool {
        self.apple.enabled = self.mode == super::HostMode::Local;
        self.apple.status_only = !self.apple.enabled;
        self.sync_apple_equalizer();
        self.sync_apple_quality();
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

    /// Queues the equalizer curve for the Apple engine, when it is not the one it has.
    pub(super) fn sync_apple_equalizer(&mut self) {
        let steps = self.prefs.sound.applied_to_apple();
        if self.apple.enabled && self.apple.equalizer != steps {
            self.apple.equalizer = steps;
            self.apple.requests.push(AppleRequest::Equalizer(steps));
        }
    }

    /// Queues High quality streaming for Apple's player, when it is not what it was told. A player that starts with the switch
    /// off is told nothing: MusicKit chooses until somebody says otherwise.
    pub(super) fn sync_apple_quality(&mut self) {
        let highest = self.prefs.stream_quality.highest;
        if self.apple.enabled && self.apple.highest_quality != highest {
            self.apple.highest_quality = highest;
            self.apple
                .requests
                .push(AppleRequest::HighestQuality(highest));
        }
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
        self.send_apple_output();
    }

    /// Work for the Apple worker since the last call, in order.
    pub fn take_apple_requests(&mut self) -> Vec<AppleRequest> {
        self.withdraw_apple_lyrics();
        std::mem::take(&mut self.apple.requests)
    }

    /// The Apple card's status message, when the route is on (or shows status only) and the worker has reported one.
    pub fn apple_status(&self) -> Option<Outbound> {
        let (state, reason) = self
            .apple
            .state
            .filter(|_| self.apple.enabled || self.apple.status_only)?;
        Some(Outbound::AppleStatus {
            state,
            reason,
            click: self.apple.click.filter(|_| self.apple.enabled),
            storefront: self
                .apple
                .evidence
                .as_ref()
                .filter(|_| self.apple.enabled && state == AppleState::Connected)
                .map(|e| e.storefront.as_str().to_owned()),
        })
    }

    /// What the page may read from the connected account, for a page that missed the message: the desktop drops what it
    /// sends before a page listens, and a rebuilt page never had it. None when nothing can be read.
    pub(super) fn apple_browse_state(&self) -> Option<Outbound> {
        let enabled = self.apple.browse_enabled;
        (self.apple.enabled && enabled != AppleBrowseEnabled::NONE).then_some(
            Outbound::AppleBrowseState {
                provider: ResourceProvider::AppleMusic,
                generation: self.apple.browse_generation,
                enabled,
            },
        )
    }

    fn report_apple(&mut self, report: PlayerReport) -> Vec<Outbound> {
        let accepted = match &report {
            PlayerReport::Accepted { entry, .. } | PlayerReport::Rejected { entry, .. } => {
                self.apple.handed.contains(entry)
            }
            PlayerReport::Started { entry }
            | PlayerReport::Loading { entry }
            | PlayerReport::Paused { entry, .. }
            | PlayerReport::Position { entry, .. }
            | PlayerReport::Held { entry, .. }
            | PlayerReport::Ended { entry }
            | PlayerReport::Failed { entry, .. } => self.apple.active == Some(*entry),
            // Only when the supervisor gave up or a restore was dropped; nothing to restart while no Apple item plays.
            PlayerReport::EngineRestarted => self.apple.active.is_some(),
            PlayerReport::Ready
            | PlayerReport::Crossfade { .. }
            | PlayerReport::Duration { .. }
            | PlayerReport::PausedElsewhere { .. }
            | PlayerReport::Sound { .. } => false,
        };
        if !accepted {
            return Vec::new();
        }
        self.apply(Input::Player(report)).0
    }
}

impl Apple {
    /// The route is on and the listener is signed in to Apple Music.
    pub(super) fn connected(&self) -> bool {
        self.enabled && matches!(self.state, Some((AppleState::Connected, _)))
    }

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
