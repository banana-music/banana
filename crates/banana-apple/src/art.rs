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
}

pub struct HttpFetcher(ureq::Agent);

impl std::fmt::Debug for HttpFetcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("HttpFetcher").finish()
    }
}

impl HttpFetcher {
    pub fn new() -> Self {
        Self(
            ureq::Agent::config_builder()
                .timeout_global(Some(TIMEOUT))
                .https_only(true)
                .max_redirects(0)
                .max_response_header_size(16 * 1024)
                .http_status_as_error(false)
                .build()
                .new_agent(),
        )
    }
}

impl Default for HttpFetcher {
    fn default() -> Self {
        Self::new()
    }
}

impl ArtFetcher for HttpFetcher {
    fn fetch(&self, url: &ArtworkUrl) -> Result<Vec<u8>, ArtError> {
        let response = self
            .0
            .get(url.as_str())
            .call()
            .map_err(|_| ArtError::Fetch)?;
        if response.status().as_u16() != 200 {
            return Err(ArtError::Fetch);
        }
        if response
            .body()
            .content_length()
            .is_some_and(|len| len > MAX_ART_BYTES)
        {
            return Err(ArtError::TooLarge);
        }
        let mut bytes = Vec::new();
        response
            .into_body()
            .into_reader()
            .take(MAX_ART_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| ArtError::Fetch)?;
        Ok(bytes)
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
