//! Library songs, albums, artists and playlists, and their tracks.

use super::*;

/// A song in the listener's library. A catalog-mapped row has a `Catalog` identity plus its library id; an upload-only row
/// has a `LibraryUpload` identity and stays visible with [`LibrarySong::is_playable`] false. Only `playParams.catalogId`
/// confirms a mapping; a title, artist or duration never does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibrarySong {
    pub track: TrackMeta,
    pub genre_names: Vec<PlainText>,
    /// Apple's `inFavorites` flag: `Some(true)` or `Some(false)` only when Apple sent a boolean; missing or null is `None`.
    pub in_favorites: Option<bool>,
    pub artwork: Option<ArtworkTemplate>,
}

impl LibrarySong {
    /// Only a row Apple mapped to a catalog song can be played through the catalog engine; uploads stay visible.
    pub fn is_playable(&self) -> bool {
        matches!(self.track.identity, TrackIdentity::Catalog(_))
    }
}

/// One library album card. Its id is the library id, never mixed up with a catalog id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryAlbum {
    pub library_id: LibraryId,
    pub title: PlainText,
    pub artist: Option<PlainText>,
    pub artwork: Option<ArtworkTemplate>,
    pub track_count: Option<u32>,
}

/// One library artist card. The documented library artist attributes name the artist and may flag a favorite; no
/// artwork is promised by the API contract, so a missing image is normal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryArtist {
    pub library_id: LibraryId,
    pub name: PlainText,
    /// Apple's `inFavorites` flag: `Some(true)` or `Some(false)` only when Apple sent a boolean; missing or null is `None`.
    pub in_favorites: Option<bool>,
    /// Artwork Apple supplied directly or on the included catalog artist, when present.
    pub artwork: Option<ArtworkTemplate>,
}

/// One library playlist card. Optional flags stay `None` when Apple omits them; a missing `canEdit` is never treated as false.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryPlaylist {
    pub library_id: LibraryId,
    pub title: PlainText,
    pub curator: Option<PlainText>,
    pub can_edit: Option<bool>,
    /// Whether the listener may delete it. Apple does not document this flag, so anything but a boolean is `None`.
    pub can_delete: Option<bool>,
    pub has_catalog: Option<bool>,
    pub is_public: Option<bool>,
    pub date_added: Option<PlainText>,
    pub artwork: Option<ArtworkTemplate>,
    pub track_count: Option<u32>,
}

/// What a library playlist holds beside its name, read right before a rename so that Apple gets it back unchanged.
#[derive(Clone, PartialEq, Eq)]
pub struct LibraryPlaylistDetails {
    pub can_edit: Option<bool>,
    pub is_public: Option<bool>,
    /// The whole text as Apple keeps it, with its line breaks.
    pub description: Option<String>,
}

/// The description is the listener's own text, so it is left out.
impl std::fmt::Debug for LibraryPlaylistDetails {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LibraryPlaylistDetails")
            .field("can_edit", &self.can_edit)
            .field("is_public", &self.is_public)
            .finish_non_exhaustive()
    }
}

/// One entry of a library playlist as Apple keeps it, for sending the whole list back in another order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaylistEntry {
    pub library_id: LibraryId,
    /// A music video. Everything else a playlist holds here is a song.
    pub video: bool,
    /// The catalog song it stands for, when Apple says so.
    pub catalog: Option<CatalogId>,
}

/// One page of the entries of a library playlist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaylistOrderPage {
    pub entries: Vec<PlaylistEntry>,
    pub total: Option<u32>,
    /// Whether another page follows, right behind this one.
    pub more: bool,
}

/// One page of the listener's library songs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibrarySongsPage {
    pub songs: Vec<LibrarySong>,
    pub unsupported: usize,
    pub malformed: usize,
    pub next_offset: Option<u32>,
    pub total: Option<u32>,
}

/// One page of the listener's library albums.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryAlbumsPage {
    pub albums: Vec<LibraryAlbum>,
    pub unsupported: usize,
    pub malformed: usize,
    pub next_offset: Option<u32>,
    pub total: Option<u32>,
}

/// One page of the listener's library artists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryArtistsPage {
    pub artists: Vec<LibraryArtist>,
    pub unsupported: usize,
    pub malformed: usize,
    pub next_offset: Option<u32>,
    pub total: Option<u32>,
}

/// One page of the listener's library playlists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryPlaylistsPage {
    pub playlists: Vec<LibraryPlaylist>,
    pub unsupported: usize,
    pub malformed: usize,
    pub next_offset: Option<u32>,
    pub total: Option<u32>,
}

pub(super) fn library_song_from(obj: &Map<String, Value>) -> Option<LibrarySong> {
    let id = obj
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| is_apple_resource_id(s))?;
    let library_id = LibraryId::new(id).ok()?;
    let attrs = obj.get("attributes").and_then(Value::as_object)?;
    let title = clean_required(attrs, "name")?;
    // An upload may name no artist. The song is still the listener's, so it is listed with an empty one.
    let artist = clean_optional(attrs, "artistName")
        .ok()?
        .unwrap_or_else(|| clean_text(""));
    let album = clean_optional(attrs, "albumName").ok()?;
    let duration_ms = optional_duration(attrs).ok()?;
    let in_favorites = optional_bool_field(attrs, "inFavorites").ok()?;
    let mut catalog_id: Option<CatalogId> = None;
    match attrs.get("playParams") {
        None | Some(Value::Null) => {}
        Some(Value::Object(params)) => {
            if let Some(kind) = params.get("kind") {
                if kind.as_str() != Some("song") {
                    return None;
                }
            }
            if let Some(play_id) = params.get("id") {
                if play_id.as_str() != Some(library_id.as_str()) {
                    return None;
                }
            }
            if let Some(is_library) = params.get("isLibrary") {
                if is_library.as_bool() != Some(true) {
                    return None;
                }
            }
            match params.get("catalogId") {
                None | Some(Value::Null) => {}
                Some(Value::String(mapped)) if is_catalog_song_id(mapped) => {
                    catalog_id = Some(CatalogId::new(mapped).ok()?);
                }
                // A mapping Apple supplies that is not a usable catalog song id is broken, not guessed away.
                Some(_) => return None,
            }
        }
        Some(_) => return None,
    }
    let identity = TrackIdentity::from_apple(catalog_id, Some(library_id.clone()))?;
    Some(LibrarySong {
        track: TrackMeta {
            identity,
            library_id: Some(library_id),
            title,
            artist,
            album,
            duration_ms,
        },
        in_favorites,
        genre_names: songs::song_genres(attrs),
        artwork: artwork_of(attrs),
    })
}

pub(super) fn library_album_from(obj: &Map<String, Value>) -> Option<LibraryAlbum> {
    let id = obj
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| is_apple_resource_id(s))?;
    let library_id = LibraryId::new(id).ok()?;
    let attrs = obj.get("attributes").and_then(Value::as_object)?;
    let title = clean_required(attrs, "name")?;
    // Optional fields Apple omits or varies between responses never discard a named album; only its id and name are
    // required. `releaseDate`, `genreNames`, `playParams` and other present fields are not needed for its card.
    let artist = clean_optional(attrs, "artistName").ok().flatten();
    let track_count = optional_count_lenient(attrs, "trackCount");
    Some(LibraryAlbum {
        library_id,
        title,
        artist,
        artwork: artwork_of(attrs),
        track_count,
    })
}

pub(super) fn library_artist_from(obj: &Map<String, Value>) -> Option<LibraryArtist> {
    let id = obj
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| is_apple_resource_id(s))?;
    let library_id = LibraryId::new(id).ok()?;
    let attrs = obj.get("attributes").and_then(Value::as_object)?;
    let name = clean_required(attrs, "name")?;
    let in_favorites = optional_bool_field(attrs, "inFavorites").ok().flatten();
    // Library artists usually carry no artwork. Some responses include a catalog artist relationship; take its artwork
    // when present, or an ordinary artwork field if Apple sends one.
    let artwork = artwork_of(attrs).or_else(|| {
        obj.get("relationships")
            .and_then(Value::as_object)
            .and_then(|r| r.get("catalog"))
            .and_then(Value::as_object)
            .and_then(|c| c.get("data"))
            .and_then(Value::as_array)
            .and_then(|data| {
                data.iter().find_map(|item| {
                    item.get("attributes")
                        .and_then(Value::as_object)
                        .and_then(artwork_of)
                })
            })
    });
    Some(LibraryArtist {
        library_id,
        name,
        in_favorites,
        artwork,
    })
}

pub(super) fn library_playlist_from(obj: &Map<String, Value>) -> Option<LibraryPlaylist> {
    let id = obj
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| is_apple_resource_id(s))?;
    let library_id = LibraryId::new(id).ok()?;
    let attrs = obj.get("attributes").and_then(Value::as_object)?;
    let title = clean_required(attrs, "name")?;
    let curator = clean_optional(attrs, "curatorName").ok()?;
    let can_edit = optional_bool_field(attrs, "canEdit").ok()?;
    let can_delete = optional_bool_field(attrs, "canDelete").ok().flatten();
    let has_catalog = optional_bool_field(attrs, "hasCatalog").ok()?;
    let is_public = optional_bool_field(attrs, "isPublic").ok()?;
    let date_added = clean_optional(attrs, "dateAdded").ok()?;
    let track_count = optional_count(attrs, "trackCount").ok()?;
    Some(LibraryPlaylist {
        library_id,
        title,
        curator,
        can_edit,
        can_delete,
        has_catalog,
        is_public,
        date_added,
        artwork: artwork_of(attrs),
        track_count,
    })
}

/// `GET /v1/me/library/songs`: every row is a library song, including upload-only rows.
pub fn parse_library_songs(
    value: &Value,
    limit: u8,
    offset: u32,
    language: Option<&str>,
) -> Result<LibrarySongsPage, AppleJsonError> {
    let filters = NextFilters {
        limit: Some(limit),
        language,
        ..NextFilters::default()
    };
    let root = value.as_object().ok_or(AppleJsonError::NotAnObject)?;
    let data = root
        .get("data")
        .and_then(Value::as_array)
        .ok_or(AppleJsonError::WrongShape)?;
    if data.len() > MAX_ITEMS {
        return Err(AppleJsonError::TooManyItems);
    }
    let mut page = LibrarySongsPage {
        songs: Vec::new(),
        unsupported: 0,
        malformed: 0,
        next_offset: None,
        total: meta_total(root),
    };
    for item in data {
        match typed_other(item) {
            Some("library-songs") => match item.as_object().and_then(library_song_from) {
                Some(song) => page.songs.push(song),
                None => page.malformed += 1,
            },
            Some(_) => page.unsupported += 1,
            None => page.malformed += 1,
        }
    }
    page.next_offset = page_next(
        root,
        "/v1/me/library/songs",
        &["limit", "l"],
        offset,
        &filters,
    );
    Ok(page)
}

/// `GET /v1/me/library/albums`.
pub fn parse_library_albums(
    value: &Value,
    limit: u8,
    offset: u32,
    language: Option<&str>,
) -> Result<LibraryAlbumsPage, AppleJsonError> {
    parse_library_albums_at(value, "/v1/me/library/albums", limit, offset, language)
}

pub(super) fn parse_library_albums_at(
    value: &Value,
    expected_path: &str,
    limit: u8,
    offset: u32,
    language: Option<&str>,
) -> Result<LibraryAlbumsPage, AppleJsonError> {
    let filters = NextFilters {
        limit: Some(limit),
        language,
        ..NextFilters::default()
    };
    let root = value.as_object().ok_or(AppleJsonError::NotAnObject)?;
    let data = root
        .get("data")
        .and_then(Value::as_array)
        .ok_or(AppleJsonError::WrongShape)?;
    if data.len() > MAX_ITEMS {
        return Err(AppleJsonError::TooManyItems);
    }
    let mut page = LibraryAlbumsPage {
        albums: Vec::new(),
        unsupported: 0,
        malformed: 0,
        next_offset: None,
        total: meta_total(root),
    };
    for item in data {
        match typed_other(item) {
            Some("library-albums") => match item.as_object().and_then(library_album_from) {
                Some(album) => page.albums.push(album),
                None => page.malformed += 1,
            },
            Some(_) => page.unsupported += 1,
            None => page.malformed += 1,
        }
    }
    page.next_offset = page_next(root, expected_path, &["limit", "l"], offset, &filters);
    Ok(page)
}

/// `GET /v1/me/library/artists`.
pub fn parse_library_artists(
    value: &Value,
    limit: u8,
    offset: u32,
    language: Option<&str>,
) -> Result<LibraryArtistsPage, AppleJsonError> {
    let filters = NextFilters {
        limit: Some(limit),
        language,
        include_catalog: true,
        ..NextFilters::default()
    };
    let root = value.as_object().ok_or(AppleJsonError::NotAnObject)?;
    let data = root
        .get("data")
        .and_then(Value::as_array)
        .ok_or(AppleJsonError::WrongShape)?;
    if data.len() > MAX_ITEMS {
        return Err(AppleJsonError::TooManyItems);
    }
    let mut page = LibraryArtistsPage {
        artists: Vec::new(),
        unsupported: 0,
        malformed: 0,
        next_offset: None,
        total: meta_total(root),
    };
    for item in data {
        match typed_other(item) {
            Some("library-artists") => match item.as_object().and_then(library_artist_from) {
                Some(artist) => page.artists.push(artist),
                None => page.malformed += 1,
            },
            Some(_) => page.unsupported += 1,
            None => page.malformed += 1,
        }
    }
    page.next_offset = page_next(
        root,
        "/v1/me/library/artists",
        &["limit", "l", "include"],
        offset,
        &filters,
    );
    Ok(page)
}

/// `GET /v1/me/library/artists/{id}/albums`: the documented library-artist `albums` relationship. Apple documents no
/// songs relationship on a library artist, so this view returns album cards only.
pub fn parse_library_artist_albums(
    value: &Value,
    artist_id: &str,
    limit: u8,
    offset: u32,
    language: Option<&str>,
) -> Result<LibraryAlbumsPage, AppleJsonError> {
    let path = format!("/v1/me/library/artists/{artist_id}/albums");
    parse_library_albums_at(value, &path, limit, offset, language)
}

/// `GET /v1/me/library/playlists`.
pub fn parse_library_playlists(
    value: &Value,
    limit: u8,
    offset: u32,
    language: Option<&str>,
) -> Result<LibraryPlaylistsPage, AppleJsonError> {
    let filters = NextFilters {
        limit: Some(limit),
        language,
        ..NextFilters::default()
    };
    let root = value.as_object().ok_or(AppleJsonError::NotAnObject)?;
    let data = root
        .get("data")
        .and_then(Value::as_array)
        .ok_or(AppleJsonError::WrongShape)?;
    if data.len() > MAX_ITEMS {
        return Err(AppleJsonError::TooManyItems);
    }
    let mut page = LibraryPlaylistsPage {
        playlists: Vec::new(),
        unsupported: 0,
        malformed: 0,
        next_offset: None,
        total: meta_total(root),
    };
    for item in data {
        match typed_other(item) {
            Some("library-playlists") => match item.as_object().and_then(library_playlist_from) {
                Some(playlist) => page.playlists.push(playlist),
                None => page.malformed += 1,
            },
            Some(_) => page.unsupported += 1,
            None => page.malformed += 1,
        }
    }
    page.next_offset = page_next(
        root,
        "/v1/me/library/playlists",
        &["limit", "l"],
        offset,
        &filters,
    );
    Ok(page)
}

/// `GET /v1/me/library/playlists/{id}`. An answer about another playlist, or a field in a form that is not known, is an error:
/// what cannot be read cannot be sent back unchanged.
pub fn parse_library_playlist_details(
    value: &Value,
    id: &str,
) -> Result<LibraryPlaylistDetails, AppleJsonError> {
    let wrong = AppleJsonError::WrongShape;
    let item = value
        .get("data")
        .and_then(Value::as_array)
        .filter(|data| data.len() == 1)
        .and_then(|data| data[0].as_object())
        .filter(|item| item.get("id").and_then(Value::as_str) == Some(id))
        .ok_or(AppleJsonError::WrongShape)?;
    let attrs = item
        .get("attributes")
        .and_then(Value::as_object)
        .ok_or(AppleJsonError::WrongShape)?;
    let flag = |key| optional_bool_field(attrs, key).map_err(|()| AppleJsonError::WrongShape);
    let description = match attrs.get("description") {
        None | Some(Value::Null) => None,
        Some(Value::Object(text)) => match text.get("standard") {
            Some(Value::String(text)) => Some(text.clone()),
            _ => return Err(wrong),
        },
        Some(_) => return Err(wrong),
    };
    Ok(LibraryPlaylistDetails {
        can_edit: flag("canEdit")?,
        is_public: flag("isPublic")?,
        description,
    })
}

/// `GET /v1/me/library/playlists/{id}/tracks`, for sending the list back in another order. An entry left out would be gone from
/// the playlist, so nothing is skipped here: an entry that is not known, a next link that does not go on right behind this
/// page, and a list that may be cut off are all errors.
pub fn parse_library_playlist_order(
    value: &Value,
    playlist_id: &str,
    limit: u8,
    offset: u32,
) -> Result<PlaylistOrderPage, AppleJsonError> {
    let wrong = || AppleJsonError::WrongShape;
    let root = value.as_object().ok_or(AppleJsonError::NotAnObject)?;
    let data = root
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(wrong)?;
    if data.len() > MAX_ITEMS {
        return Err(AppleJsonError::TooManyItems);
    }
    let entries: Vec<_> = data
        .iter()
        .map(|item| {
            let library_id = item
                .get("id")
                .and_then(Value::as_str)
                .filter(|id| is_apple_resource_id(id))
                .and_then(|id| LibraryId::new(id).ok())?;
            let video = match item.get("type").and_then(Value::as_str)? {
                "library-songs" => false,
                "library-music-videos" => true,
                _ => return None,
            };
            let catalog = item
                .pointer("/attributes/playParams/catalogId")
                .and_then(Value::as_str)
                .filter(|id| is_catalog_song_id(id))
                .and_then(|id| CatalogId::new(id).ok());
            Some(PlaylistEntry {
                library_id,
                video,
                catalog,
            })
        })
        .collect::<Option<_>>()
        .ok_or_else(wrong)?;
    let end = u32::try_from(entries.len())
        .ok()
        .and_then(|count| offset.checked_add(count))
        .ok_or_else(wrong)?;
    let total = meta_total(root);
    let more = match root.get("next") {
        None | Some(Value::Null) => {
            let whole = match total {
                Some(total) => total == end,
                None => entries.len() < usize::from(limit),
            };
            if !whole {
                return Err(wrong());
            }
            false
        }
        Some(_) => {
            let path = format!("/v1/me/library/playlists/{playlist_id}/tracks");
            let filters = NextFilters {
                limit: Some(limit),
                ..NextFilters::default()
            };
            let next = page_next(root, &path, &["limit", "l"], offset, &filters);
            if entries.is_empty() || next != Some(end) {
                return Err(wrong());
            }
            true
        }
    };
    Ok(PlaylistOrderPage {
        entries,
        total,
        more,
    })
}

/// `GET /v1/me/library/playlists/{id}/tracks`.
pub fn parse_library_playlist_tracks(
    value: &Value,
    playlist_id: &str,
    limit: u8,
    offset: u32,
    language: Option<&str>,
) -> Result<TrackPage, AppleJsonError> {
    let path = format!("/v1/me/library/playlists/{playlist_id}/tracks");
    let filters = NextFilters {
        limit: Some(limit),
        language,
        ..NextFilters::default()
    };
    parse_track_page(value, &path, &["limit", "l"], offset, &filters)
}

/// [`parse_library_playlist_tracks`] for counting the songs, with how many entries Apple says the playlist has.
pub fn parse_library_playlist_count(
    value: &Value,
    playlist_id: &str,
    limit: u8,
    offset: u32,
) -> Result<TrackPage, AppleJsonError> {
    let mut page = parse_library_playlist_tracks(value, playlist_id, limit, offset, None)?;
    page.total = value.as_object().and_then(meta_total);
    Ok(page)
}

/// A page of the Favorite Songs playlist. The helper looked the playlist up, so its id is read from `next`.
///
/// Apple can leave the link out, or send one that is not known, in the middle of the list. The host never uses the link itself,
/// only its offset, so a page without a usable one goes on right behind its last entry. The list ends at Apple's total or, when
/// Apple gives none, at the first page without entries.
pub fn parse_favorite_tracks(
    value: &Value,
    limit: u8,
    offset: u32,
    language: Option<&str>,
) -> Result<TrackPage, AppleJsonError> {
    let playlist_id = value
        .get("next")
        .and_then(Value::as_str)
        .and_then(|next| next.strip_prefix("/v1/me/library/playlists/"))
        .and_then(|rest| rest.split_once("/tracks"))
        .map(|(id, _)| id)
        .filter(|id| {
            !id.is_empty()
                && !id.contains("..")
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        })
        .unwrap_or_default();
    let mut page = parse_library_playlist_tracks(value, playlist_id, limit, offset, language)?;
    page.total = value.as_object().and_then(meta_total);
    let entries = page.tracks.len() + page.unplayable + page.unsupported + page.malformed;
    if page.next_offset.is_none() && entries > 0 {
        page.next_offset = u32::try_from(entries)
            .ok()
            .and_then(|entries| offset.checked_add(entries))
            .filter(|end| page.total.is_none_or(|total| *end < total));
    }
    Ok(page)
}

/// `GET /v1/me/library/albums/{id}/tracks`.
pub fn parse_library_album_tracks(
    value: &Value,
    album_id: &str,
    limit: u8,
    offset: u32,
    language: Option<&str>,
) -> Result<TrackPage, AppleJsonError> {
    let path = format!("/v1/me/library/albums/{album_id}/tracks");
    let filters = NextFilters {
        limit: Some(limit),
        language,
        ..NextFilters::default()
    };
    parse_track_page(value, &path, &["limit", "l"], offset, &filters)
}
