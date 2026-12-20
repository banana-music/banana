//! The artwork route: `banana://localhost/art/<32 lowercase hex>.jpg|.png`.
//!
//! Three rules keep it small and safe:
//!
//! * The URL is matched byte by byte against that one form. It is never parsed
//!   as a path and never joined to a directory.
//! * The 32 hex characters are a key. The key is looked up in an
//!   [`ArtSource`] (filled by the library scan) that maps it to a cached file
//!   and the exact content type recorded at scan time. A key that is not listed
//!   gets the ordinary 404, so only files the scan produced can be served.
//! * Files are read on one reader thread ([`ArtReader`]), never on the thread
//!   that owns the window, and a read is capped at [`MAX_ART_BYTES`].

use crate::config::{UiHeaders, serve_ui_asset};
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow,
    collections::HashMap,
    fmt,
    fs::{self, File, FileTimes},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, RwLock, mpsc},
    thread,
};

/// Every artwork URL starts with exactly this.
pub const ART_PREFIX: &str = "banana://localhost/art/";
/// The largest cached image the route will read and serve.
pub const MAX_ART_BYTES: u64 = 8 * 1024 * 1024;
const KEY_HEX_LEN: usize = 32;

/// A 128-bit artwork key, written as 32 lowercase hex characters in the URL.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ArtKey([u8; 16]);

impl ArtKey {
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    /// The URL spelling: 32 lowercase hex characters.
    pub fn to_hex(&self) -> String {
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        let mut text = String::with_capacity(KEY_HEX_LEN);
        for byte in self.0 {
            text.push(char::from(DIGITS[usize::from(byte >> 4)]));
            text.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
        }
        text
    }

    /// Reads exactly 32 lowercase hex bytes. Anything else is `None`.
    fn from_hex_bytes(hex: &[u8]) -> Option<Self> {
        if hex.len() != KEY_HEX_LEN {
            return None;
        }
        let mut key = [0u8; 16];
        for (slot, pair) in key.iter_mut().zip(hex.chunks_exact(2)) {
            *slot = (nibble(pair[0])? << 4) | nibble(pair[1])?;
        }
        Some(Self(key))
    }
}

fn nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

/// The two image types the route serves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArtKind {
    Jpeg,
    Png,
}

impl ArtKind {
    pub const fn content_type(self) -> &'static str {
        match self {
            Self::Jpeg => "image/jpeg",
            Self::Png => "image/png",
        }
    }

    pub const fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Png => "png",
        }
    }

    const fn headers(self) -> UiHeaders {
        match self {
            Self::Jpeg => JPEG_HEADERS,
            Self::Png => PNG_HEADERS,
        }
    }
}

const JPEG_HEADERS: UiHeaders = &[
    ("Content-Type", "image/jpeg"),
    ("X-Content-Type-Options", "nosniff"),
    ("Cache-Control", "private, max-age=31536000, immutable"),
];
const PNG_HEADERS: UiHeaders = &[
    ("Content-Type", "image/png"),
    ("X-Content-Type-Options", "nosniff"),
    ("Cache-Control", "private, max-age=31536000, immutable"),
];

/// One cached image: where it is, and the type recorded when it was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtFile {
    pub path: PathBuf,
    pub kind: ArtKind,
}

/// Where the route finds artwork. The library worker fills it after a scan.
pub trait ArtSource: Send + Sync {
    /// The file for `key` stored as `kind`. A key listed under the other type is
    /// not a hit, so the URL extension must match the type recorded at scan time.
    fn lookup(&self, key: &ArtKey, kind: ArtKind) -> Option<ArtFile>;

    /// Image bytes held in memory for `key` stored as `kind`, checked before
    /// [`ArtSource::lookup`]. Only [`ArtSources`] has any.
    fn bytes(&self, _key: &ArtKey, _kind: ArtKind) -> Option<Arc<[u8]>> {
        None
    }
}

/// How many remote artwork images stay in memory. The oldest goes first.
pub const MEMORY_ART_CAP: usize = 64;
/// Total bytes the main artwork list may hold. The oldest images go first.
pub const MEMORY_ART_MAX_BYTES: usize = 16 * 1024 * 1024;

/// How many Apple covers stay in the shared cover list, kept apart from the main list. Search, artist and browse
/// covers share it, so a burst of covers pushes out older covers only, never the SoundCloud or now playing artwork in
/// the [`MEMORY_ART_CAP`] list. The page can show far more covers at once than a single list: 200 sidebar playlist rows,
/// a 200-row Library list and the Home shelves. With 150, visiting Library Songs (100 rows followed on its own) pushed out
/// covers other sections still showed, and their paths answered 404. 640 entries hold everything one screen and its
/// neighbours show; a cover pushed out anyway is downloaded again when its list is asked for again.
pub const THUMB_ART_CAP: usize = 640;
/// Total bytes the shared cover list may hold. The oldest covers go first. A 300 px cover is about 15 to 40 KB, so 640 of
/// them fit; one cover is at most `COVER_MAX_BYTES` (256 KiB).
pub const THUMB_ART_MAX_BYTES: usize = 32 * 1024 * 1024;

/// How many high-resolution covers stay in memory. Only the large surfaces on screen ask for one (an album or playlist
/// header, Now playing and the sidebar cover), so a few cover the current song and the page being read.
pub const HIRES_ART_CAP: usize = 4;
/// Total bytes the high-resolution list may hold. A 3000 px cover at Apple's highest JPEG quality is about 9.5 MB.
pub const HIRES_ART_MAX_BYTES: usize = 64 * 1024 * 1024;

const HIRES_DISK_MAX_BYTES: u64 = 256 * 1024 * 1024;
const HIRES_DISK_CAP: usize = 128;
const HIRES_STAGE: &str = "pending";

fn hires_disk_name(source: &str) -> String {
    Sha256::digest(source.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn hires_checksum(source: &str, bytes: &[u8]) -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(Sha256::digest(source.as_bytes()));
    digest.update(bytes);
    digest.finalize().into()
}

fn hires_directory_entries(dir: &Path) -> io::Result<Vec<(PathBuf, fs::Metadata)>> {
    if !fs::symlink_metadata(dir)?.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid artwork cache directory",
        ));
    }
    let mut files = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name == HIRES_STAGE
            || (name.len() == 64 && name.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
        {
            let metadata = fs::symlink_metadata(entry.path())?;
            if metadata.is_file() {
                files.push((entry.path(), metadata));
            }
        }
    }
    Ok(files)
}

fn write_hires_disk(
    dir: &Path,
    source: &str,
    bytes: &[u8],
    byte_cap: u64,
    entry_cap: usize,
) -> io::Result<()> {
    let size = bytes.len() as u64 + 32;
    if size > byte_cap || bytes.len() > HIRES_ART_MAX_BYTES || entry_cap == 0 {
        return Ok(());
    }
    fs::create_dir_all(dir)?;
    let mut files = hires_directory_entries(dir)?;
    let target = dir.join(hires_disk_name(source));
    let stage = dir.join(HIRES_STAGE);
    if let Some(index) = files.iter().position(|(path, _)| *path == stage) {
        fs::remove_file(&stage)?;
        files.swap_remove(index);
    }
    if files.iter().any(|(path, _)| *path == target) {
        return Ok(());
    }
    files.sort_by_key(|(_, metadata)| metadata.modified().ok());
    let mut total = files
        .iter()
        .fold(0u64, |sum, (_, meta)| sum.saturating_add(meta.len()));
    let mut count = files.len();
    for (path, metadata) in files {
        if count < entry_cap && total.saturating_add(size) <= byte_cap {
            break;
        }
        fs::remove_file(path)?;
        count -= 1;
        total -= metadata.len();
    }
    let mut file = File::create_new(&stage)?;
    let result = (|| {
        file.write_all(&hires_checksum(source, bytes))?;
        file.write_all(bytes)?;
        drop(file);
        fs::rename(&stage, &target)
    })();
    if result.is_err() {
        let _ = fs::remove_file(stage);
    }
    result
}

/// Artwork the host downloaded for a SoundCloud link or an Apple item,
/// bounded by [`MEMORY_ART_CAP`] images and [`MEMORY_ART_MAX_BYTES`] bytes in the main list,
/// plus [`THUMB_ART_CAP`] shared search, artist and browse covers and [`THUMB_ART_MAX_BYTES`] bytes, plus
/// [`HIRES_ART_CAP`] high-resolution covers and [`HIRES_ART_MAX_BYTES`] bytes. Each list evicts only its own entries.
pub struct MemoryArt {
    seed: std::collections::hash_map::RandomState,
    state: RwLock<MemoryArtState>,
    hires_dir: Option<PathBuf>,
    hires_disk: Mutex<()>,
}

#[derive(Default)]
struct MemoryArtState {
    next: u64,
    entries: std::collections::VecDeque<MemoryArtEntry>,
    /// Shared Apple search, artist and browse covers, oldest first.
    thumbs: std::collections::VecDeque<MemoryArtEntry>,
    /// Bumped by every [`MemoryArt::clear_thumbs`] under the same lock: fetches started before an account reset cannot
    /// insert their bytes after it.
    epoch: u64,
    /// High-resolution covers for the large surfaces, oldest first.
    hires: std::collections::VecDeque<MemoryArtEntry>,
    hires_epoch: u64,
}

fn list_bytes(entries: &std::collections::VecDeque<MemoryArtEntry>) -> usize {
    entries.iter().fold(0usize, |total, entry| {
        total.saturating_add(entry.bytes.len())
    })
}

struct MemoryArtEntry {
    key: ArtKey,
    kind: ArtKind,
    source: String,
    bytes: Arc<[u8]>,
    /// The checked Apple address the image was downloaded from, when it came from one: a large cover is derived from it.
    origin: Option<String>,
}

impl Default for MemoryArt {
    fn default() -> Self {
        Self {
            seed: std::collections::hash_map::RandomState::new(),
            state: RwLock::default(),
            hires_dir: None,
            hires_disk: Mutex::default(),
        }
    }
}

impl fmt::Debug for MemoryArt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemoryArt")
            .field("len", &self.len())
            .finish()
    }
}

impl MemoryArt {
    pub fn with_hires_directory(data_dir: &Path) -> Self {
        Self {
            hires_dir: Some(data_dir.join("hires-art-v1")),
            ..Self::default()
        }
    }

    pub fn hires_epoch(&self) -> u64 {
        self.state
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .hires_epoch
    }

    /// Reads a cached image after the worker has resolved a checked Apple URL.
    pub fn read_hires_disk(&self, epoch: u64, source: &str) -> Option<Vec<u8>> {
        let dir = self.hires_dir.as_ref()?;
        // Serialize disk operations without holding the lock the artwork route reads.
        let _disk = self.hires_disk.lock().unwrap_or_else(|e| e.into_inner());
        if self.hires_epoch() != epoch || !fs::symlink_metadata(dir).ok()?.is_dir() {
            return None;
        }
        let path = dir.join(hires_disk_name(source));
        if !fs::symlink_metadata(&path).ok()?.is_file() {
            return None;
        }
        let mut file = File::options().read(true).write(true).open(&path).ok()?;
        let mut checksum = [0; 32];
        let mut bytes = Vec::new();
        let valid = file.read_exact(&mut checksum).is_ok()
            && (&mut file)
                .take(HIRES_ART_MAX_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
                .is_ok()
            && bytes.len() <= HIRES_ART_MAX_BYTES
            && checksum == hires_checksum(source, &bytes);
        if !valid {
            drop(file);
            let _ = fs::remove_file(path);
            return None;
        }
        let _ = file.set_times(FileTimes::new().set_modified(std::time::SystemTime::now()));
        Some(bytes)
    }

    pub fn clear_hires_cache(&self) -> io::Result<()> {
        let _disk = self.hires_disk.lock().unwrap_or_else(|e| e.into_inner());
        {
            // Keep the routes already in use alive. Only the disk cache is reclaimed here.
            let mut state = self.state.write().unwrap_or_else(|e| e.into_inner());
            state.hires_epoch = state.hires_epoch.wrapping_add(1);
        }
        let Some(dir) = &self.hires_dir else {
            return Ok(());
        };
        let entries = match hires_directory_entries(dir) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            result => result?,
        };
        let mut result = Ok(());
        for (path, _) in entries {
            if let Err(error) = fs::remove_file(path) {
                result = Err(error);
            }
        }
        result
    }

    /// Stores an image and returns the art route path it is served under
    /// (`/art/<32 hex>.jpg|png`). The same `source` URL keeps its key.
    pub fn insert(&self, source: &str, kind: ArtKind, bytes: Vec<u8>) -> String {
        let mut state = self.state.write().unwrap_or_else(|e| e.into_inner());
        self.insert_main(&mut state, source, kind, bytes.into(), None)
    }

    /// The current cleanup epoch. A fetch captures this before it starts and passes it to [`MemoryArt::insert_at`] or
    /// [`MemoryArt::insert_thumb_at`], so bytes fetched for an account that has since signed out are discarded.
    pub fn epoch(&self) -> u64 {
        self.state.read().unwrap_or_else(|e| e.into_inner()).epoch
    }

    /// Like [`MemoryArt::insert`], but only when no [`MemoryArt::clear_thumbs`] happened since `epoch` was read.
    pub fn insert_at(
        &self,
        epoch: u64,
        source: &str,
        kind: ArtKind,
        bytes: Vec<u8>,
    ) -> Option<String> {
        let mut state = self.state.write().unwrap_or_else(|e| e.into_inner());
        (state.epoch == epoch)
            .then(|| self.insert_main(&mut state, source, kind, bytes.into(), None))
    }

    /// Stores a shared cover directly, regardless of epoch. The worker uses [`MemoryArt::insert_thumb_at`].
    pub fn insert_thumb(&self, source: &str, kind: ArtKind, bytes: Vec<u8>) -> String {
        let mut state = self.state.write().unwrap_or_else(|e| e.into_inner());
        self.insert_thumb_locked(&mut state, source, kind, bytes)
    }

    /// Like [`MemoryArt::insert_thumb`], but only when no [`MemoryArt::clear_thumbs`] happened since `epoch` was read.
    pub fn insert_thumb_at(
        &self,
        epoch: u64,
        source: &str,
        kind: ArtKind,
        bytes: Vec<u8>,
    ) -> Option<String> {
        let mut state = self.state.write().unwrap_or_else(|e| e.into_inner());
        (state.epoch == epoch).then(|| self.insert_thumb_locked(&mut state, source, kind, bytes))
    }

    fn insert_thumb_locked(
        &self,
        state: &mut MemoryArtState,
        source: &str,
        kind: ArtKind,
        bytes: Vec<u8>,
    ) -> String {
        if let Some(found) = Self::find(state, source, Some(kind)) {
            return route_path(&found.key, kind);
        }
        let key = self.fresh_key(state);
        let mut total = list_bytes(&state.thumbs);
        while !state.thumbs.is_empty()
            && (state.thumbs.len() >= THUMB_ART_CAP
                || total.saturating_add(bytes.len()) > THUMB_ART_MAX_BYTES)
        {
            if let Some(old) = state.thumbs.pop_front() {
                total = total.saturating_sub(old.bytes.len());
            }
        }
        state.thumbs.push_back(MemoryArtEntry {
            key,
            kind,
            source: source.to_owned(),
            bytes: bytes.into(),
            origin: None,
        });
        route_path(&key, kind)
    }

    /// Records the address an image held at `path` came from, in the main or cover list, when none is recorded yet. A
    /// path that is not held changes nothing.
    pub fn set_origin(&self, path: &str, origin: &str) {
        let Some((key, kind)) = parse_path(path) else {
            return;
        };
        let mut state = self.state.write().unwrap_or_else(|e| e.into_inner());
        let state = &mut *state;
        if let Some(entry) = state
            .entries
            .iter_mut()
            .chain(state.thumbs.iter_mut())
            .find(|entry| entry.key == key && entry.kind == kind)
            && entry.origin.is_none()
        {
            entry.origin = Some(origin.to_owned());
        }
    }

    /// The address the image at `path` was downloaded from, while it is still held in the main or cover list.
    pub fn origin_of(&self, path: &str) -> Option<String> {
        let (key, kind) = parse_path(path)?;
        let state = self.state.read().unwrap_or_else(|e| e.into_inner());
        state
            .entries
            .iter()
            .chain(state.thumbs.iter())
            .find(|entry| entry.key == key && entry.kind == kind)
            .and_then(|entry| entry.origin.clone())
    }

    /// Stores a high-resolution cover in its own list, capped at [`HIRES_ART_CAP`] entries and [`HIRES_ART_MAX_BYTES`]
    /// bytes; the main and cover lists are left alone. An image already held under `source` keeps its key. Nothing is
    /// stored, and `None` comes back, when a [`MemoryArt::clear_thumbs`] happened since `epoch` was read.
    pub fn insert_hires(
        &self,
        epoch: u64,
        source: &str,
        kind: ArtKind,
        bytes: Vec<u8>,
    ) -> Option<String> {
        let mut state = self.state.write().unwrap_or_else(|e| e.into_inner());
        if state.hires_epoch != epoch {
            return None;
        }
        if let Some(found) = state
            .hires
            .iter()
            .find(|e| e.source == source && e.kind == kind)
        {
            return Some(route_path(&found.key, kind));
        }
        let key = self.fresh_key(&mut state);
        let mut total = list_bytes(&state.hires);
        while !state.hires.is_empty()
            && (state.hires.len() >= HIRES_ART_CAP
                || total.saturating_add(bytes.len()) > HIRES_ART_MAX_BYTES)
        {
            if let Some(old) = state.hires.pop_front() {
                total = total.saturating_sub(old.bytes.len());
            }
        }
        let bytes: Arc<[u8]> = bytes.into();
        state.hires.push_back(MemoryArtEntry {
            key,
            kind,
            source: source.to_owned(),
            bytes: Arc::clone(&bytes),
            origin: None,
        });
        drop(state);
        if let Some(dir) = &self.hires_dir {
            let _disk = self.hires_disk.lock().unwrap_or_else(|e| e.into_inner());
            if self.hires_epoch() == epoch {
                // A disk failure leaves the cover available through the existing memory route.
                let _ = write_hires_disk(dir, source, &bytes, HIRES_DISK_MAX_BYTES, HIRES_DISK_CAP);
            }
        }
        Some(route_path(&key, kind))
    }

    /// The route path of a high-resolution cover held under `source`, or `None`.
    pub fn find_hires(&self, source: &str) -> Option<String> {
        let state = self.state.read().unwrap_or_else(|e| e.into_inner());
        state
            .hires
            .iter()
            .find(|e| e.source == source)
            .map(|e| route_path(&e.key, e.kind))
    }

    /// The route path of an image already held under `source`, in either list, or `None`.
    pub fn find_source(&self, source: &str) -> Option<String> {
        let state = self.state.read().unwrap_or_else(|e| e.into_inner());
        Self::find(&state, source, None).map(|found| route_path(&found.key, found.kind))
    }

    /// Drops every shared search, artist and browse cover and every high-resolution cover, and bumps the cleanup epoch
    /// atomically, leaving the main list alone. Fetches that started before this reset can no longer insert their bytes
    /// when they complete, so one account's covers cannot be reused by the next.
    pub fn clear_thumbs(&self) {
        let mut state = self.state.write().unwrap_or_else(|e| e.into_inner());
        state.thumbs.clear();
        state.hires.clear();
        state.epoch = state.epoch.wrapping_add(1);
        state.hires_epoch = state.hires_epoch.wrapping_add(1);
    }

    /// What is held under `source`, judged for a search thumbnail: `Held::Path` only when the image is within `max_bytes`.
    pub fn held_within(&self, source: &str, max_bytes: usize) -> Held {
        let state = self.state.read().unwrap_or_else(|e| e.into_inner());
        match Self::find(&state, source, None) {
            None => Held::Missing,
            Some(found) if found.bytes.len() > max_bytes => Held::TooBig,
            Some(found) => Held::Path(route_path(&found.key, found.kind)),
        }
    }

    /// The route path of `source` in the main list. A thumbnail held for it is copied there, without a download, so a
    /// later search cannot push out the artwork of the song that is playing. `None` when nothing is held for `source`.
    pub fn adopt(&self, source: &str) -> Option<String> {
        let mut state = self.state.write().unwrap_or_else(|e| e.into_inner());
        if let Some(found) = state.entries.iter().find(|entry| entry.source == source) {
            return Some(route_path(&found.key, found.kind));
        }
        let (kind, bytes, origin) = state
            .thumbs
            .iter()
            .find(|entry| entry.source == source)
            .map(|entry| (entry.kind, Arc::clone(&entry.bytes), entry.origin.clone()))?;
        Some(self.insert_main(&mut state, source, kind, bytes, origin))
    }

    fn find<'a>(
        state: &'a MemoryArtState,
        source: &str,
        kind: Option<ArtKind>,
    ) -> Option<&'a MemoryArtEntry> {
        state
            .entries
            .iter()
            .chain(state.thumbs.iter())
            .find(|entry| entry.source == source && kind.is_none_or(|kind| entry.kind == kind))
    }

    fn fresh_key(&self, state: &mut MemoryArtState) -> ArtKey {
        use std::hash::BuildHasher;
        state.next = state.next.wrapping_add(1);
        let low = self.seed.hash_one(("banana-art", state.next));
        let high = self.seed.hash_one((state.next, "banana-art"));
        let mut raw = [0u8; 16];
        raw[..8].copy_from_slice(&low.to_le_bytes());
        raw[8..].copy_from_slice(&high.to_le_bytes());
        ArtKey::from_bytes(raw)
    }

    fn insert_main(
        &self,
        state: &mut MemoryArtState,
        source: &str,
        kind: ArtKind,
        bytes: Arc<[u8]>,
        origin: Option<String>,
    ) -> String {
        if let Some(found) = state
            .entries
            .iter()
            .find(|entry| entry.source == source && entry.kind == kind)
        {
            return route_path(&found.key, kind);
        }
        let key = self.fresh_key(state);
        let mut total = list_bytes(&state.entries);
        while !state.entries.is_empty()
            && (state.entries.len() >= MEMORY_ART_CAP
                || total.saturating_add(bytes.len()) > MEMORY_ART_MAX_BYTES)
        {
            if let Some(old) = state.entries.pop_front() {
                total = total.saturating_sub(old.bytes.len());
            }
        }
        state.entries.push_back(MemoryArtEntry {
            key,
            kind,
            source: source.to_owned(),
            bytes,
            origin,
        });
        route_path(&key, kind)
    }

    /// Every image held, in all three lists.
    pub fn len(&self) -> usize {
        let state = self.state.read().unwrap_or_else(|e| e.into_inner());
        state.entries.len() + state.thumbs.len() + state.hires.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn get(&self, key: &ArtKey, kind: ArtKind) -> Option<Arc<[u8]>> {
        let state = self.state.read().unwrap_or_else(|e| e.into_inner());
        state
            .entries
            .iter()
            .chain(state.thumbs.iter())
            .chain(state.hires.iter())
            .find(|entry| entry.key == *key && entry.kind == kind)
            .map(|entry| Arc::clone(&entry.bytes))
    }
}

/// The answer of [`MemoryArt::held_within`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Held {
    /// Nothing is held under that source.
    Missing,
    /// An image is held but is larger than the limit asked for.
    TooBig,
    /// An image within the limit: its route path.
    Path(String),
}

/// The page's path for a key: the route without its origin.
fn route_path(key: &ArtKey, kind: ArtKind) -> String {
    format!("/art/{}.{}", key.to_hex(), kind.extension())
}

/// Reads a page path (`/art/<32 lowercase hex>.jpg|png`) back into its key, or `None` for anything else.
pub fn parse_path(path: &str) -> Option<(ArtKey, ArtKind)> {
    let rest = path.as_bytes().strip_prefix(b"/art/")?;
    if rest.len() != KEY_HEX_LEN + 4 {
        return None;
    }
    let (hex, extension) = rest.split_at(KEY_HEX_LEN);
    let kind = match extension {
        b".jpg" => ArtKind::Jpeg,
        b".png" => ArtKind::Png,
        _ => return None,
    };
    Some((ArtKey::from_hex_bytes(hex)?, kind))
}

/// The library's artwork files plus the in-memory SoundCloud artwork, behind
/// the one art route.
pub struct ArtSources {
    files: Arc<dyn ArtSource>,
    memory: Arc<MemoryArt>,
}

impl fmt::Debug for ArtSources {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ArtSources")
            .field("memory", &self.memory)
            .finish_non_exhaustive()
    }
}

impl ArtSources {
    pub fn new(files: Arc<dyn ArtSource>, memory: Arc<MemoryArt>) -> Self {
        Self { files, memory }
    }
}

impl ArtSource for ArtSources {
    fn lookup(&self, key: &ArtKey, kind: ArtKind) -> Option<ArtFile> {
        self.files.lookup(key, kind)
    }

    fn bytes(&self, key: &ArtKey, kind: ArtKind) -> Option<Arc<[u8]>> {
        self.memory.get(key, kind)
    }
}

/// A shared key-to-file table. The worker swaps it as a whole after each scan.
#[derive(Default)]
pub struct ArtMap {
    entries: RwLock<HashMap<ArtKey, ArtFile>>,
}

impl fmt::Debug for ArtMap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ArtMap").field("len", &self.len()).finish()
    }
}

impl ArtMap {
    /// Replaces every entry. Readers see the old table or the new one, never a mix.
    pub fn replace(&self, entries: impl IntoIterator<Item = (ArtKey, ArtFile)>) {
        let next: HashMap<ArtKey, ArtFile> = entries.into_iter().collect();
        *self.entries.write().unwrap_or_else(|e| e.into_inner()) = next;
    }

    pub fn len(&self) -> usize {
        self.entries.read().unwrap_or_else(|e| e.into_inner()).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl ArtSource for ArtMap {
    fn lookup(&self, key: &ArtKey, kind: ArtKind) -> Option<ArtFile> {
        self.entries
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
            .filter(|file| file.kind == kind)
            .cloned()
    }
}

/// Matches `GET banana://localhost/art/<32 lowercase hex>.jpg|.png` and nothing
/// else: byte-wise, no decoding, no query, no fragment, no path logic.
pub fn match_art_request(method: &str, uri: &str) -> Option<(ArtKey, ArtKind)> {
    if method != "GET" {
        return None;
    }
    let rest = uri.as_bytes().strip_prefix(ART_PREFIX.as_bytes())?;
    if rest.len() != KEY_HEX_LEN + 4 {
        return None;
    }
    let (hex, extension) = rest.split_at(KEY_HEX_LEN);
    let kind = match extension {
        b".jpg" => ArtKind::Jpeg,
        b".png" => ArtKind::Png,
        _ => return None,
    };
    Some((ArtKey::from_hex_bytes(hex)?, kind))
}

/// A served image: the exact headers and the file bytes.
#[derive(Debug, PartialEq, Eq)]
pub struct ArtBody {
    pub headers: UiHeaders,
    pub bytes: Vec<u8>,
}

/// Reads one regular file of at most `cap` bytes. Anything else is `None`.
pub fn read_capped(path: &std::path::Path, cap: u64) -> Option<Vec<u8>> {
    let file = File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > cap {
        return None;
    }
    let mut bytes = Vec::with_capacity(usize::try_from(meta.len()).ok()?);
    // One byte past the cap catches a file that grew after the length check.
    file.take(cap + 1).read_to_end(&mut bytes).ok()?;
    (u64::try_from(bytes.len()).ok()? <= cap).then_some(bytes)
}

/// Resolves an artwork request. `None` means "answer with the ordinary 404":
/// not an artwork URL, not a GET, an unlisted key, a type that differs from the
/// one recorded at scan time, or a file that is missing, empty or over the cap.
pub fn serve_art(source: &dyn ArtSource, method: &str, uri: &str) -> Option<ArtBody> {
    let (key, requested) = match_art_request(method, uri)?;
    if let Some(bytes) = source.bytes(&key, requested) {
        return Some(ArtBody {
            headers: requested.headers(),
            bytes: bytes.to_vec(),
        });
    }
    let listed = source.lookup(&key, requested)?;
    // The source already matches the type; this keeps the rule even for a loose source.
    if listed.kind != requested {
        return None;
    }
    let bytes = read_capped(&listed.path, MAX_ART_BYTES)?;
    Some(ArtBody {
        headers: listed.kind.headers(),
        bytes,
    })
}

/// Turns the result of [`serve_art`] into status, headers and body. A miss uses
/// the existing UI answer, which is the same 404 as any unknown URL. Non-art
/// requests (the page and its fonts) keep their inline path.
pub fn response_parts(
    method: &str,
    uri: &str,
    served: Option<ArtBody>,
) -> (u16, UiHeaders, Cow<'static, [u8]>) {
    match served {
        Some(art) => (200, art.headers, Cow::Owned(art.bytes)),
        None => {
            let (status, headers, body) = serve_ui_asset(method, uri);
            (status, headers, Cow::Borrowed(body))
        }
    }
}

type Reply = Box<dyn FnOnce(Option<ArtBody>) + Send>;

struct ArtJob {
    method: String,
    uri: String,
    reply: Reply,
}

/// One reader thread for artwork. Requests queue here, so file reads never run
/// on the window thread. Dropping the reader stops the thread.
pub struct ArtReader {
    jobs: mpsc::Sender<ArtJob>,
}

impl fmt::Debug for ArtReader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ArtReader").finish_non_exhaustive()
    }
}

impl ArtReader {
    pub fn spawn(source: Arc<dyn ArtSource>) -> io::Result<Self> {
        let (jobs, queue) = mpsc::channel::<ArtJob>();
        thread::Builder::new()
            .name("banana-art".into())
            .spawn(move || {
                for job in queue {
                    let served = serve_art(&*source, &job.method, &job.uri);
                    (job.reply)(served);
                }
            })?;
        Ok(Self { jobs })
    }

    /// Queues a request. `reply` runs on the reader thread with the result, or
    /// at once with `None` if the reader has stopped, so a request is never left
    /// unanswered.
    pub fn submit(
        &self,
        method: &str,
        uri: &str,
        reply: impl FnOnce(Option<ArtBody>) + Send + 'static,
    ) {
        let job = ArtJob {
            method: method.to_owned(),
            uri: uri.to_owned(),
            reply: Box::new(reply),
        };
        if let Err(mpsc::SendError(job)) = self.jobs.send(job) {
            (job.reply)(None);
        }
    }
}
