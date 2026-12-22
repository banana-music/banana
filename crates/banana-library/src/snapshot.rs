use crate::{
    ArtIndex, LocalLibrary, PathIndex, ScanCache, local_id,
    media::{self, Track},
};
use banana_core::ids::{LocalId, TrackIdentity};
use banana_ipc::{LibAlbum, LibArtist, LibSong};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

const KINDS: [&str; 5] = ["sunset", "arch", "bands", "orb", "slope"];
const PALETTE: [[&str; 3]; 5] = [
    ["#E8875A", "#FEDD8A", "#3E2D55"],
    ["#203B40", "#91BEAB", "#F1BE79"],
    ["#63475F", "#DE997F", "#F6DCA9"],
    ["#323A55", "#9AC2DD", "#D9946D"],
    ["#554530", "#C89C5C", "#FAEBC3"],
];

struct Song<'a> {
    record: &'a Track,
    id: LocalId,
    path: &'a Path,
    folder_art: Option<&'a str>,
}

pub(crate) fn build(cache: &ScanCache, art_dir: &Path) -> (LocalLibrary, PathIndex, ArtIndex) {
    let mut library = LocalLibrary::default();
    let mut paths = PathIndex::default();
    let mut art = ArtIndex::open(art_dir);
    let mut groups = BTreeMap::<String, BTreeMap<String, Vec<Song<'_>>>>::new();
    for (path, entry) in &cache.records {
        if let Ok(track) = &entry.track
            && let Some(id) = local_id(path)
        {
            groups
                .entry(track.album_artist.as_str().to_lowercase())
                .or_default()
                .entry(track.album.as_str().to_lowercase())
                .or_default()
                .push(Song {
                    record: track,
                    id,
                    path,
                    folder_art: entry.folder_art.as_deref(),
                });
        }
    }
    let mut art_routes = BTreeSet::new();
    for (artist_key, albums) in groups {
        let artist_id = group_id("ar", &[&artist_key]);
        let mut artist = None::<LibArtist>;
        let mut artist_order = Vec::new();
        for (album_key, mut group) in albums {
            group.sort_by(|a, b| {
                (a.record.disc, a.record.track, a.path.file_name(), a.path).cmp(&(
                    b.record.disc,
                    b.record.track,
                    b.path.file_name(),
                    b.path,
                ))
            });
            let first = group
                .first()
                .expect("inserting a group also inserts a song")
                .record;
            let album_id = group_id("al", &[&artist_key, &album_key]);
            let embedded = group
                .iter()
                .filter_map(|song| song.record.embedded_art.as_deref());
            let folder = group.iter().filter_map(|song| song.folder_art);
            // The scan that built the cache says which picture comes first; the other is the fallback.
            let ordered: Vec<&str> = if cache.folder_art_first {
                folder.chain(embedded).collect()
            } else {
                embedded.chain(folder).collect()
            };
            let album_art = ordered
                .into_iter()
                .find(|route| art.get(route).is_some())
                .map(str::to_owned);
            let artist = artist.get_or_insert_with(|| LibArtist {
                id: artist_id.clone(),
                name: first.album_artist.clone(),
                avatar: colors(&artist_id).map(str::to_owned),
                banner: None,
                art: None,
            });
            if let Some(route) = &album_art {
                art_routes.insert(route.clone());
                if artist.art.is_none() {
                    artist.art = Some(route.clone());
                }
            }
            let song_ids: Vec<_> = group
                .iter()
                .map(|song| song.id.as_str().to_owned())
                .collect();
            artist_order.extend(song_ids.iter().cloned());
            library.albums.push(LibAlbum {
                id: album_id.clone(),
                title: first.album.clone(),
                artist_id: artist_id.clone(),
                released: first.released.clone(),
                genre: first.genre.clone(),
                added: String::new(),
                cover: cover(&album_id),
                song_ids,
                collection: true,
                art: album_art,
            });
            for song in group {
                let title = song.record.title.clone();
                let id = song.id.as_str().to_owned();
                let unplayable = media::is_opus(song.path).then(|| "opus".to_owned());
                paths.0.insert(id.clone(), song.path.to_owned());
                library.songs.push(LibSong {
                    genre_names: [song.record.genre.clone()]
                        .into_iter()
                        .filter(|genre| !genre.as_str().is_empty() && genre.as_str().len() <= 96)
                        .collect(),
                    id,
                    title,
                    artist_id: artist_id.clone(),
                    album_id: album_id.clone(),
                    duration_ms: song.record.duration_ms,
                    identity: TrackIdentity::Local(song.id),
                    unplayable,
                });
            }
        }
        if let Some(artist) = artist {
            library.artists.push(artist);
        }
        library.library_order.extend(artist_order.iter().cloned());
        library.artist_order.insert(artist_id, artist_order);
    }
    library.songs.sort_unstable_by(|a, b| a.id.cmp(&b.id));
    art.retain(&art_routes);
    (library, paths, art)
}

fn group_id(prefix: &str, fields: &[&str]) -> String {
    let mut hasher = Sha256::new();
    for (index, field) in fields.iter().enumerate() {
        if index > 0 {
            hasher.update([0]);
        }
        hasher.update(field.as_bytes());
    }
    let digest = hasher.finalize();
    let hash = u64::from_be_bytes(digest[..8].try_into().expect("SHA-256 has 32 bytes"));
    format!("{prefix}.{hash:016x}")
}

fn cover(id: &str) -> Vec<String> {
    let kind = KINDS[usize::from(Sha256::digest(id)[0]) % KINDS.len()];
    [kind]
        .into_iter()
        .chain(colors(id))
        .map(str::to_owned)
        .collect()
}

fn colors(id: &str) -> [&'static str; 3] {
    PALETTE[usize::from(Sha256::digest(id)[1]) % PALETTE.len()]
}
