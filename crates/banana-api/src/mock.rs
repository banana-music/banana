//! Synthetic Apple catalog and library fixtures. No network and no captured
//! Apple responses.

use crate::{ApiError, AppleCatalog, AppleLibrary, Page, PageCursor};
use banana_core::ids::{CatalogId, LibraryId, SourceId, StorefrontId, TrackIdentity};
use banana_core::track::{PlainText, SourceKind, SourceRef, TrackMeta};
use std::cell::{OnceCell, RefCell};
use std::collections::VecDeque;

const DEFAULT_STOREFRONT: &str = "us";
const COLLECTION_PAGE_SIZE: usize = 25;
const GENERATED_LIBRARY_TRACKS: usize = 50_000;

#[derive(Debug)]
struct CollectionFixture {
    source: SourceRef,
    tracks: Vec<TrackMeta>,
}

/// Deterministic mock of the Apple catalog and library endpoints.
#[derive(Debug, Default)]
pub struct MockAppleCatalog {
    storefront: Option<StorefrontId>,
    songs: Vec<TrackMeta>,
    collections: Vec<CollectionFixture>,
    /// Made at the first use: the 50,000 songs of [`Self::demo`] take time and memory, and Local mode never asks for them.
    library: OnceCell<Vec<TrackMeta>>,
    generated: bool,
    failures: RefCell<VecDeque<ApiError>>,
}

impl MockAppleCatalog {
    /// The 9 fictional songs and 3 collections of Draft 7, plus one
    /// LibraryUpload-only track, one library track that maps to a catalog ID,
    /// one track titled `Say "Hi" & <Wave>`, and a 50,000-track generated library.
    pub fn demo() -> Self {
        let songs = draft_seven_songs();
        let collections = draft_seven_collections(&songs);
        Self {
            storefront: Some(storefront_id(DEFAULT_STOREFRONT)),
            songs,
            collections,
            library: OnceCell::new(),
            generated: true,
            failures: RefCell::new(VecDeque::new()),
        }
    }

    /// Makes the next API call return `err` instead of a result.
    pub fn fail_next(&mut self, err: ApiError) {
        self.failures.borrow_mut().push_back(err);
    }

    /// The 9 fictional Draft 7 catalog songs in catalog order.
    pub fn catalog_songs(&self) -> &[TrackMeta] {
        &self.songs
    }

    /// The 3 fictional Draft 7 collections as source references.
    pub fn collection_refs(&self) -> Vec<SourceRef> {
        self.collections.iter().map(|c| c.source.clone()).collect()
    }

    /// Number of library songs the demo fixture serves.
    pub fn library_len(&self) -> usize {
        self.library().len()
    }

    fn library(&self) -> &[TrackMeta] {
        self.library.get_or_init(|| {
            if self.generated {
                demo_library(&self.songs)
            } else {
                Vec::new()
            }
        })
    }

    fn take_failure(&self) -> Result<(), ApiError> {
        match self.failures.borrow_mut().pop_front() {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    fn effective_storefront(&self) -> StorefrontId {
        self.storefront
            .clone()
            .unwrap_or_else(|| storefront_id(DEFAULT_STOREFRONT))
    }

    fn check_storefront(&self, storefront: &StorefrontId) -> Result<(), ApiError> {
        if *storefront == self.effective_storefront() {
            Ok(())
        } else {
            Err(ApiError::NotFound)
        }
    }
}

impl AppleCatalog for MockAppleCatalog {
    fn storefront(&self) -> Result<StorefrontId, ApiError> {
        self.take_failure()?;
        Ok(self.effective_storefront())
    }

    fn search_songs(
        &self,
        storefront: &StorefrontId,
        term: &str,
        limit: u8,
        offset: u32,
    ) -> Result<Page<TrackMeta>, ApiError> {
        self.take_failure()?;
        self.check_storefront(storefront)?;
        let needle = term.trim().to_lowercase();
        if needle.is_empty() || limit == 0 {
            return Ok(Page {
                items: Vec::new(),
                next: None,
            });
        }
        let matches: Vec<&TrackMeta> = self
            .songs
            .iter()
            .filter(|song| song_matches(song, &needle))
            .collect();
        let start = (offset as usize).min(matches.len());
        let end = start.saturating_add(usize::from(limit)).min(matches.len());
        let items: Vec<TrackMeta> = matches[start..end].iter().map(|s| (*s).clone()).collect();
        let next = if end < matches.len() {
            Some(cursor_for(&format!("/v1/mock/search?offset={end}")))
        } else {
            None
        };
        Ok(Page { items, next })
    }

    fn collection_tracks(
        &self,
        storefront: &StorefrontId,
        source: &SourceRef,
        cursor: Option<&PageCursor>,
    ) -> Result<Page<TrackMeta>, ApiError> {
        self.take_failure()?;
        self.check_storefront(storefront)?;
        let fixture = self
            .collections
            .iter()
            .find(|c| c.source.id == source.id && c.source.kind == source.kind)
            .ok_or(ApiError::NotFound)?;
        let start = match cursor {
            Some(c) => parse_offset(c.as_str())?,
            None => 0,
        };
        let total = fixture.tracks.len();
        let start = start.min(total);
        let end = start.saturating_add(COLLECTION_PAGE_SIZE).min(total);
        let items = fixture.tracks[start..end].to_vec();
        let next = if end < total {
            Some(cursor_for(&format!(
                "/v1/mock/collections/{}?offset={end}",
                fixture.source.id.as_str()
            )))
        } else {
            None
        };
        Ok(Page { items, next })
    }
}

impl AppleLibrary for MockAppleCatalog {
    fn library_songs(
        &self,
        cursor: Option<&PageCursor>,
        limit: u16,
    ) -> Result<Page<TrackMeta>, ApiError> {
        self.take_failure()?;
        if limit == 0 {
            return Ok(Page {
                items: Vec::new(),
                next: None,
            });
        }
        let start = match cursor {
            Some(c) => parse_offset(c.as_str())?,
            None => 0,
        };
        let total = self.library().len();
        let start = start.min(total);
        let end = start.saturating_add(usize::from(limit)).min(total);
        let items = self.library()[start..end].to_vec();
        let next = if end < total {
            Some(cursor_for(&format!("/v1/mock/library/songs?offset={end}")))
        } else {
            None
        };
        Ok(Page { items, next })
    }

    fn library_fingerprint(&self) -> Result<Option<String>, ApiError> {
        self.take_failure()?;
        let keys: Vec<String> = self
            .library()
            .iter()
            .take(crate::FINGERPRINT_SONGS)
            .map(|track| match &track.library_id {
                Some(id) => id.as_str().to_owned(),
                None => track.identity.as_key(),
            })
            .collect();
        Ok(crate::library_fingerprint_of(
            keys.iter().map(String::as_str),
        ))
    }
}

#[cfg(test)]
impl MockAppleCatalog {
    /// Test-only fixture with a caller-supplied library and no catalog songs.
    pub(crate) fn with_library(library: Vec<TrackMeta>) -> Self {
        Self {
            storefront: Some(storefront_id(DEFAULT_STOREFRONT)),
            songs: Vec::new(),
            collections: Vec::new(),
            library: OnceCell::from(library),
            generated: false,
            failures: RefCell::new(VecDeque::new()),
        }
    }
}

/// Stable string form of an identity for hashing.
trait IdentityKey {
    fn as_key(&self) -> String;
}

impl IdentityKey for TrackIdentity {
    fn as_key(&self) -> String {
        match self {
            TrackIdentity::Catalog(id) => format!("catalog:{}", id.as_str()),
            TrackIdentity::LibraryUpload(id) => format!("upload:{}", id.as_str()),
            TrackIdentity::Local(id) => format!("local:{}", id.as_str()),
            TrackIdentity::SoundCloud(id) => format!("soundcloud:{}", id.as_str()),
            TrackIdentity::Addon(track) => format!("addon:{}:{}", track.source(), track.id()),
        }
    }
}

fn cursor_for(path: &str) -> PageCursor {
    PageCursor::new(path)
        .unwrap_or_else(|_| PageCursor::new("/v1/mock/overflow").expect("static cursor is valid"))
}

fn parse_offset(path: &str) -> Result<usize, ApiError> {
    let raw = path
        .rsplit_once("offset=")
        .map(|(_, v)| v)
        .ok_or(ApiError::Decode)?;
    raw.parse::<usize>().map_err(|_| ApiError::Decode)
}

fn song_matches(song: &TrackMeta, needle_lower: &str) -> bool {
    if song.title.as_str().to_lowercase().contains(needle_lower) {
        return true;
    }
    if song.artist.as_str().to_lowercase().contains(needle_lower) {
        return true;
    }
    match &song.album {
        Some(album) => album.as_str().to_lowercase().contains(needle_lower),
        None => false,
    }
}

fn storefront_id(value: &str) -> StorefrontId {
    StorefrontId::new(value).expect("static storefront is valid")
}

fn catalog_id(value: &str) -> CatalogId {
    CatalogId::new(value).expect("static catalog id is valid")
}

fn library_id(value: &str) -> LibraryId {
    LibraryId::new(value).expect("static library id is valid")
}

fn plain(value: &str) -> PlainText {
    PlainText::sanitize(value)
}

fn catalog_song(id: &str, title: &str, artist: &str, album: &str, duration_ms: u32) -> TrackMeta {
    TrackMeta {
        identity: TrackIdentity::Catalog(catalog_id(id)),
        library_id: None,
        title: plain(title),
        artist: plain(artist),
        album: Some(plain(album)),
        duration_ms: Some(duration_ms),
    }
}

fn draft_seven_songs() -> Vec<TrackMeta> {
    vec![
        catalog_song("c001", "Low Tide", "North Hall", "Shoreline", 222_000),
        catalog_song("c002", "Blue Hour", "Mira Vale", "Afterglow", 247_000),
        catalog_song(
            "c003",
            "Harbor (Live)",
            "North Hall",
            "Live at Dusk",
            312_000,
        ),
        catalog_song("c004", "Soft Focus", "June Motel", "Daydreams", 195_000),
        catalog_song("c005", "Northbound", "Oren Grey", "Distance", 282_000),
        catalog_song("c006", "Velvet Sky", "Lina Sol", "Bloom", 239_000),
        catalog_song("c007", "Harbor", "North Hall", "Shoreline", 188_000),
        catalog_song("c008", "In Orbit", "Elio Park", "Satellites", 242_000),
        catalog_song("c009", "First Light", "Mae Ellis", "Morning Air", 203_000),
    ]
}

fn draft_seven_collections(songs: &[TrackMeta]) -> Vec<CollectionFixture> {
    let playlist = |id: &str, title: &str, picks: &[usize]| CollectionFixture {
        source: SourceRef {
            kind: SourceKind::Playlist,
            id: SourceId::new(id).expect("static source id is valid"),
            title: plain(title),
        },
        tracks: picks.iter().map(|&i| songs[i].clone()).collect(),
    };
    vec![
        playlist(
            "pl.golden-hour",
            "Golden Hour",
            &[0, 1, 2, 3, 4, 5, 6, 7, 8],
        ),
        playlist("pl.night-drive", "Night Drive", &[7, 4, 1, 2]),
        playlist("pl.sunday-slow", "Sunday Slow", &[3, 8, 5, 0]),
    ]
}

fn demo_library(songs: &[TrackMeta]) -> Vec<TrackMeta> {
    let mut library = Vec::with_capacity(GENERATED_LIBRARY_TRACKS + 3);

    // 1. Upload with no catalog ID: identity is LibraryUpload only.
    library.push(TrackMeta {
        identity: TrackIdentity::LibraryUpload(library_id("i.upload0001")),
        library_id: Some(library_id("i.upload0001")),
        title: plain("Basement Tape (Upload)"),
        artist: plain("Local Upload"),
        album: None,
        duration_ms: Some(191_000),
    });

    // 2. Library item that maps to a catalog recording: identity is Catalog,
    //    so it deduplicates against the same song found in catalog search.
    library.push(TrackMeta {
        identity: TrackIdentity::Catalog(catalog_id("c001")),
        library_id: Some(library_id("i.map0001")),
        title: songs[0].title.clone(),
        artist: songs[0].artist.clone(),
        album: songs[0].album.clone(),
        duration_ms: songs[0].duration_ms,
    });

    // 3. Literal title that must survive sanitizing untouched.
    library.push(TrackMeta {
        identity: TrackIdentity::Catalog(catalog_id("c100")),
        library_id: Some(library_id("i.literal0001")),
        title: plain("Say \"Hi\" & <Wave>"),
        artist: plain("Quote Marks"),
        album: Some(plain("Punctuation")),
        duration_ms: Some(180_000),
    });

    // 4. Generated 50,000-track library.
    for i in 0..GENERATED_LIBRARY_TRACKS {
        let lib_id = format!("i.g{i:06}");
        let title = format!("Generated Song {i:05}");
        let artist = format!("Studio {}", i % 40);
        let album = format!("Volume {}", i % 200);
        let duration_ms = 120_000 + (i as u32 % 180) * 1_000;
        library.push(TrackMeta {
            identity: TrackIdentity::Catalog(catalog_id(&format!("g{i:06}"))),
            library_id: Some(library_id(&lib_id)),
            title: plain(&title),
            artist: plain(&artist),
            album: Some(plain(&album)),
            duration_ms: Some(duration_ms),
        });
    }

    library
}
