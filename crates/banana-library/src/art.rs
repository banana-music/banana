use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

const MAX_ART_BYTES: u64 = 8 * 1024 * 1024;
/// The pictures a folder can give its songs, in the order they are tried.
pub(crate) const FOLDER_COVERS: [&str; 3] = ["cover.jpg", "folder.jpg", "front.png"];
/// Room for covers on disk. Only covers no song uses are deleted to stay under it; when all are in use, a new one is
/// not kept.
const MAX_CACHE_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// Room for the small copies of covers. Once it is used up the page shows the other covers whole.
const MAX_SMALL_BYTES: u64 = 256 * 1024 * 1024;
const MAX_EDGE: u32 = 4096;

#[derive(Clone, Debug)]
pub struct ArtFile {
    pub path: PathBuf,
    pub content_type: &'static str,
}

/// The allowlist for the desktop's artwork route.
#[derive(Clone, Debug, Default)]
pub struct ArtIndex(BTreeMap<String, ArtFile>);

impl ArtIndex {
    /// Accepts the exact route, including the leading "/art/".
    pub fn get(&self, route: &str) -> Option<&ArtFile> {
        self.0.get(route)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn retain(&mut self, routes: &BTreeSet<String>) {
        self.0.retain(|route, _| routes.contains(route));
    }

    pub(crate) fn open(dir: &Path) -> Self {
        let mut index = Self::default();
        for (_, size, path) in cached_files(dir) {
            if size <= MAX_ART_BYTES
                && let Some((route, content_type)) = route_for(&path)
            {
                index.0.insert(route, ArtFile { path, content_type });
            }
        }
        index
    }
}

fn cached_files(dir: &Path) -> Vec<(SystemTime, u64, PathBuf)> {
    files_in(dir, |path| route_for(path).is_some())
}

fn files_in(dir: &Path, wanted: impl Fn(&Path) -> bool) -> Vec<(SystemTime, u64, PathBuf)> {
    if !fs::symlink_metadata(dir).is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink())
    {
        return Vec::new();
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let path = entry.path();
            if !wanted(&path) {
                return None;
            }
            // On Windows this comes with the listing, so no cover is opened for it.
            let metadata = entry.metadata().ok()?;
            metadata.is_file().then(|| {
                (
                    metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                    metadata.len(),
                    path,
                )
            })
        })
        .collect()
}

fn route_for(path: &Path) -> Option<(String, &'static str)> {
    let name = path.file_name()?.to_str()?;
    let (hash, ext) = name.split_once('.')?;
    if !is_key(hash) {
        return None;
    }
    let content_type = match ext {
        "jpg" => "image/jpeg",
        "png" => "image/png",
        _ => return None,
    };
    Some((format!("/art/{name}"), content_type))
}

fn is_key(hash: &str) -> bool {
    hash.len() == 32
        && hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Single-writer artwork cache for the desktop scan worker.
pub(crate) struct ArtStore<'a> {
    dir: &'a Path,
    oldest: VecDeque<(u64, PathBuf)>,
    bytes: u64,
    limit: u64,
    /// Routes of the covers a song of the library shows. They are never deleted to make room.
    used: BTreeSet<String>,
}

impl<'a> ArtStore<'a> {
    pub(crate) fn new(dir: &'a Path) -> Self {
        let mut files = cached_files(dir);
        files.sort_unstable_by(|a, b| (&a.0, &a.2).cmp(&(&b.0, &b.2)));
        let bytes = files
            .iter()
            .fold(0u64, |total, (_, size, _)| total.saturating_add(*size));
        let oldest = files
            .into_iter()
            .map(|(_, size, path)| (size, path))
            .collect();
        Self {
            dir,
            oldest,
            bytes,
            limit: MAX_CACHE_BYTES,
            used: BTreeSet::new(),
        }
    }

    /// Marks a cover as shown by a song, so that making room never takes it.
    pub(crate) fn keep(&mut self, route: &str) {
        self.used.insert(route.to_owned());
    }

    pub(crate) fn make_room(&mut self, needed: u64) -> Option<()> {
        if needed > self.limit {
            return None;
        }
        while self.bytes > self.limit - needed {
            let unused = self.oldest.iter().position(|(_, path)| {
                route_for(path).is_none_or(|(route, _)| !self.used.contains(&route))
            })?;
            let (size, path) = &self.oldest[unused];
            if let Err(error) = fs::remove_file(path)
                && error.kind() != io::ErrorKind::NotFound
            {
                return None;
            }
            let _ = fs::remove_file(small_cover_path(path));
            self.bytes -= size;
            self.oldest.remove(unused);
        }
        Some(())
    }

    pub(crate) fn persist(&mut self, bytes: &[u8]) -> Option<String> {
        let ext = art_extension(bytes)?;
        let digest = Sha256::digest(bytes);
        let hash = u128::from_be_bytes(digest[..16].try_into().expect("SHA-256 has 32 bytes"));
        let name = format!("{hash:032x}.{ext}");
        fs::create_dir_all(self.dir).ok()?;
        if !fs::symlink_metadata(self.dir).ok()?.is_dir() {
            return None;
        }
        let path = self.dir.join(&name);
        let size = bytes.len() as u64;
        let route = format!("/art/{name}");
        if let Ok(metadata) = fs::symlink_metadata(&path) {
            if !metadata.is_file() || metadata.len() != size {
                return None;
            }
            self.keep(&route);
            return Some(route);
        }
        self.make_room(size)?;
        write_asset(&path, bytes).ok()?;
        self.bytes += size;
        self.oldest.push_back((size, path));
        self.keep(&route);
        Some(route)
    }

    pub(crate) fn sidecar(&mut self, dir: &Path) -> Option<String> {
        FOLDER_COVERS.into_iter().find_map(|name| {
            let path = dir.join(name);
            let metadata = fs::symlink_metadata(&path).ok()?;
            if !metadata.is_file()
                || metadata.len() > MAX_ART_BYTES
                || super::hidden(&path, &metadata)
                || super::in_cloud(&path, &metadata)
            {
                return None;
            }
            let mut data = Vec::with_capacity(metadata.len() as usize);
            File::open(path)
                .ok()?
                .take(MAX_ART_BYTES + 1)
                .read_to_end(&mut data)
                .ok()?;
            self.persist(&data)
        })
    }
}

/// Whether one of the pictures of a folder has its content only in the cloud.
pub(crate) fn sidecar_in_cloud(dir: &Path) -> bool {
    FOLDER_COVERS.iter().any(|name| {
        let path = dir.join(name);
        fs::symlink_metadata(&path).is_ok_and(|metadata| super::in_cloud(&path, &metadata))
    })
}

fn write_asset(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let nonce = NEXT.fetch_add(1, Ordering::Relaxed);
    let temporary = path.with_extension(format!("{}.{nonce}.tmp", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let result = file.write_all(bytes);
    drop(file);
    let result = result.and_then(|()| fs::rename(&temporary, path));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// Where the small copy of a stored cover belongs: beside it, always as a JPEG. It is not a cover of its own, so a scan does
/// not list it.
pub fn small_cover_path(cover: &Path) -> PathBuf {
    cover.with_extension("small.jpg")
}

fn is_small_cover(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str()?.strip_suffix(".small.jpg"))
        .is_some_and(is_key)
}

/// The small copies in the art folder, at most one for each cover, and an empty file in the place of each that a cover was
/// tried for and did not get. They go with their cover: in [`ArtStore::make_room`], with Clear cache, and in
/// [`SmallCovers::open`] when the cover went in any other way.
#[derive(Debug)]
pub struct SmallCovers {
    bytes: u64,
    limit: u64,
}

impl SmallCovers {
    /// Counts the copies in the folder and deletes those whose cover is gone.
    pub fn open(dir: &Path) -> Self {
        let wanted: BTreeSet<PathBuf> = cached_files(dir)
            .iter()
            .map(|(.., cover)| small_cover_path(cover))
            .collect();
        let mut bytes = 0;
        for (_, size, copy) in files_in(dir, is_small_cover) {
            if wanted.contains(&copy) {
                bytes += size;
            } else {
                let _ = fs::remove_file(copy);
            }
        }
        Self {
            bytes,
            limit: MAX_SMALL_BYTES,
        }
    }

    /// Has `shrink` make the small copy of a stored cover, once and never again. Reading a cover may end the program or never
    /// come to an end, so the empty file is there before that, and without it nothing is read.
    pub fn make(&mut self, cover: &Path, shrink: impl FnOnce() -> Option<Vec<u8>>) {
        let copy = small_cover_path(cover);
        if self.bytes >= self.limit || File::create_new(&copy).is_err() {
            return;
        }
        let stored = shrink().is_none_or(|jpeg| {
            self.bytes += jpeg.len() as u64;
            write_asset(&copy, &jpeg).is_ok()
        });
        // The disk may be full, and Clear cache may have taken the cover in the meantime.
        if !stored || !cover.exists() {
            let _ = fs::remove_file(copy);
        }
    }
}

pub(crate) fn art_extension(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() as u64 > MAX_ART_BYTES {
        return None;
    }
    let (ext, (width, height)) = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        ("png", png_size(bytes)?)
    } else {
        ("jpg", jpeg_size(bytes)?)
    };
    ((1..=MAX_EDGE).contains(&width) && (1..=MAX_EDGE).contains(&height)).then_some(ext)
}

fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 33 || bytes.get(8..16)? != b"\0\0\0\rIHDR" {
        return None;
    }
    let width = u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?);
    let height = u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?);
    Some((width, height))
}

fn jpeg_size(mut bytes: &[u8]) -> Option<(u32, u32)> {
    bytes = bytes.strip_prefix(b"\xff\xd8")?;
    while let Some(rest) = bytes.strip_prefix(b"\xff") {
        let marker_start = rest.iter().position(|&byte| byte != 0xff)?;
        let (&marker, rest) = rest.get(marker_start..)?.split_first()?;
        if matches!(marker, 0 | 0xd8 | 0xd9 | 0xda) {
            return None;
        }
        if matches!(marker, 0x01 | 0xd0..=0xd7) {
            bytes = rest;
            continue;
        }
        let length = u16::from_be_bytes(rest.get(..2)?.try_into().ok()?) as usize;
        if length < 2 {
            return None;
        }
        let segment = rest.get(..length)?;
        if matches!(marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
            let height = u16::from_be_bytes(segment.get(3..5)?.try_into().ok()?);
            let width = u16::from_be_bytes(segment.get(5..7)?.try_into().ok()?);
            let components = *segment.get(7)? as usize;
            return (components > 0 && length == 8 + components * 3)
                .then_some((u32::from(width), u32::from(height)));
        }
        bytes = rest.get(length..)?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_room_from_the_oldest_cover_no_song_uses() {
        let temp = crate::tests::TempDir::new();
        let mut png = [0; 33];
        png[..16].copy_from_slice(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR");
        png[16..20].copy_from_slice(&64u32.to_be_bytes());
        png[20..24].copy_from_slice(&64u32.to_be_bytes());
        let mut earlier = ArtStore::new(temp.path());
        let used = earlier.persist(&png).unwrap();
        png[24] = 1;
        let unused = earlier.persist(&png).unwrap();
        let mut store = ArtStore::new(temp.path());
        store.limit = 66;
        store.keep(&used);
        png[24] = 2;
        let new = store.persist(&png).unwrap();
        let index = ArtIndex::open(temp.path());
        assert!(index.get(&used).is_some());
        assert!(index.get(&unused).is_none());
        assert!(index.get(&new).is_some());
        assert_eq!(store.bytes, 66);
        // With every cover in use nothing is deleted, and the next one is not kept.
        png[24] = 3;
        assert!(store.persist(&png).is_none());
        assert!(ArtIndex::open(temp.path()).get(&used).is_some());
    }

    #[test]
    fn a_small_copy_is_no_cover_and_goes_with_its_cover() {
        let temp = crate::tests::TempDir::new();
        let mut png = [0; 33];
        png[..16].copy_from_slice(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR");
        png[16..20].copy_from_slice(&64u32.to_be_bytes());
        png[20..24].copy_from_slice(&64u32.to_be_bytes());
        let route = ArtStore::new(temp.path()).persist(&png).unwrap();
        let index = ArtIndex::open(temp.path());
        let cover = &index.get(&route).unwrap().path;
        let small = small_cover_path(cover);
        let mut copies = SmallCovers::open(temp.path());
        copies.make(cover, || Some(b"copy".to_vec()));
        assert_eq!(fs::read(&small).unwrap(), b"copy");
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 2);

        assert_eq!(ArtIndex::open(temp.path()).0.len(), 1);
        let mut store = ArtStore::new(temp.path());
        assert_eq!(store.bytes, 33);
        store.limit = 33;
        store.make_room(33).unwrap();
        assert!(!cover.exists() && !small.exists());
        // Nothing is left behind for a cover that is gone by the time its copy is ready.
        for late in [Some(b"late".to_vec()), None] {
            copies.make(cover, || late);
            assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 0);
        }
    }

    #[test]
    fn a_cover_is_read_for_a_copy_only_once() {
        let temp = crate::tests::TempDir::new();
        let cover = temp.path().join("0123456789abcdef".repeat(2) + ".jpg");
        let small = small_cover_path(&cover);
        fs::write(&cover, b"cover").unwrap();
        // The empty file is there while the cover is read, in case that is the last thing the program does.
        let mut copies = SmallCovers::open(temp.path());
        copies.make(&cover, || {
            assert_eq!(fs::read(&small).unwrap(), b"");
            None
        });
        assert_eq!(fs::read(&small).unwrap(), b"");
        copies.make(&cover, || unreachable!("tried before"));
        // The same in the next run.
        let mut copies = SmallCovers::open(temp.path());
        copies.make(&cover, || unreachable!("tried in the last run"));

        // Without the empty file nothing is read. A folder of that name keeps it from being written.
        fs::remove_file(&small).unwrap();
        fs::create_dir(&small).unwrap();
        copies.make(&cover, || unreachable!("not marked as tried"));
        fs::remove_dir(&small).unwrap();
        copies.make(&cover, || Some(b"copy".to_vec()));
        assert_eq!(fs::read(&small).unwrap(), b"copy");
    }

    #[test]
    fn small_copies_are_counted_and_none_outlives_its_cover() {
        let temp = crate::tests::TempDir::new();
        let file = |name: &str| temp.path().join(name);
        let (kept, gone) = ("0123456789abcdef".repeat(2), "f".repeat(32));
        fs::write(file(&format!("{kept}.png")), b"cover").unwrap();
        fs::write(file(&format!("{kept}.small.jpg")), b"copy").unwrap();
        fs::write(file(&format!("{gone}.small.jpg")), b"left over").unwrap();
        // Not a copy's name, so it is not touched.
        fs::write(file("holiday.small.jpg"), b"not ours").unwrap();

        let mut copies = SmallCovers::open(temp.path());
        assert_eq!(copies.bytes, 4);
        assert!(!file(&format!("{gone}.small.jpg")).exists());
        assert!(file("holiday.small.jpg").exists());

        // Once the room is used up no other cover is read.
        copies.limit = 10;
        for (hash, wanted) in [("1", true), ("2", true), ("3", false)] {
            let cover = file(&format!("{}.jpg", hash.repeat(32)));
            fs::write(&cover, b"cover").unwrap();
            copies.make(&cover, || Some(b"123".to_vec()));
            assert_eq!(small_cover_path(&cover).exists(), wanted);
        }
    }

    #[test]
    fn art_checks_magic_headers_and_limits() {
        let mut png = [0; 33];
        png[..16].copy_from_slice(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR");
        png[16..20].copy_from_slice(&4096u32.to_be_bytes());
        png[20..24].copy_from_slice(&2u32.to_be_bytes());
        assert_eq!(art_extension(&png), Some("png"));
        png[16..20].copy_from_slice(&4097u32.to_be_bytes());
        assert_eq!(art_extension(&png), None);
        let mut jpeg = *b"\xff\xd8\xff\xe0\0\x04xx\xff\xc0\0\x0b\x08\0\x02\x10\0\x01\x01\x11\0";
        assert_eq!(art_extension(&jpeg), Some("jpg"));
        jpeg[16] = 1;
        assert_eq!(art_extension(&jpeg), None);
        assert_eq!(art_extension(&jpeg[..10]), None);
        assert_eq!(art_extension(b"cover.png"), None);
        let mut oversized = vec![0; MAX_ART_BYTES as usize + 1];
        oversized[..jpeg.len()].copy_from_slice(&jpeg);
        assert_eq!(art_extension(&oversized), None);
    }
}
