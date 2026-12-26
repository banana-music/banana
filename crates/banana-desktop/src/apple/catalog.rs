//! Apple Music requests through the helper: storefront, song search, song lookup and the typed Home/Library browse
//! reads (recommendations, history, library songs, albums, artists, playlists, tracks, genres and charts).
//!
//! A request is an `apiRequest` command on the helper link. The helper answers with an `apiResult` (or an `error`) event whose
//! `replyTo` is the id the link returned for the command, and that id is how a reply finds its request. Nothing else
//! identifies one: a reply with an id nobody waits for (a request that timed out, a stray event) is dropped.
//!
//! * **At most [`MAX_IN_FLIGHT`] requests wait at once.** The fifth call fails at once with [`CatalogError::TooManyInFlight`];
//!   nothing is queued and nothing is sent.
//! * **Each request has [`REQUEST_TIMEOUT`].** A request the helper never answers ends with [`CatalogError::Timeout`] and frees
//!   its slot; its reply, if one comes later, is ignored.
//! * **Every way a request can fail is a typed [`CatalogError`]:** a command the supervisor dropped (not ready, unwritable,
//!   busy), the helper's own refusals (`response-filtered`, `request-blocked`, `response-too-large`, `busy`, rate limits), an
//!   HTTP status, a timeout and a response the parser rejects.
//! * **One dedicated thread drains the link's notices.** It sleeps until one comes or a request times out, and
//!   routes each `apiResult` to its waiting request. Every other notice goes unchanged to the `forward` callback, so the owner
//!   of the link still sees status, player and error events.
//! * **Only approved reads exist.** The legacy builders make `/v1/me/storefront`, the library fingerprint and
//!   `/v1/catalog/<storefront>/search`, `/songs`, `/songs/<id>` and `/artists/<id>`. The browse builders send a typed [`BrowseRequest`] and
//!   the helper constructs its closed path and query. Both refuse a storefront, id or language tag that is not valid.
//! * **The writes are [`Catalog::favorite`], [`Catalog::unfavorite`], [`Catalog::add_to_playlist`],
//!   [`Catalog::remove_from_playlist`], [`Catalog::rename_playlist`], [`Catalog::delete_playlist`],
//!   [`Catalog::reorder_playlist`], [`Catalog::new_playlist`]
//!   and [`Catalog::save_to_library`].** Each is a command of its own, sent for a click, and nothing here sends one a second
//!   time.
//!
//! The catalog owns the link. Dropping the catalog fails every waiting request with [`CatalogError::Stopped`] and drops the
//! link at once. The drain thread ends when it wakes up next.

use banana_api::apple_json::{
    self, AppleArtist, AppleJsonError, AppleSimilarArtist, BrowsePage, GenresPage,
    LibraryAlbumsPage, LibraryArtistsPage, LibraryPlaylistDetails, LibraryPlaylistsPage,
    LibrarySongsPage, PlaylistEntry, PlaylistOrderPage, RecommendationsPage, SearchPage, SongList,
    TrackPage, is_catalog_song_id, is_storefront_code,
};
use banana_apple::machine::Status;
use banana_apple::protocol::{
    ApiResult, BrowseRequest, Command, ErrorCode, Event, FavoriteKind, LibraryKind, PageRequest,
    ParamValue,
};
use banana_apple::supervisor::{CommandError, DropReason, Handle, Notice};
use banana_core::ids::{CatalogId, LibraryId, SourceId, StorefrontId};
use banana_core::lyrics::LyricsText;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Requests that may wait on the helper at once.
pub const MAX_IN_FLIGHT: usize = 4;
/// How long one request may wait for its answer.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// Largest page the search endpoint gives.
pub const MAX_SEARCH_LIMIT: u8 = 25;
/// Longest search term, in bytes. The helper's own limit for a request parameter.
pub const MAX_TERM_BYTES: usize = 256;
/// Most ids in one lookup. The helper's 256 byte parameter limit may refuse a list of long ids sooner.
pub const MAX_LOOKUP_IDS: usize = 20;
/// The longest the drain thread sleeps on a quiet link. A notice wakes it at once, and so does the end of the link.
const DRAIN_WAIT: Duration = Duration::from_secs(1);

/// The views of the core artist read, of the smaller fallback and of the optional read (Apple's `views` parameter).
const ARTIST_CORE_VIEWS: &str = "top-songs,full-albums";
const ARTIST_SONG_VIEWS: &str = "top-songs";
const ARTIST_EXTRA_VIEWS: &str = "latest-release,similar-artists";

/// The limits a catalog runs with. A value can only tighten [`MAX_IN_FLIGHT`] and [`REQUEST_TIMEOUT`], never loosen them, so a
/// test can use a short timeout and production cannot be configured past the rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CatalogConfig {
    pub max_in_flight: usize,
    pub timeout: Duration,
}

impl Default for CatalogConfig {
    fn default() -> Self {
        Self {
            max_in_flight: MAX_IN_FLIGHT,
            timeout: REQUEST_TIMEOUT,
        }
    }
}

impl CatalogConfig {
    pub(crate) fn clamped(self) -> Self {
        Self {
            max_in_flight: self.max_in_flight.clamp(1, MAX_IN_FLIGHT),
            timeout: self.timeout.min(REQUEST_TIMEOUT),
        }
    }
}

/// Why a catalog request did not give a result. The text carries no request or response content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatalogError {
    /// Refused before anything was sent: a storefront, id, term or limit the helper would not take.
    InvalidRequest,
    /// [`MAX_IN_FLIGHT`] requests are already waiting. Nothing was sent.
    TooManyInFlight,
    /// The supervisor dropped the command: the helper is not configured and healthy right now.
    NotReady,
    /// The supervisor dropped the command: the write queue to the helper is full or closed.
    Unwritable,
    /// The helper or the supervisor reported too many commands waiting. Never retried here.
    Busy,
    /// No answer within the request timeout.
    Timeout,
    /// The catalog or its link has stopped.
    Stopped,
    /// The helper withheld the answer because it looked like it carried a credential.
    ResponseFiltered,
    /// The answer was larger than the helper passes on.
    ResponseTooLarge,
    /// The helper refused the request's path or its network target.
    RequestBlocked,
    RateLimited,
    Unauthorized,
    Forbidden,
    NotFound,
    /// An HTTP 5xx answer.
    Server,
    /// Any other HTTP 4xx answer, with its status.
    Status(u16),
    /// The request failed without a more specific reason.
    Failed,
    /// The helper answered with an error code that has no entry above.
    Helper(ErrorCode),
    /// The answer arrived but is not a response the parser accepts.
    Decode,
}

impl fmt::Display for CatalogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidRequest => "the request is not valid",
            Self::TooManyInFlight => "too many catalog requests are waiting",
            Self::NotReady => "the Apple Music helper is not ready",
            Self::Unwritable => "the Apple Music helper cannot take commands right now",
            Self::Busy => "the Apple Music helper is busy",
            Self::Timeout => "the Apple Music helper did not answer in time",
            Self::Stopped => "the Apple Music catalog has stopped",
            Self::ResponseFiltered => "the answer was withheld by the helper",
            Self::ResponseTooLarge => "the answer was too large",
            Self::RequestBlocked => "the helper blocked the request",
            Self::RateLimited => "Apple Music is rate limiting requests",
            Self::Unauthorized => "Apple Music did not authorise the request",
            Self::Forbidden => "Apple Music refused the request",
            Self::NotFound => "Apple Music has no such item",
            Self::Server => "Apple Music had a server error",
            Self::Status(_) => "Apple Music refused the request",
            Self::Failed => "the request failed",
            Self::Helper(_) => "the helper reported an error",
            Self::Decode => "the answer could not be decoded",
        })
    }
}

impl std::error::Error for CatalogError {}

/// What the catalog needs from the helper connection. The real one is the supervisor's [`Handle`]; tests use a link to the fake
/// helper process.
pub trait HelperLink: Send + 'static {
    /// Queues a command and returns the id the helper will echo as `replyTo`.
    fn send(&self, command: &Command) -> Result<u32, CommandError>;
    /// The link's notices, for the one thread that reads them. Asked for once.
    fn notices(&mut self) -> Box<dyn Notices>;
}

/// The receiving end of a link.
pub trait Notices: Send {
    /// The next notice. Waits up to `wait` for one.
    fn next(&mut self, wait: Duration) -> LinkRecv;
}

impl Notices for Receiver<Notice> {
    fn next(&mut self, wait: Duration) -> LinkRecv {
        match self.recv_timeout(wait) {
            Ok(notice) => LinkRecv::Notice(notice),
            Err(RecvTimeoutError::Timeout) => LinkRecv::Empty,
            Err(RecvTimeoutError::Disconnected) => LinkRecv::Closed,
        }
    }
}

/// The notices of a test link that can only be looked at.
#[cfg(test)]
pub(crate) struct Polled<F>(pub(crate) F);

#[cfg(test)]
impl<F: FnMut() -> LinkRecv + Send> Notices for Polled<F> {
    fn next(&mut self, wait: Duration) -> LinkRecv {
        let end = Instant::now() + wait;
        loop {
            match (self.0)() {
                LinkRecv::Empty if Instant::now() < end => {
                    std::thread::sleep(Duration::from_millis(1));
                }
                looked => return looked,
            }
        }
    }
}

/// One look at a link's notices.
#[derive(Debug)]
pub enum LinkRecv {
    Notice(Notice),
    Empty,
    /// The link has ended: no notice will ever come again.
    Closed,
}

impl HelperLink for Handle {
    fn send(&self, command: &Command) -> Result<u32, CommandError> {
        Handle::send(self, command)
    }

    fn notices(&mut self) -> Box<dyn Notices> {
        Box::new(self.take_notices())
    }
}

/// Finishes one waiting request, given the helper's answer data or the reason there is none.
type Complete = Box<dyn for<'a> FnOnce(Result<&'a Value, CatalogError>) + Send>;

struct Waiter {
    deadline: Instant,
    complete: Complete,
}

/// How many ids of timed out requests are remembered, so that a late `error` or `dropped` for one of them is recognised.
const RECENTLY_EXPIRED: usize = 64;

#[derive(Default)]
struct State {
    pending: HashMap<u32, Waiter>,
    /// Ids of the most recent requests that timed out, oldest first. A late correlated notice for one of them is the end of
    /// that request, not news for the owner of the link.
    recently_expired: VecDeque<u32>,
    closed: bool,
}

impl State {
    fn remember_expired(&mut self, id: u32) {
        if self.recently_expired.len() >= RECENTLY_EXPIRED {
            self.recently_expired.pop_front();
        }
        self.recently_expired.push_back(id);
    }

    /// Forgets `id` and says whether it was a remembered expired request.
    fn take_expired(&mut self, id: u32) -> bool {
        match self.recently_expired.iter().position(|e| *e == id) {
            Some(at) => {
                self.recently_expired.remove(at);
                true
            }
            None => false,
        }
    }
}

struct Shared {
    /// `None` once the catalog is dropped.
    link: Mutex<Option<Box<dyn HelperLink>>>,
    state: Mutex<State>,
    stop: AtomicBool,
    config: CatalogConfig,
    /// Called after a request has got its result, so whoever polls the [`Pending`]s can look at once.
    answered: Arc<dyn Fn() + Send + Sync>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A request that has been sent. Resolves once, with the result or the reason there is none, never later than the request
/// timeout after it was sent.
#[must_use = "a request that is never waited for still holds one of the in-flight slots until it is answered or times out"]
pub struct Pending<T> {
    rx: Receiver<Result<T, CatalogError>>,
}

impl<T> fmt::Debug for Pending<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pending").finish_non_exhaustive()
    }
}

impl<T> Pending<T> {
    /// Blocks until the request resolves.
    pub fn wait(self) -> Result<T, CatalogError> {
        self.rx.recv().unwrap_or(Err(CatalogError::Stopped))
    }

    /// The result if there is one yet. Once it returns `Some`, the request is done: do not call it again.
    pub fn try_result(&self) -> Option<Result<T, CatalogError>> {
        match self.rx.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(CatalogError::Stopped)),
        }
    }
}

/// The catalog client: a link to the helper and the thread that drains it.
pub struct Catalog {
    shared: Arc<Shared>,
}

impl fmt::Debug for Catalog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Catalog")
            .field("in_flight", &self.in_flight())
            .finish_non_exhaustive()
    }
}

impl Catalog {
    /// Starts the drain thread on `link`. `forward` receives every notice that is not the answer to a catalog request, in
    /// order, on the drain thread: keep it short, or hand the notice on. `answered` is called each time a request has
    /// got its result, also on the drain thread.
    pub fn new(
        link: impl HelperLink,
        forward: impl FnMut(Notice) + Send + 'static,
        answered: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, CatalogError> {
        Self::with_config(link, forward, answered, CatalogConfig::default())
    }

    /// As [`Catalog::new`], with tighter limits (see [`CatalogConfig`]).
    pub fn with_config(
        mut link: impl HelperLink,
        forward: impl FnMut(Notice) + Send + 'static,
        answered: impl Fn() + Send + Sync + 'static,
        config: CatalogConfig,
    ) -> Result<Self, CatalogError> {
        let notices = link.notices();
        let shared = Arc::new(Shared {
            link: Mutex::new(Some(Box::new(link))),
            state: Mutex::new(State::default()),
            stop: AtomicBool::new(false),
            config: config.clamped(),
            answered: Arc::new(answered),
        });
        let worker = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("apple-catalog".into())
            .spawn(move || worker.drain(notices, forward))
            .map_err(|_| CatalogError::Stopped)?;
        Ok(Self { shared })
    }

    /// How many requests are waiting for an answer.
    pub fn in_flight(&self) -> usize {
        lock(&self.shared.state).pending.len()
    }

    /// The account's storefront (`GET /v1/me/storefront`).
    pub fn storefront(&self) -> Result<Pending<StorefrontId>, CatalogError> {
        self.submit(
            "/v1/me/storefront".to_owned(),
            BTreeMap::new(),
            apple_json::parse_storefront,
        )
    }

    /// The account fingerprint of the listener's library (`GET /v1/me/library/songs`, the first songs only).
    pub fn library_fingerprint(&self) -> Result<Pending<Option<String>>, CatalogError> {
        let params = BTreeMap::from([(
            "limit".to_owned(),
            ParamValue::Number(banana_api::FINGERPRINT_SONGS as f64),
        )]);
        self.submit(
            "/v1/me/library/songs".to_owned(),
            params,
            apple_json::parse_library_fingerprint,
        )
    }

    /// One page of song search results (`GET /v1/catalog/<storefront>/search?types=songs`). `limit` is 1 to
    /// [`MAX_SEARCH_LIMIT`]; `offset` pages through the results.
    pub fn search_songs(
        &self,
        storefront: &StorefrontId,
        term: &str,
        limit: u8,
        offset: u32,
    ) -> Result<Pending<SongList>, CatalogError> {
        let term = term.trim();
        if term.is_empty()
            || term.len() > MAX_TERM_BYTES
            || term.chars().any(char::is_control)
            || !(1..=MAX_SEARCH_LIMIT).contains(&limit)
        {
            return Err(CatalogError::InvalidRequest);
        }
        let path = catalog_path(storefront, "search")?;
        let params = BTreeMap::from([
            ("types".to_owned(), ParamValue::Text("songs".to_owned())),
            ("term".to_owned(), ParamValue::Text(term.to_owned())),
            ("limit".to_owned(), ParamValue::Number(f64::from(limit))),
            ("offset".to_owned(), ParamValue::Number(f64::from(offset))),
        ]);
        self.submit(path, params, apple_json::parse_search_songs)
    }

    /// One catalog search across songs, artists, albums and playlists
    /// (`GET /v1/catalog/<storefront>/search?types=songs,artists,albums,playlists`). `limit` (1 to [`MAX_SEARCH_LIMIT`])
    /// applies to each kind. The same term rules as [`Catalog::search_songs`].
    pub fn search_catalog(
        &self,
        storefront: &StorefrontId,
        term: &str,
        limit: u8,
    ) -> Result<Pending<SearchPage>, CatalogError> {
        let term = term.trim();
        if term.is_empty()
            || term.len() > MAX_TERM_BYTES
            || term.chars().any(char::is_control)
            || !(1..=MAX_SEARCH_LIMIT).contains(&limit)
        {
            return Err(CatalogError::InvalidRequest);
        }
        let path = catalog_path(storefront, "search")?;
        let params = BTreeMap::from([
            (
                "types".to_owned(),
                ParamValue::Text(apple_json::SEARCH_TYPES.to_owned()),
            ),
            ("term".to_owned(), ParamValue::Text(term.to_owned())),
            ("limit".to_owned(), ParamValue::Number(f64::from(limit))),
            // The line of the lyrics a song matched, in the same answer. The helper asks again without it when Apple
            // refuses it.
            (
                "with".to_owned(),
                ParamValue::Text("lyricHighlights,lyrics".to_owned()),
            ),
        ]);
        self.submit(path, params, apple_json::parse_search_all)
    }

    /// Several songs by catalog id (`GET /v1/catalog/<storefront>/songs?ids=...`). A song the storefront does not have is
    /// simply missing from the answer.
    pub fn songs(
        &self,
        storefront: &StorefrontId,
        ids: &[CatalogId],
    ) -> Result<Pending<SongList>, CatalogError> {
        self.songs_by_id(storefront, ids, false)
    }

    /// The songs Apple offers in this storefront for a catalog id, also for one that its catalog no longer has
    /// (`GET /v1/catalog/<storefront>/songs?filter[equivalents]=<id>`). One of them may be another version of the song.
    pub fn equivalents(
        &self,
        storefront: &StorefrontId,
        id: &CatalogId,
    ) -> Result<Pending<SongList>, CatalogError> {
        if !is_catalog_song_id(id.as_str()) {
            return Err(CatalogError::InvalidRequest);
        }
        let path = catalog_path(storefront, "songs")?;
        let params = BTreeMap::from([(
            "filter[equivalents]".to_owned(),
            ParamValue::Text(id.as_str().to_owned()),
        )]);
        self.submit(path, params, apple_json::parse_songs)
    }

    /// The songs of one recording in this storefront, by its ISRC (`GET /v1/catalog/<storefront>/songs?filter[isrc]=<code>`):
    /// often the same recording on an album, a single and a compilation. `code` must be twelve upper-case letters and
    /// digits.
    pub fn songs_by_isrc(
        &self,
        storefront: &StorefrontId,
        code: &str,
    ) -> Result<Pending<SongList>, CatalogError> {
        if code.len() != 12
            || !code
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        {
            return Err(CatalogError::InvalidRequest);
        }
        let path = catalog_path(storefront, "songs")?;
        let params =
            BTreeMap::from([("filter[isrc]".to_owned(), ParamValue::Text(code.to_owned()))]);
        self.submit(path, params, apple_json::parse_songs)
    }

    /// Like [`Catalog::songs`], asking Apple to include each song's artists, so the answer names them (`artist` of every
    /// song). Used to learn the artist of search results.
    pub fn songs_with_artists(
        &self,
        storefront: &StorefrontId,
        ids: &[CatalogId],
    ) -> Result<Pending<SongList>, CatalogError> {
        self.songs_by_id(storefront, ids, true)
    }

    /// The lyrics of one catalog song, or `None` when Apple has none that Banana can read. Apple does not document this read.
    pub fn song_lyrics(
        &self,
        storefront: &StorefrontId,
        song: &CatalogId,
    ) -> Result<Pending<Option<LyricsText>>, CatalogError> {
        storefront_code(storefront)?;
        self.submit_command(
            Command::SongLyrics {
                storefront: storefront.as_str().to_owned(),
                id: song.as_str().to_owned(),
            },
            |data| {
                Ok(data
                    .get("ttml")
                    .and_then(Value::as_str)
                    .and_then(banana_core::ttml::parse))
            },
        )
    }

    /// The next songs of a station. Apple counts them as handed out, so this is only asked for songs that will be queued, and
    /// never a second time after a failure.
    pub fn station_tracks(&self, station: &SourceId) -> Result<Pending<SongList>, CatalogError> {
        self.submit_command(
            Command::StationTracks {
                id: station.as_str().to_owned(),
            },
            apple_json::parse_songs,
        )
    }

    /// The name and picture of several artists (`GET /v1/catalog/<storefront>/artists?ids=...`). An id that is no artist of
    /// the storefront is missing from the answer.
    pub fn artists(
        &self,
        storefront: &StorefrontId,
        ids: &[CatalogId],
    ) -> Result<Pending<Vec<AppleSimilarArtist>>, CatalogError> {
        if ids.is_empty()
            || ids.len() > MAX_LOOKUP_IDS
            || !ids.iter().all(|id| is_catalog_song_id(id.as_str()))
        {
            return Err(CatalogError::InvalidRequest);
        }
        let joined = ids
            .iter()
            .map(CatalogId::as_str)
            .collect::<Vec<_>>()
            .join(",");
        let path = catalog_path(storefront, "artists")?;
        let params = BTreeMap::from([("ids".to_owned(), ParamValue::Text(joined))]);
        self.submit(path, params, apple_json::parse_artists)
    }

    /// Adds one song to the listener's Apple Music favorites (`POST /v1/me/favorites`). Only ever for a click on a heart.
    /// Success means that Apple took the request; it leaves out a song it cannot add without saying so. A
    /// [`CatalogError::Timeout`] does not mean that Apple did not do it: see [`Catalog::song_in_favorites`].
    pub fn favorite_song(&self, song: &CatalogId) -> Result<Pending<()>, CatalogError> {
        self.favorite(FavoriteKind::Song, song)
    }

    /// Adds one catalog item to the listener's Apple Music favorites. Adding one that is there already changes nothing.
    pub fn favorite(
        &self,
        kind: FavoriteKind,
        id: &CatalogId,
    ) -> Result<Pending<()>, CatalogError> {
        self.submit_command(
            Command::FavoriteAdd {
                kind,
                id: id.as_str().to_owned(),
            },
            |_| Ok(()),
        )
    }

    /// Takes one catalog item out of the listener's Apple Music favorites (`DELETE /v1/me/favorites`). Only ever for a click
    /// on Unlike, Unfollow or the like. Apple does not document this request.
    pub fn unfavorite(
        &self,
        kind: FavoriteKind,
        id: &CatalogId,
    ) -> Result<Pending<()>, CatalogError> {
        self.submit_command(
            Command::FavoriteRemove {
                kind,
                id: id.as_str().to_owned(),
            },
            |_| Ok(()),
        )
    }

    /// Adds songs to the end of a library playlist. After a [`CatalogError::Timeout`] the playlist's own songs tell whether
    /// Apple did it.
    pub fn add_to_playlist(
        &self,
        playlist: &LibraryId,
        songs: &[CatalogId],
    ) -> Result<Pending<()>, CatalogError> {
        self.submit_command(
            Command::PlaylistAdd {
                id: playlist.as_str().to_owned(),
                songs: ids_text(songs),
            },
            |_| Ok(()),
        )
    }

    /// Makes a library playlist with these songs, or an empty one.
    pub fn new_playlist(
        &self,
        name: &str,
        songs: &[CatalogId],
    ) -> Result<Pending<()>, CatalogError> {
        self.submit_command(
            Command::PlaylistCreate {
                name: name.to_owned(),
                songs: ids_text(songs),
            },
            |_| Ok(()),
        )
    }

    /// What a library playlist holds beside its name (`GET /v1/me/library/playlists/<id>`).
    pub fn library_playlist_details(
        &self,
        playlist: &LibraryId,
    ) -> Result<Pending<LibraryPlaylistDetails>, CatalogError> {
        let id = playlist.as_str().to_owned();
        if !apple_json::is_apple_resource_id(&id) {
            return Err(CatalogError::InvalidRequest);
        }
        let path = format!("/v1/me/library/playlists/{id}");
        self.submit(path, BTreeMap::new(), move |value| {
            apple_json::parse_library_playlist_details(value, &id)
        })
    }

    /// Takes every copy of one song out of a library playlist. Apple does not document this request or the next two.
    pub fn remove_from_playlist(
        &self,
        playlist: &LibraryId,
        song: &LibraryId,
    ) -> Result<Pending<()>, CatalogError> {
        self.submit_command(
            Command::PlaylistRemoveSong {
                id: playlist.as_str().to_owned(),
                song: song.as_str().to_owned(),
            },
            |_| Ok(()),
        )
    }

    /// Renames a library playlist. `details` were just read from Apple and go back unchanged.
    pub fn rename_playlist(
        &self,
        playlist: &LibraryId,
        name: &str,
        details: LibraryPlaylistDetails,
    ) -> Result<Pending<()>, CatalogError> {
        self.submit_command(
            Command::PlaylistRename {
                id: playlist.as_str().to_owned(),
                name: name.to_owned(),
                description: details.description,
                is_public: details.is_public,
            },
            |_| Ok(()),
        )
    }

    /// Deletes a library playlist for good.
    pub fn delete_playlist(&self, playlist: &LibraryId) -> Result<Pending<()>, CatalogError> {
        self.submit_command(
            Command::PlaylistDelete {
                id: playlist.as_str().to_owned(),
            },
            |_| Ok(()),
        )
    }

    /// One page of everything a library playlist holds, for sending it back in another order.
    pub fn library_playlist_order(
        &self,
        playlist: &LibraryId,
        offset: u32,
    ) -> Result<Pending<PlaylistOrderPage>, CatalogError> {
        let limit = apple_json::TRACKS_MAX_LIMIT;
        let page = page_request(limit, limit, offset, None)?;
        resource_id(playlist.as_str())?;
        let id = playlist.as_str().to_owned();
        let request = BrowseRequest::LibraryPlaylistTracks {
            id: id.clone(),
            page,
        };
        self.submit_command(Command::BrowseRequest { request }, move |value| {
            apple_json::parse_library_playlist_order(value, &id, limit, offset)
        })
    }

    /// Gives a library playlist a new order. Apple does not document this request either. It replaces the whole list, so
    /// `entries` must be everything the playlist holds, as just read.
    pub fn reorder_playlist(
        &self,
        playlist: &LibraryId,
        entries: &[PlaylistEntry],
    ) -> Result<Pending<()>, CatalogError> {
        let videos = entries.iter().enumerate().filter(|(_, entry)| entry.video);
        self.submit_command(
            Command::PlaylistReorder {
                id: playlist.as_str().to_owned(),
                videos: videos.map(|(at, _)| at).collect(),
                entries: entries
                    .iter()
                    .map(|entry| entry.library_id.as_str().to_owned())
                    .collect(),
            },
            |_| Ok(()),
        )
    }

    /// Saves catalog songs or albums to the listener's library. Apple keeps one that is there already as it is.
    pub fn save_to_library(
        &self,
        kind: LibraryKind,
        ids: &[CatalogId],
    ) -> Result<Pending<()>, CatalogError> {
        self.submit_command(
            Command::LibraryAdd {
                kind,
                ids: ids_text(ids),
            },
            |_| Ok(()),
        )
    }

    /// Whether the song is in the listener's Apple Music favorites. `None` when Apple's answer does not say.
    pub fn song_in_favorites(
        &self,
        storefront: &StorefrontId,
        song: &CatalogId,
    ) -> Result<Pending<Option<bool>>, CatalogError> {
        if !is_catalog_song_id(song.as_str()) {
            return Err(CatalogError::InvalidRequest);
        }
        let path = catalog_path(storefront, "songs")?;
        let id = song.as_str().to_owned();
        let params = BTreeMap::from([
            ("ids".to_owned(), ParamValue::Text(id.clone())),
            (
                "extend".to_owned(),
                ParamValue::Text("inFavorites".to_owned()),
            ),
        ]);
        self.submit(path, params, move |value| {
            Ok(apple_json::in_favorites(value, &id))
        })
    }

    fn songs_by_id(
        &self,
        storefront: &StorefrontId,
        ids: &[CatalogId],
        with_artists: bool,
    ) -> Result<Pending<SongList>, CatalogError> {
        if ids.is_empty()
            || ids.len() > MAX_LOOKUP_IDS
            || !ids.iter().all(|id| is_catalog_song_id(id.as_str()))
        {
            return Err(CatalogError::InvalidRequest);
        }
        let joined = ids
            .iter()
            .map(CatalogId::as_str)
            .collect::<Vec<_>>()
            .join(",");
        let path = catalog_path(storefront, "songs")?;
        let mut params = BTreeMap::from([("ids".to_owned(), ParamValue::Text(joined))]);
        if with_artists {
            params.insert("include".to_owned(), ParamValue::Text("artists".to_owned()));
        }
        self.submit(path, params, apple_json::parse_songs)
    }

    /// An artist with the core of its page: top songs and full albums
    /// (`GET /v1/catalog/<storefront>/artists/<id>?views=top-songs,full-albums`).
    pub fn artist(
        &self,
        storefront: &StorefrontId,
        id: &CatalogId,
    ) -> Result<Pending<AppleArtist>, CatalogError> {
        self.artist_read(storefront, id, ARTIST_CORE_VIEWS, None)
    }

    /// Only the top songs of an artist: the smaller read to fall back to when the core read is too large for the helper.
    pub fn artist_songs_only(
        &self,
        storefront: &StorefrontId,
        id: &CatalogId,
    ) -> Result<Pending<AppleArtist>, CatalogError> {
        self.artist_read(storefront, id, ARTIST_SONG_VIEWS, None)
    }

    /// The optional views of an artist page: the latest release and the similar artists. A separate read, so a large answer
    /// here never costs the core page.
    pub fn artist_extras(
        &self,
        storefront: &StorefrontId,
        id: &CatalogId,
    ) -> Result<Pending<AppleArtist>, CatalogError> {
        // The editorial extension is optional: the pipeline parses its fields when Apple returns them and keeps
        // ordinary artwork/name when Apple withholds or omits them.
        self.artist_read(
            storefront,
            id,
            ARTIST_EXTRA_VIEWS,
            Some("editorialArtwork,editorialVideo"),
        )
    }

    /// The same optional views without the editorial extension: the fallback when Apple refuses it, so the latest release
    /// and similar artists still arrive while only the banner, wordmark and motion header stay absent.
    pub fn artist_extras_plain(
        &self,
        storefront: &StorefrontId,
        id: &CatalogId,
    ) -> Result<Pending<AppleArtist>, CatalogError> {
        self.artist_read(storefront, id, ARTIST_EXTRA_VIEWS, None)
    }

    fn artist_read(
        &self,
        storefront: &StorefrontId,
        id: &CatalogId,
        views: &str,
        extend: Option<&str>,
    ) -> Result<Pending<AppleArtist>, CatalogError> {
        if !is_catalog_song_id(id.as_str()) {
            return Err(CatalogError::InvalidRequest);
        }
        let path = catalog_path(storefront, &format!("artists/{}", id.as_str()))?;
        let mut params = BTreeMap::from([("views".to_owned(), ParamValue::Text(views.to_owned()))]);
        if let Some(extend) = extend {
            params.insert("extend".to_owned(), ParamValue::Text(extend.to_owned()));
        }
        // The answer must be the artist that was asked for: another artist's page is refused as a whole.
        let wanted = id.clone();
        self.submit(path, params, move |data| {
            let page = apple_json::parse_artist_page(data)?;
            if page.id == wanted {
                Ok(page)
            } else {
                Err(AppleJsonError::WrongShape)
            }
        })
    }

    /// One song by catalog id (`GET /v1/catalog/<storefront>/songs/<id>`).
    pub fn song(
        &self,
        storefront: &StorefrontId,
        id: &CatalogId,
    ) -> Result<Pending<SongList>, CatalogError> {
        if !is_catalog_song_id(id.as_str()) {
            return Err(CatalogError::InvalidRequest);
        }
        let path = catalog_path(storefront, &format!("songs/{}", id.as_str()))?;
        self.submit(path, BTreeMap::new(), apple_json::parse_songs)
    }

    // ---------- typed Home and Library reads (slice 1) ----------

    /// One page of personal recommendation groups (`GET /v1/me/recommendations`).
    pub fn recommendations(
        &self,
        limit: u8,
        offset: u32,
        language: Option<&str>,
    ) -> Result<Pending<RecommendationsPage>, CatalogError> {
        let language = language.map(str::to_owned);
        let page = page_request(
            limit,
            apple_json::RECOMMENDATIONS_LIMIT,
            offset,
            language.as_deref(),
        )?;
        let request = BrowseRequest::Recommendations(page);
        self.submit_command(Command::BrowseRequest { request }, move |value| {
            apple_json::parse_recommendations(value, limit, offset, language.as_deref())
        })
    }

    /// One page of a recommendation group's contents (`GET /v1/me/recommendations/<id>/contents`).
    pub fn recommendation_contents(
        &self,
        id: &SourceId,
        limit: u8,
        offset: u32,
        language: Option<&str>,
    ) -> Result<Pending<BrowsePage>, CatalogError> {
        let language = language.map(str::to_owned);
        let page = page_request(
            limit,
            apple_json::RECOMMENDATION_CONTENTS_LIMIT,
            offset,
            language.as_deref(),
        )?;
        resource_id(id.as_str())?;
        let request = BrowseRequest::RecommendationContents {
            id: id.as_str().to_owned(),
            page,
        };
        let id = id.as_str().to_owned();
        self.submit_command(Command::BrowseRequest { request }, move |value| {
            apple_json::parse_recommendation_contents(
                value,
                &id,
                limit,
                offset,
                language.as_deref(),
            )
        })
    }

    /// Recently played album and playlist containers (`GET /v1/me/recent/played`).
    pub fn recent_played(
        &self,
        limit: u8,
        offset: u32,
        language: Option<&str>,
    ) -> Result<Pending<BrowsePage>, CatalogError> {
        let language = language.map(str::to_owned);
        let page = page_request(
            limit,
            apple_json::RECENT_PLAYED_LIMIT,
            offset,
            language.as_deref(),
        )?;
        let request = BrowseRequest::RecentPlayed(page);
        self.submit_command(Command::BrowseRequest { request }, move |value| {
            apple_json::parse_recent_played(value, limit, offset, language.as_deref())
        })
    }

    /// Recently played songs and library songs (`GET /v1/me/recent/played/tracks`).
    pub fn recent_tracks(
        &self,
        limit: u8,
        offset: u32,
        language: Option<&str>,
    ) -> Result<Pending<TrackPage>, CatalogError> {
        let language = language.map(str::to_owned);
        let page = page_request(
            limit,
            apple_json::RECENT_TRACKS_MAX_LIMIT,
            offset,
            language.as_deref(),
        )?;
        let request = BrowseRequest::RecentTracks(page);
        self.submit_command(Command::BrowseRequest { request }, move |value| {
            apple_json::parse_recent_tracks(value, limit, offset, language.as_deref())
        })
    }

    /// Heavy rotation resources (`GET /v1/me/history/heavy-rotation`).
    pub fn heavy_rotation(
        &self,
        limit: u8,
        offset: u32,
        language: Option<&str>,
    ) -> Result<Pending<BrowsePage>, CatalogError> {
        let language = language.map(str::to_owned);
        let page = page_request(
            limit,
            apple_json::HEAVY_ROTATION_LIMIT,
            offset,
            language.as_deref(),
        )?;
        let request = BrowseRequest::HeavyRotation(page);
        self.submit_command(Command::BrowseRequest { request }, move |value| {
            apple_json::parse_heavy_rotation(value, limit, offset, language.as_deref())
        })
    }

    /// Recently added library items (`GET /v1/me/library/recently-added`).
    pub fn recently_added(
        &self,
        limit: u8,
        offset: u32,
        language: Option<&str>,
    ) -> Result<Pending<BrowsePage>, CatalogError> {
        let language = language.map(str::to_owned);
        let page = page_request(
            limit,
            apple_json::RECENTLY_ADDED_LIMIT,
            offset,
            language.as_deref(),
        )?;
        let request = BrowseRequest::RecentlyAdded(page);
        self.submit_command(Command::BrowseRequest { request }, move |value| {
            apple_json::parse_recently_added(value, limit, offset, language.as_deref())
        })
    }

    /// One page of library songs (`GET /v1/me/library/songs`), including upload-only rows.
    pub fn library_songs(
        &self,
        limit: u8,
        offset: u32,
        language: Option<&str>,
    ) -> Result<Pending<LibrarySongsPage>, CatalogError> {
        let language = language.map(str::to_owned);
        let page = page_request(
            limit,
            apple_json::LIBRARY_SONGS_LIMIT,
            offset,
            language.as_deref(),
        )?;
        let request = BrowseRequest::LibrarySongs(page);
        self.submit_command(Command::BrowseRequest { request }, move |value| {
            apple_json::parse_library_songs(value, limit, offset, language.as_deref())
        })
    }

    /// One page of library albums (`GET /v1/me/library/albums`).
    pub fn library_albums(
        &self,
        limit: u8,
        offset: u32,
        language: Option<&str>,
    ) -> Result<Pending<LibraryAlbumsPage>, CatalogError> {
        let language = language.map(str::to_owned);
        let page = page_request(
            limit,
            apple_json::LIBRARY_ALBUMS_LIMIT,
            offset,
            language.as_deref(),
        )?;
        let request = BrowseRequest::LibraryAlbums(page);
        self.submit_command(Command::BrowseRequest { request }, move |value| {
            apple_json::parse_library_albums(value, limit, offset, language.as_deref())
        })
    }

    /// One page of library artists (`GET /v1/me/library/artists`).
    pub fn library_artists(
        &self,
        limit: u8,
        offset: u32,
        language: Option<&str>,
    ) -> Result<Pending<LibraryArtistsPage>, CatalogError> {
        let language = language.map(str::to_owned);
        let page = page_request(
            limit,
            apple_json::LIBRARY_ARTISTS_LIMIT,
            offset,
            language.as_deref(),
        )?;
        let request = BrowseRequest::LibraryArtists(page);
        self.submit_command(Command::BrowseRequest { request }, move |value| {
            apple_json::parse_library_artists(value, limit, offset, language.as_deref())
        })
    }

    /// One page of library playlists (`GET /v1/me/library/playlists`).
    pub fn library_playlists(
        &self,
        limit: u8,
        offset: u32,
        language: Option<&str>,
    ) -> Result<Pending<LibraryPlaylistsPage>, CatalogError> {
        let language = language.map(str::to_owned);
        let page = page_request(
            limit,
            apple_json::LIBRARY_PLAYLISTS_LIMIT,
            offset,
            language.as_deref(),
        )?;
        let request = BrowseRequest::LibraryPlaylists(page);
        self.submit_command(Command::BrowseRequest { request }, move |value| {
            apple_json::parse_library_playlists(value, limit, offset, language.as_deref())
        })
    }

    /// One page of a library playlist's tracks (`GET /v1/me/library/playlists/<id>/tracks`).
    pub fn library_playlist_tracks(
        &self,
        playlist_id: &LibraryId,
        limit: u8,
        offset: u32,
        language: Option<&str>,
    ) -> Result<Pending<TrackPage>, CatalogError> {
        let language = language.map(str::to_owned);
        let page = page_request(
            limit,
            apple_json::TRACKS_MAX_LIMIT,
            offset,
            language.as_deref(),
        )?;
        resource_id(playlist_id.as_str())?;
        let request = BrowseRequest::LibraryPlaylistTracks {
            id: playlist_id.as_str().to_owned(),
            page,
        };
        let id = playlist_id.as_str().to_owned();
        self.submit_command(Command::BrowseRequest { request }, move |value| {
            apple_json::parse_library_playlist_tracks(
                value,
                &id,
                limit,
                offset,
                language.as_deref(),
            )
        })
    }

    /// One of the largest pages of a library playlist's tracks, for counting them.
    pub fn library_playlist_count(
        &self,
        playlist_id: &LibraryId,
        offset: u32,
    ) -> Result<Pending<TrackPage>, CatalogError> {
        let limit = apple_json::TRACKS_MAX_LIMIT;
        let page = page_request(limit, limit, offset, None)?;
        resource_id(playlist_id.as_str())?;
        let id = playlist_id.as_str().to_owned();
        let request = BrowseRequest::LibraryPlaylistTracks {
            id: id.clone(),
            page,
        };
        self.submit_command(Command::BrowseRequest { request }, move |value| {
            apple_json::parse_library_playlist_count(value, &id, limit, offset)
        })
    }

    /// One page of the songs in the account's Favorite Songs playlist.
    pub fn favorite_tracks(
        &self,
        limit: u8,
        offset: u32,
        language: Option<&str>,
    ) -> Result<Pending<TrackPage>, CatalogError> {
        let language = language.map(str::to_owned);
        let page = page_request(
            limit,
            apple_json::TRACKS_MAX_LIMIT,
            offset,
            language.as_deref(),
        )?;
        let request = BrowseRequest::FavoriteTracks(page);
        self.submit_command(Command::BrowseRequest { request }, move |value| {
            apple_json::parse_favorite_tracks(value, limit, offset, language.as_deref())
        })
    }

    /// One page of a library album's tracks (`GET /v1/me/library/albums/<id>/tracks`).
    pub fn library_album_tracks(
        &self,
        album_id: &LibraryId,
        limit: u8,
        offset: u32,
        language: Option<&str>,
    ) -> Result<Pending<TrackPage>, CatalogError> {
        let language = language.map(str::to_owned);
        let page = page_request(
            limit,
            apple_json::TRACKS_MAX_LIMIT,
            offset,
            language.as_deref(),
        )?;
        resource_id(album_id.as_str())?;
        let request = BrowseRequest::LibraryAlbumTracks {
            id: album_id.as_str().to_owned(),
            page,
        };
        let id = album_id.as_str().to_owned();
        self.submit_command(Command::BrowseRequest { request }, move |value| {
            apple_json::parse_library_album_tracks(value, &id, limit, offset, language.as_deref())
        })
    }

    /// One page of a library artist's albums (`GET /v1/me/library/artists/<id>/albums`).
    pub fn library_artist_albums(
        &self,
        artist_id: &LibraryId,
        limit: u8,
        offset: u32,
        language: Option<&str>,
    ) -> Result<Pending<LibraryAlbumsPage>, CatalogError> {
        let language = language.map(str::to_owned);
        let page = page_request(
            limit,
            apple_json::TRACKS_MAX_LIMIT,
            offset,
            language.as_deref(),
        )?;
        resource_id(artist_id.as_str())?;
        let request = BrowseRequest::LibraryArtistAlbums {
            id: artist_id.as_str().to_owned(),
            page,
        };
        let id = artist_id.as_str().to_owned();
        self.submit_command(Command::BrowseRequest { request }, move |value| {
            apple_json::parse_library_artist_albums(value, &id, limit, offset, language.as_deref())
        })
    }

    /// One page of albums credited to the catalog artist.
    pub fn catalog_artist_albums(
        &self,
        storefront: &StorefrontId,
        artist: &CatalogId,
        limit: u8,
        offset: u32,
    ) -> Result<Pending<apple_json::ArtistAlbumsPage>, CatalogError> {
        let page = page_request(limit, apple_json::TRACKS_MAX_LIMIT, offset, None)?;
        storefront_code(storefront)?;
        resource_id(artist.as_str())?;
        let storefront = storefront.as_str().to_owned();
        let id = artist.as_str().to_owned();
        let request = BrowseRequest::CatalogArtistAlbums {
            storefront: storefront.clone(),
            id: id.clone(),
            page,
        };
        self.submit_command(Command::BrowseRequest { request }, move |value| {
            apple_json::parse_artist_albums(value, &storefront, &id, limit, offset, None)
        })
    }

    /// One page of the catalog artist's singles and EPs.
    pub fn catalog_artist_singles(
        &self,
        storefront: &StorefrontId,
        artist: &CatalogId,
        limit: u8,
        offset: u32,
    ) -> Result<Pending<BrowsePage>, CatalogError> {
        page_request(limit, apple_json::TRACKS_MAX_LIMIT, offset, None)?;
        resource_id(artist.as_str())?;
        let (code, id) = (storefront.as_str().to_owned(), artist.as_str().to_owned());
        let path = catalog_path(storefront, &format!("artists/{id}/view/singles"))?;
        let mut params =
            BTreeMap::from([("limit".to_owned(), ParamValue::Number(f64::from(limit)))]);
        if offset > 0 {
            params.insert("offset".to_owned(), ParamValue::Number(f64::from(offset)));
        }
        self.submit(path, params, move |value| {
            apple_json::parse_artist_singles(value, &code, &id, limit, offset)
        })
    }

    /// One page of the albums by other artists that the catalog artist appears on.
    pub fn catalog_artist_appears_on(
        &self,
        storefront: &StorefrontId,
        artist: &CatalogId,
        limit: u8,
        offset: u32,
    ) -> Result<Pending<BrowsePage>, CatalogError> {
        page_request(limit, apple_json::TRACKS_MAX_LIMIT, offset, None)?;
        resource_id(artist.as_str())?;
        let (code, id) = (storefront.as_str().to_owned(), artist.as_str().to_owned());
        let path = catalog_path(storefront, &format!("artists/{id}/view/appears-on-albums"))?;
        let mut params =
            BTreeMap::from([("limit".to_owned(), ParamValue::Number(f64::from(limit)))]);
        if offset > 0 {
            params.insert("offset".to_owned(), ParamValue::Number(f64::from(offset)));
        }
        self.submit(path, params, move |value| {
            apple_json::parse_artist_appears_on(value, &code, &id, limit, offset)
        })
    }

    /// One page of a catalog album's tracks.
    pub fn catalog_album_tracks(
        &self,
        storefront: &StorefrontId,
        album_id: &SourceId,
        limit: u8,
        offset: u32,
        language: Option<&str>,
    ) -> Result<Pending<TrackPage>, CatalogError> {
        let language = language.map(str::to_owned);
        let page = page_request(
            limit,
            apple_json::TRACKS_MAX_LIMIT,
            offset,
            language.as_deref(),
        )?;
        storefront_code(storefront)?;
        resource_id(album_id.as_str())?;
        let request = BrowseRequest::CatalogAlbumTracks {
            storefront: storefront.as_str().to_owned(),
            id: album_id.as_str().to_owned(),
            page,
        };
        let (storefront, id) = (storefront.as_str().to_owned(), album_id.as_str().to_owned());
        self.submit_command(Command::BrowseRequest { request }, move |value| {
            apple_json::parse_catalog_album_tracks(
                value,
                &storefront,
                &id,
                limit,
                offset,
                language.as_deref(),
            )
        })
    }

    /// One page of a catalog playlist's tracks (`GET /v1/catalog/<storefront>/playlists/<id>/tracks`).
    pub fn catalog_playlist_tracks(
        &self,
        storefront: &StorefrontId,
        playlist_id: &SourceId,
        limit: u8,
        offset: u32,
        language: Option<&str>,
    ) -> Result<Pending<TrackPage>, CatalogError> {
        let language = language.map(str::to_owned);
        let page = page_request(
            limit,
            apple_json::TRACKS_MAX_LIMIT,
            offset,
            language.as_deref(),
        )?;
        storefront_code(storefront)?;
        resource_id(playlist_id.as_str())?;
        let request = BrowseRequest::CatalogPlaylistTracks {
            storefront: storefront.as_str().to_owned(),
            id: playlist_id.as_str().to_owned(),
            page,
        };
        let (storefront, id) = (
            storefront.as_str().to_owned(),
            playlist_id.as_str().to_owned(),
        );
        self.submit_command(Command::BrowseRequest { request }, move |value| {
            apple_json::parse_catalog_playlist_tracks(
                value,
                &storefront,
                &id,
                limit,
                offset,
                language.as_deref(),
            )
        })
    }

    /// One page of catalog genres for a storefront (`GET /v1/catalog/<storefront>/genres`).
    pub fn genres(
        &self,
        storefront: &StorefrontId,
        limit: u8,
        offset: u32,
        language: Option<&str>,
    ) -> Result<Pending<GenresPage>, CatalogError> {
        let language = language.map(str::to_owned);
        let page = page_request(limit, apple_json::GENRES_LIMIT, offset, language.as_deref())?;
        storefront_code(storefront)?;
        let request = BrowseRequest::Genres {
            storefront: storefront.as_str().to_owned(),
            page,
        };
        let storefront = storefront.as_str().to_owned();
        self.submit_command(Command::BrowseRequest { request }, move |value| {
            apple_json::parse_genres(value, &storefront, limit, offset, language.as_deref())
        })
    }

    /// One page of the most-played songs chart for a storefront, optionally in one genre
    /// (`GET /v1/catalog/<storefront>/charts?types=songs&chart=most-played`).
    pub fn charts(
        &self,
        storefront: &StorefrontId,
        genre: Option<&SourceId>,
        limit: u8,
        offset: u32,
        language: Option<&str>,
    ) -> Result<Pending<TrackPage>, CatalogError> {
        let language = language.map(str::to_owned);
        let page = page_request(
            limit,
            apple_json::CHARTS_MAX_LIMIT,
            offset,
            language.as_deref(),
        )?;
        storefront_code(storefront)?;
        if let Some(genre) = genre {
            resource_id(genre.as_str())?;
        }
        let genre = genre.map(|g| g.as_str().to_owned());
        let request = BrowseRequest::Charts {
            storefront: storefront.as_str().to_owned(),
            genre: genre.clone(),
            page,
        };
        let storefront = storefront.as_str().to_owned();
        self.submit_command(Command::BrowseRequest { request }, move |value| {
            apple_json::parse_charts(
                value,
                &storefront,
                genre.as_deref(),
                limit,
                offset,
                language.as_deref(),
            )
        })
    }

    fn submit<T: Send + 'static>(
        &self,
        path: String,
        params: BTreeMap<String, ParamValue>,
        parse: impl FnOnce(&Value) -> Result<T, AppleJsonError> + Send + 'static,
    ) -> Result<Pending<T>, CatalogError> {
        self.submit_command(Command::ApiRequest { path, params }, parse)
    }

    fn submit_command<T: Send + 'static>(
        &self,
        command: Command,
        parse: impl FnOnce(&Value) -> Result<T, AppleJsonError> + Send + 'static,
    ) -> Result<Pending<T>, CatalogError> {
        let (tx, rx): (SyncSender<Result<T, CatalogError>>, _) = mpsc::sync_channel(1);
        let answered = Arc::clone(&self.shared.answered);
        let complete: Complete = Box::new(move |outcome| {
            let result = outcome.and_then(|data| parse(data).map_err(|_| CatalogError::Decode));
            let _ = tx.try_send(result);
            answered();
        });
        // The state stays locked from the cap check until the request is registered, so the drain thread cannot see the
        // answer to a command before the catalog knows it is waiting for it.
        let mut state = lock(&self.shared.state);
        if state.closed {
            return Err(CatalogError::Stopped);
        }
        if state.pending.len() >= self.shared.config.max_in_flight {
            return Err(CatalogError::TooManyInFlight);
        }
        let id = lock(&self.shared.link)
            .as_ref()
            .ok_or(CatalogError::Stopped)?
            .send(&command)
            .map_err(|e| match e {
                CommandError::Stopped => CatalogError::Stopped,
                CommandError::Reserved | CommandError::Invalid(_) => CatalogError::InvalidRequest,
            })?;
        state.pending.insert(
            id,
            Waiter {
                deadline: Instant::now() + self.shared.config.timeout,
                complete,
            },
        );
        Ok(Pending { rx })
    }
}

impl Drop for Catalog {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        self.shared.close();
        // The link goes now, not when the drain thread wakes up: the helper ends with its last handle, and that wakes the
        // thread.
        let link = lock(&self.shared.link).take();
        drop(link);
    }
}

/// `/v1/catalog/<storefront>/<tail>`, or `InvalidRequest` when the storefront is not a two letter code.
fn catalog_path(storefront: &StorefrontId, tail: &str) -> Result<String, CatalogError> {
    storefront_code(storefront)?;
    Ok(format!("/v1/catalog/{}/{tail}", storefront.as_str()))
}

fn storefront_code(storefront: &StorefrontId) -> Result<(), CatalogError> {
    if is_storefront_code(storefront.as_str()) {
        Ok(())
    } else {
        Err(CatalogError::InvalidRequest)
    }
}

fn resource_id(id: &str) -> Result<(), CatalogError> {
    if apple_json::is_apple_resource_id(id) {
        Ok(())
    } else {
        Err(CatalogError::InvalidRequest)
    }
}

/// Checks a browse page request against one shape's limits before anything is sent.
fn page_request(
    limit: u8,
    max_limit: u8,
    offset: u32,
    language: Option<&str>,
) -> Result<PageRequest, CatalogError> {
    if !(1..=max_limit).contains(&limit)
        || offset > apple_json::MAX_BROWSE_OFFSET
        || language.is_some_and(|tag| !apple_json::is_language_tag(tag))
    {
        return Err(CatalogError::InvalidRequest);
    }
    Ok(PageRequest {
        limit,
        offset,
        language: language.map(str::to_owned),
    })
}

impl Shared {
    fn drain(&self, mut notices: Box<dyn Notices>, mut forward: impl FnMut(Notice)) {
        while !self.stop.load(Ordering::Acquire) {
            match notices.next(self.quiet_until(Instant::now())) {
                LinkRecv::Notice(notice) => self.route(notice, &mut forward),
                LinkRecv::Closed => {
                    self.close();
                    return;
                }
                LinkRecv::Empty => {}
            }
            self.expire(Instant::now());
        }
    }

    /// How long the drain thread may sleep: to the next deadline, and never longer than one request may take, so that a
    /// request sent while it sleeps still ends in time.
    fn quiet_until(&self, now: Instant) -> Duration {
        let state = lock(&self.state);
        let next = state.pending.values().map(|waiter| waiter.deadline).min();
        next.map_or(DRAIN_WAIT, |at| at.saturating_duration_since(now))
            .min(DRAIN_WAIT)
            .min(self.config.timeout)
    }

    fn route(&self, notice: Notice, forward: &mut impl FnMut(Notice)) {
        let answered = match &notice {
            Notice::Dropped { id, reason } => self.finish(*id, Err(drop_error(*reason))),
            Notice::Event(received) => match (received.reply_to, &received.event) {
                (Some(id), Event::ApiResult(result)) => {
                    // An answer nobody waits for any more (a timed out request) is dropped, not passed on.
                    self.finish(id, api_outcome(result));
                    true
                }
                (Some(id), Event::Error(error)) => self.finish(id, Err(error_code(error.code))),
                _ => false,
            },
            Notice::Status(status) => {
                // A helper goes to rest with nothing under way. What was asked for since then waits for it.
                if !matches!(status, Status::Ready | Status::Resting) {
                    self.helper_lost();
                }
                false
            }
            Notice::RestartSoon => false,
        };
        if !answered {
            forward(notice);
        }
    }

    /// Resolves the request waiting under `id` and says whether the notice belonged to a catalog request. A request whose
    /// deadline has passed by the time its answer is matched ends as a timeout whatever the answer says, so the result never
    /// depends on how soon the drain thread got to it. An answer for a request that already expired (see
    /// [`State::recently_expired`]) is consumed, not passed on as if it belonged to another command.
    fn finish(&self, id: u32, outcome: Result<&Value, CatalogError>) -> bool {
        let mut state = lock(&self.state);
        let Some(waiter) = state.pending.remove(&id) else {
            return state.take_expired(id);
        };
        let late = waiter.deadline <= Instant::now();
        if late {
            state.remember_expired(id);
        }
        drop(state);
        (waiter.complete)(if late {
            Err(CatalogError::Timeout)
        } else {
            outcome
        });
        true
    }

    fn expire(&self, now: Instant) {
        let expired: Vec<Waiter> = {
            let mut state = lock(&self.state);
            let ids: Vec<u32> = state
                .pending
                .iter()
                .filter(|(_, waiter)| waiter.deadline <= now)
                .map(|(id, _)| *id)
                .collect();
            ids.into_iter()
                .filter_map(|id| {
                    state.remember_expired(id);
                    state.pending.remove(&id)
                })
                .collect()
        };
        for waiter in expired {
            (waiter.complete)(Err(CatalogError::Timeout));
        }
    }

    /// The helper that had the waiting requests is gone or being replaced, so none of them is answered any more. They end
    /// now instead of holding their slots until they time out: the next helper's first reads need the slots. They end
    /// as a timeout, not as "not ready": they were sent, and Apple may have got them.
    fn helper_lost(&self) {
        let waiting: Vec<Waiter> = {
            let mut state = lock(&self.state);
            let ids: Vec<u32> = state.pending.keys().copied().collect();
            ids.into_iter()
                .filter_map(|id| {
                    state.remember_expired(id);
                    state.pending.remove(&id)
                })
                .collect()
        };
        for waiter in waiting {
            (waiter.complete)(Err(CatalogError::Timeout));
        }
    }

    /// No request can start or finish any more: everything still waiting ends as stopped.
    fn close(&self) {
        let waiting: Vec<Waiter> = {
            let mut state = lock(&self.state);
            state.closed = true;
            state.pending.drain().map(|(_, waiter)| waiter).collect()
        };
        for waiter in waiting {
            (waiter.complete)(Err(CatalogError::Stopped));
        }
    }
}

fn drop_error(reason: DropReason) -> CatalogError {
    match reason {
        DropReason::NotReady => CatalogError::NotReady,
        DropReason::Unwritable => CatalogError::Unwritable,
        DropReason::Busy => CatalogError::Busy,
    }
}

fn ids_text(ids: &[CatalogId]) -> Vec<String> {
    ids.iter().map(|id| id.as_str().to_owned()).collect()
}

/// The data of a successful answer, or why there is none.
fn api_outcome(result: &ApiResult) -> Result<&Value, CatalogError> {
    if result.ok {
        return result.data.as_ref().ok_or(CatalogError::Decode);
    }
    Err(match (result.status, result.code) {
        (Some(401), _) => CatalogError::Unauthorized,
        (Some(403), _) => CatalogError::Forbidden,
        (Some(404), _) => CatalogError::NotFound,
        (Some(429), _) => CatalogError::RateLimited,
        (Some(500..=599), _) => CatalogError::Server,
        (Some(status @ 400..=499), _) => CatalogError::Status(status),
        (_, Some(code)) => error_code(code),
        _ => CatalogError::Failed,
    })
}

fn error_code(code: ErrorCode) -> CatalogError {
    match code {
        ErrorCode::ResponseFiltered => CatalogError::ResponseFiltered,
        ErrorCode::ResponseTooLarge => CatalogError::ResponseTooLarge,
        ErrorCode::RequestBlocked => CatalogError::RequestBlocked,
        ErrorCode::RateLimited => CatalogError::RateLimited,
        ErrorCode::Busy => CatalogError::Busy,
        ErrorCode::ApiFailed => CatalogError::Failed,
        other => CatalogError::Helper(other),
    }
}
