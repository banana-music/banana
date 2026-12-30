//! The Apple worker: one thread that owns the Apple engine and the catalog. It takes the router's Apple requests and the
//! helper's notices, and hands Apple events and log lines back to the core thread.
//!
//! * Player commands go to the [`AppleEngine`]; its upcoming-item lookups and the page's searches go to the [`Catalog`],
//!   one storefront read first when the storefront is not known yet.
//! * Sign in sends `authorize`, which the router queues only for a click that carried the current one-shot value. Sign out
//!   sends `signOut`.
//! * A sign-in reads the storefront for the account evidence. There is no library read path yet, so the library
//!   fingerprint is unknown, and the router treats every later sign-in as a possible account switch (it fails closed).
//! * The current Apple item gets art: one fetch per image at a time, off this thread, into the desktop's in-memory
//!   store, reported as an `/art/` path.
//! * Covers of search results, artist pages and browse pages are only named when the page goes out (`PageArt`): each item
//!   gets the token of its record in the [`ArtRegistry`]. A cover is downloaded once a page says it shows it, at most
//!   [`MAX_BACKGROUND_ART_DOWNLOADS`] at a time and never more than [`MAX_BACKGROUND_ART_QUEUE`] waiting, and its state
//!   goes out as `ArtState`. A cover has the size of the now playing art, so the song that plays from a result reuses it
//!   without a second download.
//! * An artist page (`Artist` request) is one catalog read of the artist with its top songs and full albums. The page goes
//!   out at once, without pictures. After a search, one or two songs lookups that ask Apple for the artists give each
//!   result its artist, reported as `TrackArtists`.
//! * W9: after `Recovering` or `Unavailable` the supervisor's new diagnostics lines go to the local log, never to an event.
//! * Logs carry names and codes only. A notice, a helper message or a response is never formatted into a log line.
//!
//! This file keeps the messages, the limits and policies, the [`Worker`] state and its request and poll loop. The rest
//! of `Worker` is split by subject into the modules below, each a further `impl` block: covers (`art`, `hires`,
//! `page_art`, `queue_art`), artists (`artist`, `artist_play`, `mix`), likes and library changes (`writes`), stations (`station`), browse (`browse`, `browse_jobs`, `browse_pages`,
//! `browse_state`, `playlist_counts`), the helper and the account (`helper`, `storefront`), and catalog answers
//! (`settle`, and `moved` for songs whose id Apple withdrew).

use super::art_registry::{
    ART_COOLDOWN, ArtBinding, ArtDemand, ArtDemandReply, ArtFetched, ArtItem, ArtNamespace,
    ArtPriority, ArtRegistry, ArtResource, ArtRole, ArtState, ArtToken, MAX_QUEUE_LEASES,
    PageArtReplay,
};
use super::catalog::{
    Catalog, CatalogError, MAX_IN_FLIGHT, MAX_LOOKUP_IDS, MAX_SEARCH_LIMIT, Pending,
};
use super::engine::{AppleEngine, CatalogAnswer, EngineOut, HelperPort};
use crate::art::{ArtKind, MemoryArt, SMALL_COVER_SUFFIX};
use banana_api::apple_json::{
    self, AppleArtist, AppleSimilarArtist as ShelfArtist, AppleSong, ArtworkTemplate, BrowseItem,
    BrowsePage, BrowseTrack, GenresPage, LibraryAlbumsPage, LibraryArtistsPage, LibraryPlaylist,
    LibraryPlaylistsPage, LibrarySong, LibrarySongsPage, RecommendationsPage, SearchPage, SongList,
    TrackPage,
};

use banana_apple::art::{
    ArtError, ArtFetcher, MAX_ART_BYTES, MAX_HIRES_ART_BYTES, hires_url, sniff,
};
use banana_apple::machine::Status;
use banana_apple::protocol::{ArtworkUrl, AuthState, Command as HelperCommand, Event, NowPlaying};
use banana_apple::supervisor::Notice;
use banana_core::account::AccountEvidence;
use banana_core::ids::{CatalogId, EntryId, LibraryId, SourceId, StorefrontId, TrackIdentity};
use banana_core::player::{PlayerCommand, PlayerWindow, WindowRev};
use banana_core::track::{PlainText, TrackMeta};
use banana_host::{AppleAccount, AppleEvent, AppleRequest, QueueArtPlace, QueueArtRow};
use banana_ipc::{
    AppleAlbum, AppleArtistCredit, AppleArtistFailure, AppleBrowseArtKey, AppleBrowseCard,
    AppleBrowseEnabled, AppleBrowseFailure, AppleBrowseItem, AppleBrowseRequest, AppleBrowseShelf,
    AppleBrowseSongRow, AppleBrowseView, AppleFavoriteResult, AppleMixFailure,
    AppleRowAvailability, AppleSimilarArtist, AppleSongYear, ArtPage, ArtRecord, ArtSlot,
    ArtStatus, ArtTokenText, ArtVisibility, ArtistArtKind, CollectionScope, MAX_APPLE_BROWSE_ROWS,
    MAX_APPLE_CARD_TEXT_BYTES, MAX_APPLE_MIX_SIMILAR, MAX_APPLE_MIX_TRACKS,
    MAX_APPLE_SEARCH_SHELF_ITEMS, MAX_APPLE_SHELF_ITEMS, MAX_APPLE_STATION_TRACKS, PageArtBinding,
    QueueArtBinding, ResourceKind, ResourceNamespace, ResourceProvider, ResourceRef,
};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

mod art;
mod artist;
mod artist_play;
mod browse;
mod browse_jobs;
mod browse_pages;
mod browse_state;
mod helper;
mod hires;
mod listen;
mod lyrics;
mod mix;
mod motion;
mod moved;
mod page_art;
mod playlist_counts;
mod playlist_order;
mod queue_art;
mod refresh;
mod rest;
mod settle;
mod station;
mod storefront;
mod writes;

pub(crate) use self::art::ArtPipe;
use self::{
    art::*, artist::*, artist_play::*, browse_state::*, listen::*, mix::*, page_art::*,
    playlist_counts::*, playlist_order::*, queue_art::*, settle::*, storefront::*, writes::*,
};

/// How often the worker looks at its timers: the engine's scrub seek, retries, cooldowns and deadlines. A catalog answer does
/// not wait for this, see [`WorkerMsg::Answered`].
const POLL: Duration = Duration::from_millis(50);
/// The same once no message has come for [`AWAKE`]: what still has a timer then can be this much late.
const QUIET_POLL: Duration = Duration::from_millis(250);
/// The short timers all follow a message: a click, something the player said or an answer from Apple.
const AWAKE: Duration = Duration::from_secs(5);

/// How many background cover downloads run at once, whichever page or queue entry needs them.
pub(crate) const MAX_BACKGROUND_ART_DOWNLOADS: usize = 4;
/// How many background cover sources may wait for a free thread. What finds no room stays demanded in the registry and is
/// taken up once the queue is half empty.
pub(crate) const MAX_BACKGROUND_ART_QUEUE: usize = 320;
/// Every this many downloads the one that has waited longest goes first, however urgent the others are.
const ART_FAIR_TURN: u32 = 4;
/// The side of a cover, in pixels. The same as the player's now playing art, so one download serves both.
const THUMB_EDGE: u16 = 300;
/// Editorial artist art asks for its own rendition instead of stretching a 300 px thumbnail: a JPEG banner that fills
/// the artist header and a transparent PNG wordmark whose width fits the heading. Templates that cannot supply those
/// renditions safely are left to the plain avatar and visible name fallback.
const EDITORIAL_BANNER_BOX: (u16, u16) = (2400, 1350);
const EDITORIAL_LOGO_BOX: (u16, u16) = (800, 240);
/// The largest cover kept for search rows, artist pages and browse pages. Playback art has its own larger limit.
pub(crate) const COVER_MAX_BYTES: u64 = 256 * 1024;

/// Messages into the worker.
#[derive(Debug)]
pub(crate) enum WorkerMsg {
    Requests(Vec<AppleRequest>),
    /// The first message of a worker that was started by a Sign in.
    SignInWhenReady,
    /// A notice the catalog did not take (everything but its own answers).
    Notice(Notice),
    /// A catalog request has got its result: the poll after this message takes it.
    Answered,
    /// An art fetch finished: the route path, or `None` when the image could not be used or the account epoch moved on
    /// while it ran.
    Art {
        source: String,
        epoch: u64,
        path: Option<String>,
    },
    /// A background cover download finished.
    Thumb {
        source: String,
        epoch: u64,
        fetched: ArtFetched,
    },
    /// A high-resolution cover download finished.
    HiRes(HiResDone),
    /// A part of a motion header arrived, or it cannot be had.
    Motion {
        request: u32,
        ticket: u64,
        still: Option<String>,
        video: Option<String>,
    },
    /// An artist picture for the Discord preview was downloaded, or could not be.
    PreviewPicture {
        address: String,
        path: Option<String>,
    },
    /// The supervisor minted a developer token for a helper (at start, on renewal, or a rotated one): its time left.
    TokenLifetime(Duration),
    /// Whether Banana's window is on screen: not minimized and not in the tray.
    ListenerActive,
    Stop,
}

/// A finished high-resolution cover download, with the account generation and store epoch that started it.
#[derive(Debug)]
pub(crate) struct HiResDone {
    pub(crate) generation: u32,
    pub(crate) epoch: u64,
    /// The derived high-resolution address, which is also its key in the store.
    pub(crate) source: String,
    /// The image type and bytes, or why the download could not be used.
    pub(crate) image: Result<(ArtKind, Vec<u8>), ArtError>,
}

/// What the worker hands to the core thread.
#[derive(Debug, PartialEq)]
pub(crate) enum WorkerOut {
    Event(AppleEvent),
    /// A line for the local log only (stderr), never for the page.
    Log(String),
    /// Whether a sign out is still waiting for the player, for the mark kept across a restart.
    SignOutOwed(bool),
    /// The player's word on whether somebody is signed in, for the mark that decides whether it starts with Banana.
    SignedIn(bool),
}

// ---------- Apple Music Home and Library browse (slice 2) ----------

/// Memory-only budgets. At most sixteen collections, eight page records per collection (200 rows, matching the page's
/// list cap), and one byte budget shared across all cached pages regardless of how many page records they fill.
pub(crate) const MAX_BROWSE_COLLECTIONS: usize = 16;
pub(crate) const MAX_BROWSE_PAGES_PER_COLLECTION: usize = 8;
pub(crate) const BROWSE_CACHE_BYTES: usize = 512 * 1024;
/// Liked songs shows the favorites and the songs of the Apple Music library in full, so these two collections keep up to 2,000
/// rows each and are not counted against [`BROWSE_CACHE_BYTES`]: their own page limit and the bounded row texts hold them.
pub(crate) const MAX_LONG_LIST_PAGES: usize = 80;
/// Background collection reads use at most two of the four shared catalog slots.
pub(crate) const MAX_BROWSE_IN_FLIGHT: usize = 2;
/// Most accepted browse jobs waiting for a slot or coalesced at once.
pub(crate) const MAX_BROWSE_JOBS: usize = 8;
/// Most waiters one pending browse read may coalesce, including the request that started it.
pub(crate) const MAX_BROWSE_WAITERS: usize = 8;
/// Default page size; clamped to each endpoint's own limit before it is sent.
pub(crate) const BROWSE_PAGE_ROWS: usize = 25;
/// Attempts per page request: the first try and at most two retries.
pub(crate) const BROWSE_MAX_ATTEMPTS: u8 = 3;

/// Timings a worker uses for browse cooldowns and retry backoff. Tests shorten these; production keeps the defaults.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BrowsePolicy {
    pub(crate) load_more_cooldown: Duration,
    pub(crate) refresh_cooldown: Duration,
    pub(crate) retry_base: Duration,
    pub(crate) max_attempts: u8,
    /// The least time between the starts of two background playlist count pages.
    pub(crate) count_pace: Duration,
}

impl Default for BrowsePolicy {
    fn default() -> Self {
        Self {
            load_more_cooldown: Duration::from_millis(250),
            refresh_cooldown: Duration::from_millis(1_000),
            retry_base: Duration::from_millis(100),
            max_attempts: BROWSE_MAX_ATTEMPTS,
            count_pace: PLAYLIST_COUNT_PACE,
        }
    }
}

/// How long an artist page may take. The page's own timer ends the request after 15 seconds, so everything the worker adds on
/// top of the core read is held to a budget inside that: a valid core page always goes out before the page gives up.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ArtistPolicy {
    /// From the request to the last moment the worker still waits for anything but the core: after it, a core page that is
    /// held goes out as it is and no smaller read is started.
    pub(crate) page_budget: Duration,
    /// The most the optional views get once the core has arrived.
    pub(crate) extras_wait: Duration,
}

/// How often the account evidence of a sign-in is asked for again after a read that failed in passing, and the wait before
/// the first of these, twice as long each time.
pub(crate) const EVIDENCE_RETRIES: u8 = 4;
pub(crate) const EVIDENCE_RETRY: Duration = Duration::from_millis(500);
/// No try starts later than this after the sign-in. The queue is still the one from before and nobody knows whose account it
/// is, so reads that each run into their timeout must not go on for all tries. The last try takes at most two timeouts more.
pub(crate) const EVIDENCE_WINDOW: Duration = Duration::from_secs(15);

impl Default for ArtistPolicy {
    fn default() -> Self {
        Self {
            page_budget: Duration::from_secs(12),
            extras_wait: Duration::from_secs(5),
        }
    }
}

pub(crate) struct Worker<P: HelperPort> {
    engine: AppleEngine,
    port: P,
    catalog: Catalog,
    /// The supervisor's diagnostics ring, read after a failure.
    diagnostics: Box<dyn FnMut() -> Vec<String> + Send>,
    logged_diagnostics: Vec<String>,
    art: Arc<ArtPipe>,
    /// Canonical keys of the sources with an active foreground `apple-art` fetch, with the playing item that asked last.
    art_in_flight: HashMap<String, EntryId>,
    /// The song the player named last and its picture, until that song is the current one.
    named: Option<(String, Option<ArtworkUrl>)>,
    /// Background cover sources waiting for a free thread, oldest first.
    art_queue: VecDeque<ArtworkUrl>,
    /// Which cover belongs to which Apple item, and who needs it now.
    art_registry: ArtRegistry,
    /// The playing song and the ones after it, as last pinned. Pinned again when a lookup brings a cover for one of them.
    art_queue_tracks: Vec<(TrackMeta, bool)>,
    /// The Apple songs of the host's queue with the cover each one has now, and the host's account number for the answers.
    /// Nothing is told before the host has sent its queue.
    art_account: Option<u32>,
    art_rows: Vec<(QueueArtRow, Option<ArtToken>)>,
    /// The rows still have to be bound: they came before the storefront was known, or just now.
    art_rows_due: bool,
    /// The life of the page whose demand the registry holds.
    art_subscription: Option<u32>,
    /// The one running lookup of queued songs no answer has named a picture for.
    art_lookup: Option<(Vec<CatalogId>, Pending<SongList>)>,
    /// How often the lookup of a song failed, and when it may be asked for again.
    art_lookup_failed: HashMap<CatalogId, (u8, Duration)>,
    /// The pictures of the latest search answers and artist pages, oldest first. Browse pages keep their own.
    picture_pages: VecDeque<(ArtPage, Vec<PictureRef>)>,
    /// Counts download starts, for [`ART_FAIR_TURN`].
    art_turn: u32,
    /// The background cover sources downloading now.
    art_running: HashSet<String>,
    /// The playing item that asked for a source whose background download is already running: it takes that download's
    /// image, or fetches the image itself when the cover could not be used. The value keeps the entry and the URL the
    /// playing item asked for so a failed cover can fall back to the larger fetch.
    play_after_thumb: HashMap<String, (EntryId, ArtworkUrl)>,
    /// Art threads report back through this.
    tx: Sender<WorkerMsg>,
    /// Test hook: thread names that fail to start.
    #[cfg(test)]
    fail_spawn: Vec<&'static str>,
    storefront: Option<StorefrontId>,
    waiting: Vec<Waiting>,
    /// Artist pages waiting for a catalog slot to read their optional views; cleared with the account.
    queued_artist_extras: VecDeque<QueuedArtistExtras>,
    /// The ISRCs of catalog songs read since the last poll, for the router (Listen together).
    new_isrcs: Vec<(CatalogId, String)>,
    /// The one Similar artists mix being built, cleared with the account.
    mix: Option<MixJob>,
    /// The one station that is asked for its next songs, cleared with the account.
    station: Option<station::StationJob>,
    /// Likes and library changes waiting for their turn, oldest first; cleared with the account.
    writes: VecDeque<QueuedWrite>,
    /// Playback lookups waiting for a shared catalog slot instead of failing when background work fills all four.
    deferred_lookups: VecDeque<DeferredLookup>,
    /// Changes whenever the account may have changed (sign out, a new sign-in, an expired authorization, a helper
    /// replacement). Playback lookups, storefront evidence reads, searches, artist pages and browse state all carry
    /// or derive from this one generation, so work that belongs to an older account is never reported or cached.
    account_gen: u32,
    signed_in: bool,
    rest: rest::Rest,
    /// How often the evidence of this sign-in was asked for again, and when the next try goes out.
    evidence_retries: u8,
    evidence_retry_at: Option<Duration>,
    /// A check of the sign-in after a refused read: the tries so far, and when the next one is due.
    recheck: Option<u8>,
    recheck_at: Option<Duration>,
    /// Apple refused the last try of the storefront read too.
    sign_in_refused: bool,
    /// When this sign-in was reported.
    evidence_since: Duration,
    /// Whether the evidence of this sign-in may be read again and remembered, and that read.
    refresh: refresh::Refresh,
    /// [`EVIDENCE_RETRY`]; tests shorten it.
    evidence_retry: Duration,
    /// What the core thread was last told about an owed sign out.
    sign_out_owed: bool,
    /// What it was last told about the sign-in. `None` while a sign out is owed, so the answer to that is told again.
    signed_in_told: Option<bool>,
    clock: Instant,
    last_message: Instant,
    browse: Browse,
    /// The credited artists of catalog songs the worker has learned, so a browse page shown again (from the cache, or after
    /// the page dropped its songs) names its artists without another lookup. Cleared with the account.
    artist_of: HashMap<CatalogId, Vec<AppleArtistCredit>>,
    /// The album of each of those songs, where an answer named it.
    album_of: HashMap<CatalogId, CatalogId>,
    /// Catalog songs whose artist was asked for (or is being asked for), so the same row is not looked up twice.
    artist_asked: HashSet<CatalogId>,
    /// The playing song while its artists still have to be asked for, because the catalog had no free request.
    playing_artists: Option<CatalogId>,
    /// Songs of a long list still to be asked for their artists, once the catalog has room.
    artist_backlog: Vec<CatalogId>,
    /// Songs whose lookup failed once and is tried again, and when the backlog may go on after a failure.
    artist_retried: HashSet<CatalogId>,
    artist_retry_at: Option<Instant>,
    /// The pictures of the artists the answers so far named, for the Discord card. Cleared with the account.
    artist_pictures: HashMap<CatalogId, ArtworkUrl>,
    artist_play: Option<ArtistPlayJob>,
    artist_play_read: Option<(u32, ArtistPlayRead)>,
    artist_play_ready: Duration,
    artist_play_seeds: VecDeque<(CatalogId, ArtistRecordings, usize)>,
    lyrics: lyrics::Lyrics,
    moved: moved::Moved,
    /// The motion headers of the last artist pages that went out, by artist.
    artist_motion: VecDeque<(CatalogId, apple_json::AppleArtistMotion)>,
    pub(crate) artist_policy: ArtistPolicy,
    /// High-resolution covers: one downloads at a time, and at most one more waits (the newest asked); a waiting one that
    /// is pushed out ends its requests at once. Each source maps to the page requests that wait for it, with the path the
    /// page showed. Sources that could not be used are remembered, so the page asking again gets an answer at once.
    pub(crate) hires_running: Option<String>,
    pub(crate) hires_queued: Option<ArtworkUrl>,
    pub(crate) hires_waiters: HashMap<String, Vec<(u32, String)>>,
    pub(crate) hires_failed: HashSet<String>,
}

/// The lines of `new` that come after what `old` already showed: the ring only grows at its end and drops its oldest lines.
fn unseen<'a>(old: &[String], new: &'a [String]) -> &'a [String] {
    let overlap = (0..=old.len().min(new.len()))
        .rev()
        .find(|&k| old[old.len() - k..] == new[..k])
        .unwrap_or(0);
    &new[overlap..]
}

/// The name of a catalog error for the log: the variant only.
fn error_name(error: &CatalogError) -> &'static str {
    match error {
        CatalogError::InvalidRequest => "invalid request",
        CatalogError::TooManyInFlight => "too many in flight",
        CatalogError::NotReady => "not ready",
        CatalogError::Unwritable => "unwritable",
        CatalogError::Busy => "busy",
        CatalogError::Timeout => "timeout",
        CatalogError::Stopped => "stopped",
        CatalogError::ResponseFiltered => "response filtered",
        CatalogError::ResponseTooLarge => "response too large",
        CatalogError::RequestBlocked => "request blocked",
        CatalogError::RateLimited => "rate limited",
        CatalogError::Unauthorized => "unauthorized",
        CatalogError::Forbidden => "forbidden",
        CatalogError::NotFound => "not found",
        CatalogError::Server => "server",
        CatalogError::Status(_) => "status",
        CatalogError::Failed => "failed",
        CatalogError::Helper(_) => "helper error",
        CatalogError::Decode => "decode",
    }
}

/// A catalog refusal that asking again later can fix.
fn is_busy(error: &CatalogError) -> bool {
    matches!(
        error,
        CatalogError::TooManyInFlight | CatalogError::Busy | CatalogError::RateLimited
    )
}

impl<P: HelperPort> Worker<P> {
    pub(crate) fn new(
        port: P,
        catalog: Catalog,
        diagnostics: Box<dyn FnMut() -> Vec<String> + Send>,
        art: ArtPipe,
        tx: Sender<WorkerMsg>,
    ) -> Self {
        Self {
            engine: AppleEngine::default(),
            port,
            catalog,
            diagnostics,
            logged_diagnostics: Vec::new(),
            art_registry: ArtRegistry::new(Arc::clone(&art.store), COVER_MAX_BYTES as usize),
            art: Arc::new(art),
            art_queue_tracks: Vec::new(),
            art_account: None,
            art_rows: Vec::new(),
            art_rows_due: false,
            art_subscription: None,
            art_lookup: None,
            art_lookup_failed: HashMap::new(),
            picture_pages: VecDeque::new(),
            art_turn: 0,
            art_in_flight: HashMap::new(),
            named: None,
            art_queue: VecDeque::new(),
            art_running: HashSet::new(),
            play_after_thumb: HashMap::new(),
            tx,
            #[cfg(test)]
            fail_spawn: Vec::new(),
            storefront: None,
            waiting: Vec::new(),
            queued_artist_extras: VecDeque::new(),
            new_isrcs: Vec::new(),
            mix: None,
            station: None,
            writes: VecDeque::new(),
            deferred_lookups: VecDeque::new(),
            account_gen: 0,
            signed_in: false,
            rest: rest::Rest::default(),
            evidence_retries: 0,
            evidence_retry_at: None,
            recheck: None,
            recheck_at: None,
            sign_in_refused: false,
            evidence_since: Duration::ZERO,
            refresh: refresh::Refresh::default(),
            evidence_retry: EVIDENCE_RETRY,
            sign_out_owed: false,
            signed_in_told: None,
            clock: Instant::now(),
            last_message: Instant::now(),
            browse: Browse::default(),
            artist_of: HashMap::new(),
            album_of: HashMap::new(),
            artist_asked: HashSet::new(),
            playing_artists: None,
            artist_backlog: Vec::new(),
            artist_retried: HashSet::new(),
            artist_retry_at: None,
            artist_pictures: HashMap::new(),
            artist_play: None,
            artist_play_read: None,
            artist_play_ready: Duration::ZERO,
            artist_play_seeds: VecDeque::new(),
            lyrics: lyrics::Lyrics::default(),
            moved: moved::Moved::default(),
            artist_motion: VecDeque::new(),
            artist_policy: ArtistPolicy::default(),
            hires_running: None,
            hires_queued: None,
            hires_waiters: HashMap::new(),
            hires_failed: HashSet::new(),
        }
    }

    /// Runs until `Stop`, the channel closes or the core thread is gone. Starts by reporting the card state.
    pub(crate) fn run(mut self, rx: Receiver<WorkerMsg>, mut sink: impl FnMut(WorkerOut) -> bool) {
        let mut out = vec![WorkerOut::Event(self.engine.status_event())];
        loop {
            if !out.drain(..).all(&mut sink) {
                return;
            }
            match rx.recv_timeout(self.rest()) {
                Ok(WorkerMsg::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(message) => self.handle(message, &mut out),
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.poll(&mut out);
        }
    }

    /// How long to wait for a message before the timers are looked at.
    fn rest(&self) -> Duration {
        if self.last_message.elapsed() < AWAKE {
            POLL
        } else {
            QUIET_POLL
        }
    }

    fn now(&self) -> Duration {
        self.clock.elapsed()
    }

    pub(crate) fn handle(&mut self, message: WorkerMsg, out: &mut Vec<WorkerOut>) {
        self.last_message = Instant::now();
        self.take(message, out);
        let owed = self.engine.owes_sign_out();
        if owed != self.sign_out_owed {
            self.sign_out_owed = owed;
            out.push(WorkerOut::SignOutOwed(owed));
        }
        let signed_in = self.engine.signed_in().filter(|_| !owed);
        if signed_in != self.signed_in_told {
            self.signed_in_told = signed_in;
            out.extend(signed_in.map(WorkerOut::SignedIn));
        }
    }

    fn take(&mut self, message: WorkerMsg, out: &mut Vec<WorkerOut>) {
        match message {
            WorkerMsg::TokenLifetime(remaining) => {
                let engine_out = self.engine.token_lifetime(self.now(), remaining);
                self.engine_out(engine_out, out);
            }
            WorkerMsg::Requests(requests) => {
                for request in requests {
                    self.request(request, out);
                }
            }
            WorkerMsg::SignInWhenReady => self.engine.sign_in_when_ready(self.now()),
            WorkerMsg::Notice(notice) => self.notice(notice, out),
            WorkerMsg::Art {
                source,
                epoch,
                path,
            } => {
                let asked = self.art_in_flight.remove(&source);
                let current_epoch = self.art.store.epoch();
                let current = self.engine.current_item().map(|(current, _)| current);
                if epoch == current_epoch {
                    // A page that shows the same image gets it too, when it is small enough for a cover.
                    let fetched = path.clone().map_or(ArtFetched::Failed, ArtFetched::Stored);
                    let now = self.now();
                    self.art_registry.settle(&source, &fetched, now);
                    self.drive_art_demand(None, out);
                    if let (Some(entry), Some(path)) = (asked.filter(|_| asked == current), path) {
                        out.push(WorkerOut::Event(AppleEvent::Art { entry, path }));
                    }
                } else {
                    // Obsolete foreground fetch: its bytes were rejected by the store epoch. A cover still demanded is
                    // wanted again.
                    let now = self.now();
                    self.art_registry.settle(&source, &ArtFetched::Stale, now);
                    self.drive_art_demand(None, out);
                }
            }
            WorkerMsg::Thumb {
                source,
                epoch,
                fetched,
            } => {
                let stored = matches!(fetched, ArtFetched::Stored(_));
                self.art_running.remove(&source);
                let stale = epoch != self.art.store.epoch();
                let now = self.now();
                // The bytes of an obsolete fetch were refused: a cover still demanded is wanted again.
                let ended = if stale { &ArtFetched::Stale } else { &fetched };
                self.art_registry.settle(&source, ended, now);
                if let Some((entry, retry_url)) = self.play_after_thumb.remove(&source) {
                    self.play_art_after_thumb(entry, &source, &retry_url, !stale && stored, out);
                }
                self.drive_art_demand(None, out);
                self.start_background_art(out);
            }
            WorkerMsg::HiRes(done) => self.hires_done(done, out),
            WorkerMsg::Motion {
                request,
                ticket,
                still,
                video,
            } => {
                // A header dropped while it downloaded is not told.
                if self.art.store.motion_wanted(ticket) {
                    out.push(WorkerOut::Event(AppleEvent::ArtistMotion {
                        request,
                        still,
                        video,
                    }));
                }
            }
            WorkerMsg::PreviewPicture { address, path } => {
                out.push(WorkerOut::Event(AppleEvent::PreviewPicture {
                    address,
                    path,
                }));
            }
            WorkerMsg::ListenerActive => self.listener_active(),
            WorkerMsg::Answered | WorkerMsg::Stop => {}
        }
    }

    /// Timers: the engine's scrub seek and the catalog answers.
    pub(crate) fn poll(&mut self, out: &mut Vec<WorkerOut>) {
        let engine_out = self.engine.tick(self.now(), &mut self.port);
        self.engine_out(engine_out, out);
        let waiting = std::mem::take(&mut self.waiting);
        for waiting in waiting {
            self.settle(waiting, out);
        }
        self.drive_writes(out);
        self.drive_evidence(out);
        self.drive_refresh(out);
        self.drive_artist_extras(out);
        self.settle_browse(out);
        self.drive_browse(out);
        self.drive_deferred_lookups(out);
        self.drive_moved(out);
        self.drive_playlist_counts(out);
        self.drive_artist_play(out);
        self.drive_station(out);
        self.drive_art_lookup(out);
        self.drive_art_demand(None, out);
        self.tell_art_states(out);
        self.drive_playing_artists();
        self.drive_lyrics(out);
        self.drive_artist_backlog();
        self.drive_rest();
        if !self.new_isrcs.is_empty() {
            let codes = std::mem::take(&mut self.new_isrcs);
            out.push(WorkerOut::Event(AppleEvent::Isrcs(codes)));
        }
    }

    /// Retries playback lookups that met a full catalog once room is free. They keep their engine retry budget and are
    /// bounded, so a burst never turns into a dropped lookup loop.
    fn drive_deferred_lookups(&mut self, out: &mut Vec<WorkerOut>) {
        while self.catalog.in_flight() < MAX_IN_FLIGHT {
            let Some((generation, rev, items)) = self.deferred_lookups.pop_front() else {
                return;
            };
            let queued_after_pop = self.deferred_lookups.len();
            self.with_storefront(AfterStorefront::Lookup(generation, rev, items), out);
            // The catalog can run with a tighter configured slot limit than MAX_IN_FLIGHT. When it has no room,
            // with_storefront puts this lookup back; stop instead of popping and failing it again in the same poll.
            if self.deferred_lookups.len() > queued_after_pop {
                return;
            }
        }
    }

    fn request(&mut self, request: AppleRequest, out: &mut Vec<WorkerOut>) {
        match request {
            AppleRequest::Player(command) => {
                if let PlayerCommand::LoadWindow(window) = &command {
                    self.note_window(window, out);
                }
                let engine_out = self.engine.player(self.now(), command, &mut self.port);
                self.engine_out(engine_out, out);
                self.show_named(out);
            }
            AppleRequest::Gain(gain) => {
                self.engine.set_gain(self.now(), gain, &mut self.port);
            }
            AppleRequest::PrepareNext(next) => {
                let next = next.map(|(entry, id)| (entry, id.as_str().to_owned()));
                self.engine.prepare_next(next, &mut self.port);
            }
            AppleRequest::Output(output) => {
                self.send(&HelperCommand::Output(output), out);
            }
            AppleRequest::Equalizer(steps) => {
                self.engine.set_equalizer(self.now(), steps, &mut self.port);
            }
            AppleRequest::SignIn => {
                let engine_out = self.engine.sign_in(self.now(), &mut self.port);
                self.engine_out(engine_out, out);
            }
            AppleRequest::SignOut => {
                self.forget_account_work();
                self.signed_in = false;
                let engine_out = self.engine.sign_out(&mut self.port);
                self.engine_out(engine_out, out);
                self.invalidate_browse(AppleBrowseFailure::NotConnected, out);
            }
            AppleRequest::Retry => {
                let engine_out = self.engine.retry(&mut self.port);
                self.engine_out(engine_out, out);
            }
            AppleRequest::Search { query_id, query } => {
                self.with_storefront(AfterStorefront::Search(query_id, query), out);
            }
            AppleRequest::Browse { id, request } => {
                if self.storefront.is_some() {
                    self.browse_start(id, request, out);
                } else {
                    self.with_storefront(AfterStorefront::Browse(id, request), out);
                }
            }
            AppleRequest::Artist { request, artist } => {
                self.with_storefront(
                    AfterStorefront::Artist(request, artist, Instant::now()),
                    out,
                );
            }
            AppleRequest::ArtistPlay { request, artist } => {
                self.start_artist_play(request, artist, out);
            }
            AppleRequest::CancelArtistPlay => self.artist_play = None,
            AppleRequest::ArtistMotion {
                request,
                artist,
                wide,
                still_only,
            } => self.start_artist_motion(request, artist, wide, still_only, out),
            AppleRequest::CancelArtistMotion => {
                self.art.store.begin_motion();
            }
            AppleRequest::Mix { request, artist } => {
                if self.mix.is_some() {
                    out.push(WorkerOut::Log("apple mix not started: busy".into()));
                    out.push(WorkerOut::Event(AppleEvent::MixFailed {
                        request,
                        failure: AppleMixFailure::AppleBusy,
                    }));
                } else {
                    let started = Instant::now();
                    self.mix = Some(MixJob {
                        request,
                        deadline: started + MIX_BUDGET,
                        seed_songs: Vec::new(),
                        similar: VecDeque::new(),
                        bands: Vec::new(),
                    });
                    self.with_storefront(
                        AfterStorefront::Mix {
                            request,
                            artist,
                            started,
                        },
                        out,
                    );
                }
            }
            AppleRequest::Station { request, station } => {
                self.start_station(request, &station, out);
            }
            AppleRequest::Favorite { request, song } => {
                self.queue_write(request, Write::Favorite(song), out);
            }
            AppleRequest::LibraryWrite { request, write } => {
                self.library_write(request, write, out);
            }
            AppleRequest::Lyrics { entry, song } => self.song_lyrics(entry, song),
            AppleRequest::CancelLyrics => self.lyrics.cancel(),
            AppleRequest::HiResArt { request, path } => self.hires_art(request, path, out),
            AppleRequest::QueueArt { account, rows } => {
                let now = self.now();
                let replay = (self.art_account != Some(account)).then_some(PageArtReplay::All);
                self.art_account = Some(account);
                self.art_rows = rows.into_iter().map(|row| (row, None)).collect();
                self.art_rows_due = true;
                // A song that rested gets quick tries again with a queue change.
                self.art_lookup_failed
                    .retain(|_, (tries, at)| *tries < ART_LOOKUP_TRIES || now < *at);
                self.drive_art_demand(replay, out);
            }
            AppleRequest::ArtDemand(demand) => self.art_demand(demand, out),
            AppleRequest::ArtMiss(miss) => self.art_miss(miss, out),
            AppleRequest::PreviewPicture { address } => self.preview_picture(address, out),
            AppleRequest::ListenLookup { lookup, song } => {
                self.with_storefront(AfterStorefront::ListenLookup(lookup, song), out);
            }
            AppleRequest::ListenFind { lookup, isrc, term } => {
                self.with_storefront(AfterStorefront::ListenFind(lookup, isrc, term), out);
            }
        }
    }

    fn engine_out(&mut self, engine_out: Vec<EngineOut>, out: &mut Vec<WorkerOut>) {
        for item in engine_out {
            match item {
                EngineOut::Event(event) => {
                    // After an expired authorization the next sign-in reads the evidence again, so the router can
                    // confirm the same account and resume.
                    if event == AppleEvent::Account(AppleAccount::Expired) {
                        // Definitive authorization loss: the account generation rises and every read of the old
                        // authorization (evidence, searches, artist pages, lookups, browse state) is retired.
                        self.forget_account_work();
                        self.signed_in = false;
                        self.invalidate_browse(AppleBrowseFailure::Expired, out);
                    }
                    out.push(WorkerOut::Event(event));
                }
                EngineOut::Log(line) => out.push(WorkerOut::Log(line.into())),
                EngineOut::Failure {
                    code,
                    played,
                    again,
                } => {
                    let when = if played { "while" } else { "before" };
                    let then = if again { ", loading it once more" } else { "" };
                    out.push(WorkerOut::Log(format!(
                        "apple playback failure code {code}, {when} it played{then}"
                    )));
                }
                EngineOut::Lookup { rev, items } => {
                    self.with_storefront(
                        AfterStorefront::Lookup(self.account_gen, rev, items),
                        out,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
