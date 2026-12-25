//! Apple Music's look for Spotify and SoundCloud artist pages: the video, logo and banner Apple shows for the same
//! artist, for every listener who said yes, with or without an Apple Music account (docs/apple-music.md, Artist look).
//!
//! One thread asks Apple's catalog the way its web player does, with the web player's own token. It needs no account,
//! keeps no cookies and starts no player, MusicKit or Widevine. The token, the answers and the pictures stay in memory.
//! A refusal or anything unclear is answered with nothing, and the page looks as it does today.

pub mod matching;
pub mod token;

use crate::art::{ArtKind, MemoryArt};
use banana_api::apple_json::{AppleArtist, AppleArtistMotion, ArtworkTemplate, parse_artist_page};
use banana_apple::art::{ArtFetcher, HttpFetcher, MAX_ART_BYTES, sniff};
use banana_apple::motion::fetch_clip;
use banana_apple::protocol::ArtworkUrl;
use banana_host::ArtistLookRequest;
use banana_ipc::{ArtistLookAsk, LookSource, Outbound};
use matching::{Candidate, pick, same_name};
use std::collections::VecDeque;
use std::io::Read;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use token::{MAX_PAGE_BYTES, MAX_SCRIPT_BYTES, PAGE_URL, WEB_PLAYER_ORIGIN, WebToken};

/// The catalog host Apple's web player reads artist pages from. Only it answers `extend=editorialArtwork`.
const API: &str = "https://amp-api.music.apple.com/v1/catalog";
/// The storefront asked. Artist pages and their artwork are the same in every storefront that has the artist.
const STOREFRONT: &str = "us";
/// Artists search may find under the name. More are not looked at.
const MAX_FOUND: usize = 5;
/// Of those, at most this many with the same name are read whole.
const MAX_READ: usize = 3;
/// Answers kept, by service and artist reference.
const MAX_KEPT: usize = 64;
/// Largest answer read from the catalog.
const MAX_API_BYTES: u64 = 2 * 1024 * 1024;
/// A look that takes longer is answered with nothing; the next visit asks again.
const LOOK_BUDGET: Duration = Duration::from_secs(8);
/// After the token could not be had, Apple's page is left alone this long.
const TOKEN_PAUSE: Duration = Duration::from_secs(10 * 60);
const TIMEOUT: Duration = Duration::from_secs(6);
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(10);
const BANNER_BOX: (u16, u16) = (2400, 1350);
const LOGO_BOX: (u16, u16) = (800, 240);
const STILL_WIDE: (u16, u16) = (1920, 1080);
const STILL_NARROW: (u16, u16) = (1280, 720);

/// Why a read gave nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebError {
    /// 401 or 403: Apple refused the token.
    Refused,
    /// Anything else: no answer, another status, too large.
    Failed,
}

/// Apple's web pages and catalog, so tests can stand in for them.
pub trait AppleWeb: Send {
    /// One GET of `url`, at most `cap` bytes. With `token` it goes as the web player's own request: the token, and
    /// `Origin` and `Referer` of music.apple.com. Never with cookies.
    fn get(
        &self,
        url: &str,
        token: Option<&str>,
        cap: u64,
        timeout: Duration,
    ) -> Result<String, WebError>;
}

/// The real one, over HTTPS with Windows' certificates and the system proxy, no redirects and no cookies.
pub struct HttpAppleWeb {
    agent: ureq::Agent,
}

impl HttpAppleWeb {
    pub fn new() -> Self {
        let agent = ureq::Agent::config_builder()
            .https_only(true)
            .tls_config(banana_api::windows_roots())
            .proxy(banana_api::system_proxy())
            .max_redirects(0)
            .max_response_header_size(32 * 1024)
            .http_status_as_error(false)
            .build()
            .new_agent();
        Self { agent }
    }
}

impl Default for HttpAppleWeb {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for HttpAppleWeb {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpAppleWeb").finish_non_exhaustive()
    }
}

impl AppleWeb for HttpAppleWeb {
    fn get(
        &self,
        url: &str,
        token: Option<&str>,
        cap: u64,
        timeout: Duration,
    ) -> Result<String, WebError> {
        let mut request = self
            .agent
            .get(url)
            .config()
            .timeout_global(Some(timeout))
            .proxy(banana_api::system_proxy())
            .build();
        if let Some(token) = token {
            request = request
                .header("Authorization", format!("Bearer {token}"))
                .header("Origin", WEB_PLAYER_ORIGIN)
                .header("Referer", format!("{WEB_PLAYER_ORIGIN}/"));
        }
        let response = request.call().map_err(|_| WebError::Failed)?;
        match response.status().as_u16() {
            200 => {}
            401 | 403 => return Err(WebError::Refused),
            _ => return Err(WebError::Failed),
        }
        if response
            .body()
            .content_length()
            .is_some_and(|len| len > cap)
        {
            return Err(WebError::Failed);
        }
        let mut bytes = Vec::new();
        response
            .into_body()
            .into_with_config()
            .limit(cap + 1)
            .reader()
            .take(cap + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| WebError::Failed)?;
        if bytes.len() as u64 > cap {
            return Err(WebError::Failed);
        }
        String::from_utf8(bytes).map_err(|_| WebError::Failed)
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// What Apple has for one artist, once found.
#[derive(Clone, Debug, Default)]
struct Look {
    banner: Option<ArtworkTemplate>,
    logo: Option<ArtworkTemplate>,
    motion: Option<AppleArtistMotion>,
    /// The `/art/` paths once downloaded.
    banner_path: Option<String>,
    logo_path: Option<String>,
}

type Key = (LookSource, String);

/// The web player's token, read once and kept while it is good.
#[derive(Default)]
struct Tokens {
    token: Option<WebToken>,
    paused_until: Option<Instant>,
}

impl Tokens {
    fn get(&mut self, web: &dyn AppleWeb) -> Option<&WebToken> {
        let now = now_secs();
        if self.token.as_ref().is_some_and(|token| !token.fresh(now)) {
            self.token = None;
        }
        if self.token.is_none() {
            if self
                .paused_until
                .is_some_and(|until| Instant::now() < until)
            {
                return None;
            }
            self.token = read_token(web, now);
            if self.token.is_none() {
                self.paused_until = Some(Instant::now() + TOKEN_PAUSE);
            }
        }
        self.token.as_ref()
    }
}

/// The page of music.apple.com, then its scripts until one holds the token.
fn read_token(web: &dyn AppleWeb, now: u64) -> Option<WebToken> {
    let html = web.get(PAGE_URL, None, MAX_PAGE_BYTES, TIMEOUT).ok()?;
    token::script_urls(&html).into_iter().find_map(|url| {
        let script = web.get(&url, None, MAX_SCRIPT_BYTES, SCRIPT_TIMEOUT).ok()?;
        token::find_token(&script, now)
    })
}

/// A term in an address: letters and digits as they are, everything else percent-encoded.
fn encode(term: &str) -> String {
    term.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// The ids and names of the artists Apple's search finds for `name`.
fn search_artists(body: &str) -> Vec<(String, String)> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    value["results"]["artists"]["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let id = item["id"].as_str()?;
            let name = item["attributes"]["name"].as_str()?;
            (!id.is_empty() && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit()))
                .then(|| (id.to_owned(), name.to_owned()))
        })
        .take(MAX_FOUND)
        .collect()
}

fn editorial(
    template: Option<&ArtworkTemplate>,
    (width, height): (u16, u16),
    png: bool,
) -> Option<ArtworkUrl> {
    template
        .and_then(|template| template.resolve_editorial(width, height, png))
        .and_then(|url| ArtworkUrl::parse(&url))
}

/// Downloads one picture into memory and gives its `/art/` path.
fn picture(fetcher: &dyn ArtFetcher, art: &MemoryArt, url: &ArtworkUrl) -> Option<String> {
    let bytes = fetcher.fetch(url).ok()?;
    if bytes.len() as u64 > MAX_ART_BYTES {
        return None;
    }
    let kind = match sniff(&bytes)? {
        banana_apple::art::ArtKind::Jpeg => ArtKind::Jpeg,
        banana_apple::art::ArtKind::Png => ArtKind::Png,
    };
    Some(art.insert_cover(url.as_str(), kind, bytes))
}

/// What the service thread works on.
pub struct Worker {
    web: Box<dyn AppleWeb>,
    fetcher: Arc<dyn ArtFetcher>,
    art: Arc<MemoryArt>,
    out: Arc<dyn Fn(Outbound) -> bool + Send + Sync>,
    tokens: Tokens,
    /// Answers by artist, `None` when Apple has nothing for it or it is not clearly the same artist.
    kept: VecDeque<(Key, Option<Look>)>,
    /// Which artist each answered look was about, for its video.
    answered: VecDeque<(u32, Key)>,
    /// The motion ticket of the video this service holds, so dropping it never drops one of Apple's own pages.
    motion_ticket: Option<u64>,
}

/// The token, answers and pictures stay out of `Debug`.
impl std::fmt::Debug for Worker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Worker")
            .field("kept", &self.kept.len())
            .finish_non_exhaustive()
    }
}

impl Worker {
    pub fn new(
        web: Box<dyn AppleWeb>,
        fetcher: Arc<dyn ArtFetcher>,
        art: Arc<MemoryArt>,
        out: Arc<dyn Fn(Outbound) -> bool + Send + Sync>,
    ) -> Self {
        Self {
            web,
            fetcher,
            art,
            out,
            tokens: Tokens::default(),
            kept: VecDeque::new(),
            answered: VecDeque::new(),
            motion_ticket: None,
        }
    }

    /// Does one request. False once the core thread is gone.
    pub fn handle(&mut self, request: ArtistLookRequest) -> bool {
        match request {
            ArtistLookRequest::Look { request, ask } => {
                let look = self.look(&ask);
                let key = (ask.source, ask.artist.clone());
                self.answered.retain(|(_, known)| *known != key);
                self.answered.push_back((request, key));
                while self.answered.len() > MAX_KEPT {
                    self.answered.pop_front();
                }
                let message = match look {
                    Some(look) => Outbound::ArtistLook {
                        request,
                        banner: look
                            .motion
                            .is_none()
                            .then(|| look.banner_path.clone())
                            .flatten(),
                        logo: look.logo_path.clone(),
                        motion: look.motion.is_some(),
                    },
                    None => Outbound::ArtistLook {
                        request,
                        banner: None,
                        logo: None,
                        motion: false,
                    },
                };
                (*self.out)(message)
            }
            ArtistLookRequest::Motion {
                request,
                look,
                wide,
                still_only,
            } => {
                self.motion(request, look, wide, still_only);
                true
            }
            ArtistLookRequest::CancelMotion => {
                self.drop_motion();
                true
            }
            ArtistLookRequest::Forget => {
                self.drop_motion();
                self.kept.clear();
                self.answered.clear();
                true
            }
        }
    }

    fn drop_motion(&mut self) {
        if let Some(ticket) = self.motion_ticket.take()
            && self.art.motion_wanted(ticket)
        {
            self.art.begin_motion();
        }
    }

    fn kept(&self, key: &Key) -> Option<&Option<Look>> {
        self.kept
            .iter()
            .find(|(known, _)| known == key)
            .map(|(_, look)| look)
    }

    fn keep(&mut self, key: Key, look: Option<Look>) {
        self.kept.retain(|(known, _)| *known != key);
        self.kept.push_back((key, look));
        while self.kept.len() > MAX_KEPT {
            self.kept.pop_front();
        }
    }

    /// Apple's look for the artist of `ask`, from memory or from Apple.
    fn look(&mut self, ask: &ArtistLookAsk) -> Option<Look> {
        let key = (ask.source, ask.artist.clone());
        if let Some(known) = self.kept(&key) {
            return known.clone();
        }
        let began = Instant::now();
        let found = match self.find(ask, began) {
            Ok(found) => found,
            // Not known: asked again on the next visit.
            Err(()) => return None,
        };
        let look = found.map(|artist| {
            let mut look = Look {
                banner: artist.banner,
                logo: artist.logo,
                motion: artist.motion,
                ..Look::default()
            };
            if let Some(url) = editorial(look.logo.as_ref(), LOGO_BOX, true) {
                look.logo_path = picture(&*self.fetcher, &self.art, &url);
            }
            if look.motion.is_none()
                && let Some(url) = editorial(look.banner.as_ref(), BANNER_BOX, false)
            {
                look.banner_path = picture(&*self.fetcher, &self.art, &url);
            }
            look
        });
        if began.elapsed() > LOOK_BUDGET {
            return None;
        }
        // Nothing to show is kept too, so the next visit doesn't ask again.
        let nothing = look
            .as_ref()
            .is_none_or(|l| l.motion.is_none() && l.banner_path.is_none() && l.logo_path.is_none());
        let look = (!nothing).then_some(look).flatten();
        self.keep(key, look.clone());
        look
    }

    /// The Apple artist who is the page's, `Ok(None)` when no one clearly is, `Err` when Apple could not be asked.
    fn find(&mut self, ask: &ArtistLookAsk, began: Instant) -> Result<Option<AppleArtist>, ()> {
        if ask.source == LookSource::SoundCloud && !ask.verified || ask.songs.is_empty() {
            return Ok(None);
        }
        let search = format!(
            "{API}/{STOREFRONT}/search?term={}&types=artists&limit={MAX_FOUND}",
            encode(&ask.name)
        );
        let found = search_artists(&self.read(&search)?);
        let mut artists: Vec<AppleArtist> = Vec::new();
        for (id, name) in found
            .iter()
            .filter(|(_, name)| same_name(&ask.name, name))
            .take(MAX_READ)
        {
            if began.elapsed() > LOOK_BUDGET {
                return Err(());
            }
            let read = format!(
                "{API}/{STOREFRONT}/artists/{id}?views=top-songs&extend=editorialArtwork,editorialVideo"
            );
            let body = self.read(&read)?;
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&body)
                && let Ok(artist) = parse_artist_page(&value)
                && same_name(artist.name.as_str(), name)
            {
                artists.push(artist);
            }
        }
        let candidates: Vec<Candidate<'_>> = artists
            .iter()
            .map(|artist| Candidate {
                name: artist.name.as_str(),
                songs: artist
                    .songs
                    .iter()
                    .map(|song| (song.track.title.as_str(), song.track.duration_ms))
                    .collect(),
            })
            .collect();
        let chosen = pick(ask, &candidates);
        Ok(chosen.map(|at| artists.swap_remove(at)))
    }

    /// One catalog read with the web player's token. A refused token is read once more from Apple's page.
    fn read(&mut self, url: &str) -> Result<String, ()> {
        for _ in 0..2 {
            let Some(token) = self.tokens.get(&*self.web) else {
                return Err(());
            };
            match self
                .web
                .get(url, Some(token.expose()), MAX_API_BYTES, TIMEOUT)
            {
                Ok(body) => return Ok(body),
                Err(WebError::Refused) => self.tokens.token = None,
                Err(WebError::Failed) => return Err(()),
            }
        }
        Err(())
    }

    /// The video of an answered look: its still and then the clip, on a thread of its own. Without one, the banner.
    fn motion(&mut self, request: u32, look: u32, wide: bool, still_only: bool) {
        let key = self
            .answered
            .iter()
            .find(|(id, _)| *id == look)
            .map(|(_, key)| key.clone());
        let found = key.and_then(|key| self.kept(&key).cloned().flatten());
        let out = Arc::clone(&self.out);
        let nothing = Outbound::ArtistLookMotion {
            request,
            still: None,
            video: None,
        };
        let Some(found) = found else {
            (*out)(nothing);
            return;
        };
        let ticket = self.art.begin_motion();
        self.motion_ticket = Some(ticket);
        let (art, fetcher) = (Arc::clone(&self.art), Arc::clone(&self.fetcher));
        let spawned = std::thread::Builder::new()
            .name("artist-look-motion".into())
            .spawn(move || {
                let size = if wide { STILL_WIDE } else { STILL_NARROW };
                let still = found.motion.as_ref().and_then(|motion| {
                    let url = editorial(Some(&motion.still), size, false)?;
                    let bytes = fetcher
                        .fetch(&url)
                        .ok()
                        .filter(|b| b.len() as u64 <= MAX_ART_BYTES)?;
                    let kind = match sniff(&bytes)? {
                        banana_apple::art::ArtKind::Jpeg => ArtKind::Jpeg,
                        banana_apple::art::ArtKind::Png => ArtKind::Png,
                    };
                    art.put_motion_still(ticket, kind, bytes)
                });
                let Some(still) = still else {
                    // No video to show: Apple's banner still wins over the service's own.
                    let banner = found
                        .banner_path
                        .clone()
                        .filter(|path| art.holds(path))
                        .or_else(|| {
                            let url = editorial(found.banner.as_ref(), BANNER_BOX, false)?;
                            picture(&*fetcher, &art, &url)
                        });
                    (*out)(Outbound::ArtistLookMotion {
                        request,
                        still: banner,
                        video: None,
                    });
                    return;
                };
                (*out)(Outbound::ArtistLookMotion {
                    request,
                    still: Some(still.clone()),
                    video: None,
                });
                if still_only {
                    return;
                }
                let wanted = || art.motion_wanted(ticket);
                let Some(motion) = found.motion.as_ref() else {
                    return;
                };
                if let Ok(clip) = fetch_clip(&*fetcher, &motion.playlist, wide, &wanted)
                    && let Some(video) = art.put_motion_clip(ticket, clip)
                {
                    (*out)(Outbound::ArtistLookMotion {
                        request,
                        still: Some(still),
                        video: Some(video),
                    });
                }
            });
        if spawned.is_err() {
            (*self.out)(Outbound::ArtistLookMotion {
                request,
                still: None,
                video: None,
            });
        }
    }
}

/// The service the core thread hands requests to.
#[derive(Debug)]
pub struct ArtistLooks {
    tx: mpsc::Sender<ArtistLookRequest>,
}

impl ArtistLooks {
    /// Starts the thread. `out` takes each message for the page and says false once nobody listens.
    pub fn start(
        art: Arc<MemoryArt>,
        out: impl Fn(Outbound) -> bool + Send + Sync + 'static,
    ) -> Option<Self> {
        let (tx, rx) = mpsc::channel::<ArtistLookRequest>();
        let fetcher: Arc<dyn ArtFetcher> = Arc::new(HttpFetcher::new());
        std::thread::Builder::new()
            .name("artist-look".into())
            .spawn(move || {
                let mut worker =
                    Worker::new(Box::new(HttpAppleWeb::new()), fetcher, art, Arc::new(out));
                while let Ok(request) = rx.recv() {
                    if !worker.handle(request) {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self { tx })
    }

    pub fn request(&self, request: ArtistLookRequest) {
        let _ = self.tx.send(request);
    }
}

#[cfg(test)]
mod tests;
