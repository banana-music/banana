//! Album art for Apple Music items, fetched by the host.
//!
//! The helper only reports an `artworkUrl`. The UI's `img-src` stays on Banana's own origin, so the host downloads the image,
//! checks it and serves it from memory at `/art/<32 hex>.jpg|.png`, the same route shape the desktop already uses for local
//! art. Nothing here touches the disk or the network except through an [`ArtFetcher`].
//!
//! Limits: https `*.mzstatic.com` only ([`ArtworkUrl`]), no redirects, 10 s, [`MAX_ART_BYTES`], a JPEG or PNG signature, and a
//! store capped by entries and bytes. The desktop's `ArtSource` serves file paths today; the UI slice adds a small variant that
//! serves the bytes from [`ArtStore::get`].

use crate::protocol::ArtworkUrl;
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::io::Read;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const MAX_ART_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_STORE_ENTRIES: usize = 32;
pub const MAX_STORE_BYTES: usize = 16 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(10);

/// The largest high-resolution cover accepted. Apple's `10000x10000-999.jpg` rendition of a 3000 px original is about
/// 9.5 MB; 32 MiB leaves room for a 4000 px or larger upload without letting one image take unbounded memory.
pub const MAX_HIRES_ART_BYTES: u64 = 32 * 1024 * 1024;
/// A large cover takes longer than a thumbnail on a slow link.
const HIRES_TIMEOUT: Duration = Duration::from_secs(60);
/// The rendition asked for a large cover: Apple caps it at the uploaded original (never upscaled) and `-999` is its highest
/// JPEG quality. Sizes above 10000 are refused by the CDN.
pub const HIRES_RENDITION: &str = "10000x10000-999.jpg";

/// The high-resolution form of an Apple cover: the same `https://*.mzstatic.com/image/thumb/...` image with only its final
/// rendition segment (`<w>x<h><crop>[-<quality>].<ext>`, for example `300x300bb.jpg`) replaced by [`HIRES_RENDITION`].
/// `None` for anything else: another path, a query or fragment, a last segment of another shape, or a result that is not a
/// valid [`ArtworkUrl`]. Directory names are never read, so a `300x300` inside the path is left alone.
pub fn hires_url(url: &ArtworkUrl) -> Option<ArtworkUrl> {
    let text = url.as_str();
    if text.contains(['?', '#']) {
        return None;
    }
    let rest = text.strip_prefix("https://")?;
    let path_at = rest.find('/')?;
    let path = &rest[path_at..];
    let image = path.strip_prefix("/image/thumb/")?;
    let (dirs, last) = image.rsplit_once('/')?;
    if dirs.is_empty()
        || dirs
            .split('/')
            .any(|d| d.is_empty() || d == "." || d == "..")
    {
        return None;
    }
    if !is_rendition(last) {
        return None;
    }
    let base = &text[..text.len() - last.len()];
    ArtworkUrl::parse(&format!("{base}{HIRES_RENDITION}"))
}

/// `<1-5 digits>x<1-5 digits>`, then an optional two-letter crop code (`bb`, `cc`, `sr`, ...), then an optional quality
/// `-<1-3 digits>`, then `.jpg`, `.jpeg` or `.png`.
fn is_rendition(segment: &str) -> bool {
    let digits = |s: &str| -> usize { s.bytes().take_while(u8::is_ascii_digit).count() };
    let w = digits(segment);
    if !(1..=5).contains(&w) {
        return false;
    }
    let Some(rest) = segment[w..].strip_prefix('x') else {
        return false;
    };
    let h = digits(rest);
    if !(1..=5).contains(&h) {
        return false;
    }
    let mut rest = &rest[h..];
    let crop = rest.bytes().take_while(u8::is_ascii_lowercase).count();
    if crop != 0 && crop != 2 {
        return false;
    }
    rest = &rest[crop..];
    if let Some(quality) = rest.strip_prefix('-') {
        let q = digits(quality);
        if !(1..=3).contains(&q) {
            return false;
        }
        rest = &quality[q..];
    }
    matches!(rest, ".jpg" | ".jpeg" | ".png")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArtKind {
    Jpeg,
    Png,
}

impl ArtKind {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Png => "png",
        }
    }

    pub fn content_type(self) -> &'static str {
        match self {
            Self::Jpeg => "image/jpeg",
            Self::Png => "image/png",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ArtError {
    #[error("artwork could not be downloaded")]
    Fetch,
    #[error("artwork is too large")]
    TooLarge,
    #[error("artwork is not a JPEG or PNG image")]
    NotAnImage,
}

/// Recognises JPEG and PNG by signature. The server's `Content-Type` is not trusted.
pub fn sniff(bytes: &[u8]) -> Option<ArtKind> {
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(ArtKind::Jpeg)
    } else if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        Some(ArtKind::Png)
    } else {
        None
    }
}

/// 32 lowercase hex characters: the first 16 bytes of SHA-256 of the URL.
pub fn art_key(url: &ArtworkUrl) -> String {
    Sha256::digest(url.as_str().as_bytes())[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The route the UI uses, e.g. `/art/0123...cdef.jpg`.
pub fn route(key: &str, kind: ArtKind) -> String {
    format!("/art/{key}.{}", kind.extension())
}

/// Reads `/art/<hex>.jpg|png` back into its key, or `None` for anything else.
pub fn parse_route(path: &str) -> Option<(&str, ArtKind)> {
    let rest = path.strip_prefix("/art/")?;
    let (key, ext) = rest.split_once('.')?;
    let kind = match ext {
        "jpg" => ArtKind::Jpeg,
        "png" => ArtKind::Png,
        _ => return None,
    };
    (key.len() == 32
        && key
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
    .then_some((key, kind))
}

pub trait ArtFetcher: Send + Sync {
    /// The response body, at most `MAX_ART_BYTES + 1` bytes (the extra byte shows the limit was hit).
    fn fetch(&self, url: &ArtworkUrl) -> Result<Vec<u8>, ArtError>;

    /// A large cover: the response body, at most `MAX_HIRES_ART_BYTES + 1` bytes, with a longer timeout. The same https,
    /// no-redirect rules apply. Fetchers without a separate large path use [`ArtFetcher::fetch`].
    fn fetch_hires(&self, url: &ArtworkUrl) -> Result<Vec<u8>, ArtError> {
        self.fetch(url)
    }
}

pub struct HttpFetcher {
    agent: ureq::Agent,
    hires: ureq::Agent,
}

impl std::fmt::Debug for HttpFetcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("HttpFetcher").finish()
    }
}

fn art_agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .https_only(true)
        .max_redirects(0)
        .max_response_header_size(16 * 1024)
        .http_status_as_error(false)
        .build()
        .new_agent()
}

/// One GET with the agent's rules, reading at most `cap + 1` bytes.
fn read_capped(agent: &ureq::Agent, url: &ArtworkUrl, cap: u64) -> Result<Vec<u8>, ArtError> {
    let response = agent
        .get(url.as_str())
        .call()
        .map_err(|_| ArtError::Fetch)?;
    if response.status().as_u16() != 200 {
        return Err(ArtError::Fetch);
    }
    if response
        .body()
        .content_length()
        .is_some_and(|len| len > cap)
    {
        return Err(ArtError::TooLarge);
    }
    let mut bytes = Vec::new();
    response
        .into_body()
        .into_with_config()
        .limit(cap + 1)
        .reader()
        .take(cap + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ArtError::Fetch)?;
    Ok(bytes)
}

impl HttpFetcher {
    pub fn new() -> Self {
        Self {
            agent: art_agent(TIMEOUT),
            hires: art_agent(HIRES_TIMEOUT),
        }
    }
}

impl Default for HttpFetcher {
    fn default() -> Self {
        Self::new()
    }
}

impl ArtFetcher for HttpFetcher {
    fn fetch(&self, url: &ArtworkUrl) -> Result<Vec<u8>, ArtError> {
        read_capped(&self.agent, url, MAX_ART_BYTES)
    }

    fn fetch_hires(&self, url: &ArtworkUrl) -> Result<Vec<u8>, ArtError> {
        read_capped(&self.hires, url, MAX_HIRES_ART_BYTES)
    }
}

/// A stored image: its key, type and bytes.
#[derive(Clone, Debug)]
pub struct Art {
    pub key: String,
    pub kind: ArtKind,
    pub bytes: Arc<[u8]>,
}

impl Art {
    pub fn route(&self) -> String {
        route(&self.key, self.kind)
    }
}

/// In-memory art, oldest evicted first, bounded by entry count and total bytes.
#[derive(Debug)]
pub struct ArtStore {
    entries: Mutex<VecDeque<Art>>,
    max_entries: usize,
    max_bytes: usize,
}

impl Default for ArtStore {
    fn default() -> Self {
        Self::new()
    }
}

impl ArtStore {
    pub fn new() -> Self {
        Self::with_limits(MAX_STORE_ENTRIES, MAX_STORE_BYTES)
    }

    pub fn with_limits(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            entries: Mutex::new(VecDeque::new()),
            max_entries,
            max_bytes,
        }
    }

    pub fn get(&self, key: &str) -> Option<Art> {
        self.entries
            .lock()
            .ok()?
            .iter()
            .find(|a| a.key == key)
            .cloned()
    }

    /// Returns the stored image for `url`, downloading and checking it first when it is new.
    pub fn ensure(&self, url: &ArtworkUrl, fetcher: &dyn ArtFetcher) -> Result<Art, ArtError> {
        let key = art_key(url);
        if let Some(hit) = self.get(&key) {
            return Ok(hit);
        }
        let bytes = fetcher.fetch(url)?;
        if bytes.len() as u64 > MAX_ART_BYTES {
            return Err(ArtError::TooLarge);
        }
        let kind = sniff(&bytes).ok_or(ArtError::NotAnImage)?;
        let art = Art {
            key,
            kind,
            bytes: bytes.into(),
        };
        let mut entries = self.entries.lock().map_err(|_| ArtError::Fetch)?;
        entries.retain(|a| a.key != art.key);
        entries.push_back(art.clone());
        let mut total: usize = entries.iter().map(|a| a.bytes.len()).sum();
        while entries.len() > self.max_entries || total > self.max_bytes {
            match entries.pop_front() {
                Some(old) => total -= old.bytes.len(),
                None => break,
            }
        }
        Ok(art)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Fake {
        body: Result<Vec<u8>, ArtError>,
        calls: AtomicUsize,
    }

    impl ArtFetcher for Fake {
        fn fetch(&self, _url: &ArtworkUrl) -> Result<Vec<u8>, ArtError> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            self.body.clone()
        }
    }

    fn fake(body: Result<Vec<u8>, ArtError>) -> Fake {
        Fake {
            body,
            calls: AtomicUsize::new(0),
        }
    }

    fn url(n: u32) -> ArtworkUrl {
        ArtworkUrl::parse(&format!(
            "https://is1-ssl.mzstatic.com/image/{n}/600x600bb.jpg"
        ))
        .expect("valid url")
    }

    fn jpeg(extra: usize) -> Vec<u8> {
        let mut v = vec![0xff, 0xd8, 0xff, 0xe0];
        v.resize(4 + extra, 7);
        v
    }

    #[test]
    fn sniff_checks_signatures_only() {
        assert_eq!(sniff(&jpeg(10)), Some(ArtKind::Jpeg));
        assert_eq!(
            sniff(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0]),
            Some(ArtKind::Png)
        );
        assert_eq!(sniff(b"<svg xmlns=\"http://www.w3.org/2000/svg\">"), None);
        assert_eq!(sniff(b"GIF89a"), None);
        assert_eq!(sniff(&[]), None);
    }

    #[test]
    fn key_and_route_round_trip() {
        let key = art_key(&url(1));
        assert_eq!(key.len(), 32);
        assert_ne!(key, art_key(&url(2)));
        let path = route(&key, ArtKind::Png);
        assert_eq!(parse_route(&path), Some((key.as_str(), ArtKind::Png)));
        for bad in [
            "/art/zz.png",
            "/art/../x.jpg",
            "/art/ABCDEF0123456789abcdef0123456789.jpg",
            "/art/0123456789abcdef0123456789abcdef.gif",
            "/x",
        ] {
            assert_eq!(parse_route(bad), None, "{bad}");
        }
    }

    #[test]
    fn stores_and_serves_a_valid_image_once() {
        let store = ArtStore::new();
        let f = fake(Ok(jpeg(100)));
        let art = store.ensure(&url(1), &f).expect("stored");
        assert_eq!(art.kind, ArtKind::Jpeg);
        assert_eq!(store.get(&art.key).expect("hit").bytes.len(), 104);
        store.ensure(&url(1), &f).expect("cached");
        assert_eq!(f.calls.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn refuses_oversize_and_non_images() {
        let store = ArtStore::new();
        let big = fake(Ok(jpeg(usize::try_from(MAX_ART_BYTES).expect("fits") + 1)));
        assert_eq!(store.ensure(&url(1), &big).unwrap_err(), ArtError::TooLarge);
        let html = fake(Ok(b"<html>".to_vec()));
        assert_eq!(
            store.ensure(&url(2), &html).unwrap_err(),
            ArtError::NotAnImage
        );
        let down = fake(Err(ArtError::Fetch));
        assert_eq!(store.ensure(&url(3), &down).unwrap_err(), ArtError::Fetch);
        assert!(store.get(&art_key(&url(1))).is_none());
    }

    #[test]
    fn evicts_oldest_by_count_and_bytes() {
        let store = ArtStore::with_limits(2, 1000);
        let f = fake(Ok(jpeg(400)));
        for n in 1..=3 {
            store.ensure(&url(n), &f).expect("stored");
        }
        assert!(store.get(&art_key(&url(1))).is_none());
        assert!(store.get(&art_key(&url(2))).is_some());
        assert!(store.get(&art_key(&url(3))).is_some());
        let tight = ArtStore::with_limits(10, 500);
        for n in 1..=3 {
            tight.ensure(&url(n), &f).expect("stored");
        }
        assert!(tight.get(&art_key(&url(1))).is_none() && tight.get(&art_key(&url(3))).is_some());
    }

    fn art(text: &str) -> ArtworkUrl {
        ArtworkUrl::parse(text).expect("valid artwork url")
    }

    #[test]
    fn a_cover_rendition_becomes_the_high_resolution_one() {
        let base = "https://is1-ssl.mzstatic.com/image/thumb/Music211/v4/30/0c/5a/300c5a57-d3be-a170-f880-f63380ca6312/25UM1IM19577.rgb.jpg/";
        for tail in [
            "300x300bb.jpg",
            "100x100bb.jpg",
            "600x600bb.jpeg",
            "1500x1500bb.png",
            "10000x10000-999.jpg",
            "3000x3000-999.jpg",
            "296x296cc.jpg",
            "300x300sr.png",
            "1x1bb.jpg",
        ] {
            let hi = hires_url(&art(&format!("{base}{tail}"))).unwrap_or_else(|| panic!("{tail}"));
            assert_eq!(hi.as_str(), format!("{base}10000x10000-999.jpg"), "{tail}");
        }
        // Only the last segment changes: a size-like directory name stays as it is.
        let tricky = art(
            "https://is3-ssl.mzstatic.com/image/thumb/Music/300x300bb.jpg/v4/600x600/a.jpg/300x300bb.jpg",
        );
        assert_eq!(
            hires_url(&tricky).expect("derives").as_str(),
            "https://is3-ssl.mzstatic.com/image/thumb/Music/300x300bb.jpg/v4/600x600/a.jpg/10000x10000-999.jpg"
        );
    }

    #[test]
    fn anything_but_a_thumb_rendition_has_no_high_resolution_form() {
        for bad in [
            // Query strings and fragments are refused, not stripped.
            "https://is1-ssl.mzstatic.com/image/thumb/Music/a/300x300bb.jpg?x=1",
            "https://is1-ssl.mzstatic.com/image/thumb/Music/a/300x300bb.jpg#f",
            // Other paths: not under /image/thumb/, or nothing between it and the rendition.
            "https://is1-ssl.mzstatic.com/image/Music/a/300x300bb.jpg",
            "https://is1-ssl.mzstatic.com/us/r1000/0/Music/a/300x300bb.jpg",
            "https://is1-ssl.mzstatic.com/image/thumb/300x300bb.jpg",
            "https://is1-ssl.mzstatic.com/image/thumb//300x300bb.jpg",
            "https://is1-ssl.mzstatic.com/image/thumb/Music/../300x300bb.jpg",
            // Last segments of another shape.
            "https://is1-ssl.mzstatic.com/image/thumb/Music/a/source.jpg",
            "https://is1-ssl.mzstatic.com/image/thumb/Music/a/300x300bb.gif",
            "https://is1-ssl.mzstatic.com/image/thumb/Music/a/300x300bb.webp",
            "https://is1-ssl.mzstatic.com/image/thumb/Music/a/300x300bbb.jpg",
            "https://is1-ssl.mzstatic.com/image/thumb/Music/a/300x300b.jpg",
            "https://is1-ssl.mzstatic.com/image/thumb/Music/a/300x300BB.jpg",
            "https://is1-ssl.mzstatic.com/image/thumb/Music/a/300x300bb-9999.jpg",
            "https://is1-ssl.mzstatic.com/image/thumb/Music/a/300x300bb-.jpg",
            "https://is1-ssl.mzstatic.com/image/thumb/Music/a/100000x100000bb.jpg",
            "https://is1-ssl.mzstatic.com/image/thumb/Music/a/x300bb.jpg",
            "https://is1-ssl.mzstatic.com/image/thumb/Music/a/300bb.jpg",
            "https://is1-ssl.mzstatic.com/image/thumb/Music/a/300x300bb.jpg.exe",
            "https://is1-ssl.mzstatic.com/image/thumb/Music/a/{w}x{h}bb.jpg",
            "https://is1-ssl.mzstatic.com/image/thumb/Music/a/",
        ] {
            assert!(hires_url(&art(bad)).is_none(), "{bad}");
        }
        // A derived address that would be too long is not an artwork address either.
        // 509 bytes is a valid source; the six bytes the rendition adds take it past the 512 byte limit.
        let long = format!(
            "https://a.mzstatic.com/image/thumb/{}/300x300bb.jpg",
            "d".repeat(460)
        );
        assert_eq!(long.len(), 509);
        assert!(hires_url(&art(&long)).is_none());
    }

    #[test]
    fn a_large_cover_uses_the_large_path_and_a_plain_fetcher_falls_back() {
        struct Two;
        impl ArtFetcher for Two {
            fn fetch(&self, _url: &ArtworkUrl) -> Result<Vec<u8>, ArtError> {
                Ok(vec![1])
            }
            fn fetch_hires(&self, _url: &ArtworkUrl) -> Result<Vec<u8>, ArtError> {
                Ok(vec![2])
            }
        }
        let u = url(1);
        assert_eq!(Two.fetch_hires(&u), Ok(vec![2]));
        assert_eq!(fake(Ok(vec![3])).fetch_hires(&u), Ok(vec![3]));
        const {
            assert!(
                MAX_HIRES_ART_BYTES >= 24 * 1024 * 1024 && MAX_HIRES_ART_BYTES <= 32 * 1024 * 1024
            )
        };
    }

    #[test]
    fn only_mzstatic_https_urls_become_artwork() {
        for bad in [
            "http://is1-ssl.mzstatic.com/a.jpg",
            "https://mzstatic.com/a.jpg",
            "https://evil.com/a.jpg",
            "https://is1-ssl.mzstatic.com.evil.com/a.jpg",
            "https://user@is1-ssl.mzstatic.com/a.jpg",
            "https://is1-ssl.mzstatic.com:8443/a.jpg",
            "https://evil.com/?x=.mzstatic.com",
            "https://evil.com#.mzstatic.com",
            "https://IS1.mzstatic.com/a.jpg",
            "https://a b.mzstatic.com/a.jpg",
            "https://is1-ssl.mzstatic.com/a\n.jpg",
            "file:///c:/x.jpg",
            "javascript:alert(1)",
            "",
        ] {
            assert!(ArtworkUrl::parse(bad).is_none(), "{bad:?}");
        }
        assert!(
            ArtworkUrl::parse("https://is1-ssl.mzstatic.com/image/thumb/Music/a/600x600bb.jpg")
                .is_some()
        );
        assert!(
            ArtworkUrl::parse(&format!("https://a.mzstatic.com/{}", "x".repeat(600))).is_none()
        );
    }
}
