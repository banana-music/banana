//! Fixed demo data mirrored from the page's DEMO fixture.

use banana_core::{
    ids::{CatalogId, TrackIdentity},
    track::{PlainText, TrackMeta},
};
use banana_ipc::{LibAlbum, LibArtist, LibBanner, LibPlaylist, LibSong, LibrarySnapshot};

pub(super) fn snapshot() -> LibrarySnapshot {
    let artists: Vec<_> = [
        (
            "ar.north-hall",
            "North Hall",
            ["#34404D", "#D9DDE2", "#1C232B"],
            Some(["#3B4756", "#D6DADF", "#1C222A"]),
        ),
        (
            "ar.mira-vale",
            "Mira Vale",
            ["#8E2F22", "#F5D3A8", "#4A140E"],
            None,
        ),
        (
            "ar.june-motel",
            "June Motel",
            ["#B47A9B", "#FBE3EF", "#4C2340"],
            None,
        ),
        (
            "ar.oren-grey",
            "Oren Grey",
            ["#C4B49A", "#F1E7D6", "#4B4033"],
            None,
        ),
        (
            "ar.lina-sol",
            "Lina Sol",
            ["#8C1C24", "#EFA79F", "#3E0B10"],
            None,
        ),
        (
            "ar.elio-park",
            "Elio Park",
            ["#1E3A66", "#8EC3F0", "#0D1B33"],
            None,
        ),
        (
            "ar.mae-ellis",
            "Mae Ellis",
            ["#2C4A60", "#C7D6E2", "#142330"],
            None,
        ),
    ]
    .into_iter()
    .map(|(id, name, avatar, banner)| LibArtist {
        id: id.into(),
        name: PlainText::sanitize(name),
        avatar: avatar.map(str::to_owned),
        art: None,
        banner: banner.map(|[sky, sun, hill]| LibBanner {
            sky: sky.into(),
            sun: sun.into(),
            hill: hill.into(),
        }),
    })
    .collect();

    let mut songs = Vec::new();
    let albums = [
        (
            "al.shoreline",
            "Shoreline",
            "ar.north-hall",
            "2019-04-12",
            "Indie",
            "2026-12-10",
            &["bands", "#D9D4C7", "#8FA3B5", "#E4DFD3", "#2F3A46"][..],
            &[
                ("c001", "Low Tide", 222000),
                ("d101", "Salt Lines", 201000),
                ("c007", "Harbor", 188000),
                ("d102", "Breakwater", 236000),
                ("d103", "Gulls at Noon", 174000),
                ("d104", "Paper Boats", 249000),
                ("d105", "The Long Pier", 263000),
            ][..],
        ),
        (
            "al.live-at-dusk",
            "Live at Dusk",
            "ar.north-hall",
            "2022-10-07",
            "Indie",
            "2026-12-14",
            &["orb", "#272B33", "#111318", "#DADCE0"][..],
            &[
                ("c003", "Harbor (Live)", 312000),
                ("d111", "Breakwater (Live)", 251000),
                ("d112", "Low Tide (Live)", 240000),
                ("d113", "Lanterns", 284000),
            ][..],
        ),
        (
            "al.afterglow",
            "Afterglow",
            "ar.mira-vale",
            "2021-06-18",
            "R&B",
            "2026-12-02",
            &["orb", "#C9573F", "#7A1F16", "#F6D5AE"][..],
            &[
                ("c002", "Blue Hour", 247000),
                ("d121", "Slow Burn", 213000),
                ("d122", "Satin", 198000),
                ("d123", "Late Bloom", 231000),
                ("d124", "Ember", 205000),
            ][..],
        ),
        (
            "al.daydreams",
            "Daydreams",
            "ar.june-motel",
            "2018-08-17",
            "Dream pop",
            "2026-12-12",
            &["sunset", "#E7AACA", "#FBEFC9", "#5F3B7B"][..],
            &[
                ("c004", "Soft Focus", 195000),
                ("d131", "Polaroid", 182000),
                ("d132", "Pool Lights", 226000),
                ("d133", "Sleepwalk", 240000),
            ][..],
        ),
        (
            "al.distance",
            "Distance",
            "ar.oren-grey",
            "2020-02-28",
            "Folk",
            "2026-11-20",
            &["slope", "#C6A27E", "#5B3E2F", "#F2E7D3"][..],
            &[
                ("c005", "Northbound", 282000),
                ("d141", "Mile Markers", 219000),
                ("d142", "Two Rivers", 255000),
            ][..],
        ),
        (
            "al.bloom",
            "Bloom",
            "ar.lina-sol",
            "2023-05-05",
            "Soul",
            "2026-12-08",
            &["sunset", "#B3262E", "#F0ADA3", "#4A0F15"][..],
            &[
                ("c006", "Velvet Sky", 239000),
                ("d151", "Honey Light", 207000),
                ("d152", "Petals", 188000),
                ("d153", "Open Window", 221000),
            ][..],
        ),
        (
            "al.satellites",
            "Satellites",
            "ar.elio-park",
            "2017-09-22",
            "Electronic",
            "2026-12-15",
            &["arch", "#1D3A6A", "#8EC5F2", "#0D1A33"][..],
            &[
                ("c008", "In Orbit", 242000),
                ("d161", "Telemetry", 266000),
                ("d162", "Low Earth", 230000),
                ("d163", "Signal", 199000),
            ][..],
        ),
        (
            "al.morning-air",
            "Morning Air",
            "ar.mae-ellis",
            "2024-03-15",
            "Folk pop",
            "2026-12-05",
            &["slope", "#9DB6C9", "#2E4A62", "#F2F2EF"][..],
            &[
                ("c009", "First Light", 203000),
                ("d171", "Kettle Song", 176000),
                ("d172", "Dew", 194000),
            ][..],
        ),
    ]
    .into_iter()
    .map(
        |(id, title, artist, released, genre, added, cover, tracks)| {
            let song_ids = tracks
                .iter()
                .map(|&(song_id, title, duration_ms)| {
                    songs.push(LibSong {
                        genre_names: Vec::new(),
                        id: song_id.into(),
                        title: PlainText::sanitize(title),
                        artist_id: artist.into(),
                        performer: None,
                        album_id: id.into(),
                        duration_ms,
                        identity: TrackIdentity::Catalog(
                            CatalogId::new(song_id).expect("static demo song id is valid"),
                        ),
                        unplayable: None,
                    });
                    song_id.into()
                })
                .collect();
            LibAlbum {
                id: id.into(),
                title: PlainText::sanitize(title),
                artist_id: artist.into(),
                released: released.into(),
                genre: PlainText::sanitize(genre),
                added: added.into(),
                cover: cover.iter().map(|&value| value.into()).collect(),
                song_ids,
                collection: true,
                single: false,
                art: None,
            }
        },
    )
    .collect();

    let playlists = [
        (
            "pl.golden-hour",
            "Golden Hour",
            &["sunset", "#E8875A", "#FEDD8A", "#3E2D55"][..],
            &[
                "c001", "c002", "c003", "c004", "c005", "c006", "c007", "c008", "c009",
            ][..],
        ),
        (
            "pl.night-drive",
            "Night Drive",
            &["orb", "#251E42", "#130F24", "#F0A28C"][..],
            &["c008", "c005", "c002", "c003"][..],
        ),
        (
            "pl.sunday-slow",
            "Sunday Slow",
            &["bands", "#3A4452", "#C0392B", "#E9E3D6", "#1A1F26"][..],
            &["c004", "c009", "c006", "c001"][..],
        ),
    ]
    .into_iter()
    .map(|(id, title, cover, songs)| LibPlaylist {
        id: id.into(),
        title: PlainText::sanitize(title),
        cover: cover.iter().map(|&value| value.into()).collect(),
        song_ids: songs.iter().map(|&id| id.into()).collect(),
    })
    .collect();

    let related = artists
        .iter()
        .map(|artist| {
            let others = artists
                .iter()
                .filter(|other| other.id != artist.id)
                .map(|other| other.id.clone())
                .collect();
            (artist.id.clone(), others)
        })
        .collect();

    LibrarySnapshot {
        demo: true,
        artists,
        albums,
        songs,
        playlists,
        related,
    }
}

pub(super) fn track(library: &LibrarySnapshot, song: &LibSong) -> Option<TrackMeta> {
    let artist = library
        .artists
        .iter()
        .find(|artist| artist.id == song.artist_id)?;
    let album = library
        .albums
        .iter()
        .find(|album| album.id == song.album_id)?;
    Some(TrackMeta {
        identity: song.identity.clone(),
        library_id: None,
        title: song.title.clone(),
        artist: song.performer.as_ref().unwrap_or(&artist.name).clone(),
        album: Some(album.title.clone()),
        duration_ms: Some(song.duration_ms),
    })
}
