//! Tests for the Apple Music JSON parser. Every fixture is synthetic: invented ids, names and URLs, no recorded response.

use crate::ApiError;
use crate::apple_json::*;
use banana_core::ids::{CatalogId, TrackIdentity};
use serde_json::{Value, json};

mod artists;
mod artwork;
mod browse;
mod charts;
mod library;
mod next_links;
mod recommendations;
mod search;
mod shape;
mod songs;
mod text;
mod track_pages;

const ART: &str = "https://is1-ssl.mzstatic.com/image/thumb/Music/test/{w}x{h}bb.jpg";

fn song_with(id: &str, attrs: Value) -> Value {
    json!({
        "id": id,
        "type": "songs",
        "href": format!("/v1/catalog/us/songs/{id}"),
        "attributes": attrs,
    })
}

fn attrs(id: &str, name: &str) -> Value {
    json!({
        "name": name,
        "artistName": "Test Artist",
        "albumName": "Test Album",
        "durationInMillis": 215_000,
        "genreNames": ["Pop"],
        "releaseDate": "2020-01-01",
        "artwork": {"width": 3000, "height": 3000, "url": ART, "bgColor": "ffffff"},
        "playParams": {"id": id, "kind": "song"},
        "url": "https://music.apple.com/us/song/test/1"
    })
}

fn song(id: &str, name: &str) -> Value {
    song_with(id, attrs(id, name))
}

/// A song whose attribute `key` is replaced by `value` (or removed when `value` is `None`).
fn song_changed(key: &str, value: Option<Value>) -> Value {
    let mut a = attrs("100", "Name");
    match value {
        Some(v) => a[key] = v,
        None => {
            a.as_object_mut().expect("object").remove(key);
        }
    }
    song_with("100", a)
}

fn search(items: Vec<Value>) -> Value {
    json!({
        "results": {"songs": {
            "href": "/v1/catalog/us/search?types=songs&term=test",
            "next": "/v1/catalog/us/search?offset=25&term=test&types=songs",
            "data": items
        }},
        "meta": {"results": {"order": ["songs"], "rawOrder": ["songs"]}}
    })
}

fn data(items: Vec<Value>) -> Value {
    json!({"data": items})
}

fn only(items: Vec<Value>) -> SongList {
    parse_songs(&data(items)).expect("parses")
}

// ---------- hostile text ----------

fn title_of(raw: &str) -> Option<String> {
    only(vec![song_changed("name", Some(json!(raw)))])
        .songs
        .first()
        .map(|s| s.track.title.as_str().to_owned())
}

// ---------- cursor ----------

fn next_offset_of(next: Value) -> (Option<u32>, usize) {
    let mut v = search(vec![song("1", "A")]);
    v["results"]["songs"]["next"] = next;
    let list = parse_search_songs(&v).expect("parses");
    (list.next_offset, list.songs.len())
}

// ========== Home and Library browse parsers ==========

fn lib_song_item(id: &str, name: &str, catalog_id: Option<&str>) -> Value {
    let mut play = json!({"kind": "song", "id": id, "isLibrary": true});
    if let Some(catalog) = catalog_id {
        play["catalogId"] = json!(catalog);
    }
    json!({
        "id": id,
        "type": "library-songs",
        "attributes": {
            "name": name,
            "artistName": "Library Artist",
            "albumName": "Library Album",
            "durationInMillis": 180_000,
            "inFavorites": true,
            "artwork": {"url": ART},
            "playParams": play,
        }
    })
}

fn catalog_album_item(id: &str, name: &str) -> Value {
    json!({
        "id": id,
        "type": "albums",
        "attributes": {"name": name, "artistName": "Album Artist", "trackCount": 12, "artwork": {"url": ART}}
    })
}

fn library_album_item(id: &str, name: &str) -> Value {
    json!({
        "id": id,
        "type": "library-albums",
        "attributes": {"name": name, "artistName": "Library Album Artist", "trackCount": 9}
    })
}

fn catalog_playlist_item(id: &str, name: &str) -> Value {
    json!({
        "id": id,
        "type": "playlists",
        "attributes": {"name": name, "curatorName": "Apple Music", "trackCount": 30, "artwork": {"url": ART}}
    })
}

fn library_artist_item(id: &str, name: &str, favorite: Option<bool>) -> Value {
    let mut attrs = json!({"name": name});
    if let Some(favorite) = favorite {
        attrs["inFavorites"] = json!(favorite);
    }
    json!({"id": id, "type": "library-artists", "attributes": attrs})
}

fn library_playlist_item(id: &str, name: &str, full: bool) -> Value {
    let mut attrs = json!({"name": name});
    if full {
        attrs["curatorName"] = json!("Curator");
        attrs["canEdit"] = json!(true);
        attrs["hasCatalog"] = json!(false);
        attrs["isPublic"] = json!(true);
        attrs["dateAdded"] = json!("2026-12-01T10:00:00Z");
        attrs["trackCount"] = json!(42);
        attrs["artwork"] = json!({"url": ART});
    }
    json!({"id": id, "type": "library-playlists", "attributes": attrs})
}

fn browse_page(items: Vec<Value>, next: Option<&str>) -> Value {
    let mut page = json!({"data": items});
    if let Some(next) = next {
        page["next"] = json!(next);
    }
    page
}

// ---------- artist references and the artist page ----------

fn with_artist(id: &str, artist: Value) -> Value {
    let mut item = song(id, "Name");
    item["relationships"] = json!({"artists": {"href": "x", "data": [artist]}});
    item
}

fn album_item(id: &str, name: &str, date: &str) -> Value {
    json!({
        "id": id, "type": "albums",
        "attributes": {"name": name, "artistName": "Test Artist", "releaseDate": date, "trackCount": 12,
            "artwork": {"url": ART, "width": 1000, "height": 1000}}
    })
}

// ---------- the artist page design: dates, latest release, similar artists ----------

fn artist_item(id: &str, name: &str) -> Value {
    json!({
        "id": id, "type": "artists",
        "attributes": {"name": name, "artwork": {"url": ART, "width": 1000, "height": 1000}}
    })
}

// ---------- catalog search across four kinds ----------

fn playlist_item(id: &str, name: &str) -> Value {
    json!({
        "id": id, "type": "playlists",
        "attributes": {"name": name, "curatorName": "Apple Music Gaming",
            "artwork": {"url": ART, "width": 1000, "height": 1000}}
    })
}

#[test]
fn in_favorites_answers_only_for_the_song_asked_and_only_with_a_boolean() {
    let of = |flag: Value| {
        json!({"data": [
            {"id": "2", "attributes": {"inFavorites": true}},
            {"id": "1", "attributes": {"inFavorites": flag}}
        ]})
    };
    assert_eq!(in_favorites(&of(json!(true)), "1"), Some(true));
    assert_eq!(in_favorites(&of(json!(false)), "1"), Some(false));
    for flag in [json!(null), json!("true"), json!(1)] {
        assert_eq!(in_favorites(&of(flag), "1"), None);
    }
    for answer in [
        json!(null),
        json!({}),
        json!({"data": {}}),
        json!({"data": [{"id": "1"}]}),
    ] {
        assert_eq!(in_favorites(&answer, "1"), None);
    }
    assert_eq!(in_favorites(&of(json!(true)), "3"), None);
}
