//! Apple pages bounded for the page: credit lists, artist pages and browse pages cut to fit one IPC frame.

use super::*;
use banana_ipc::AppleBrowseCard;

/// A song's credits as the page may see them: each id once, at most [`banana_ipc::MAX_APPLE_SONG_ARTISTS`], and a name only
/// when it is not empty and within [`banana_ipc::MAX_APPLE_CREDIT_NAME_BYTES`].
pub(super) fn bounded_credits(credits: Vec<AppleArtistCredit>) -> Vec<AppleArtistCredit> {
    let mut out: Vec<AppleArtistCredit> = Vec::new();
    for credit in credits {
        if out.len() == banana_ipc::MAX_APPLE_SONG_ARTISTS {
            break;
        }
        if out.iter().any(|known| known.id == credit.id) {
            continue;
        }
        let name = credit.name.filter(|n| {
            !n.as_str().is_empty() && n.as_str().len() <= banana_ipc::MAX_APPLE_CREDIT_NAME_BYTES
        });
        out.push(AppleArtistCredit {
            id: credit.id,
            name,
        });
    }
    out
}

/// The size of one encoded message of the page's wire, in bytes: what `banana_ipc::encode` checks against the frame cap.
pub(super) fn encoded_len(message: &Outbound) -> usize {
    serde_json::to_vec(message).map_or(usize::MAX, |body| body.len())
}

/// Cuts one step off an `AppleArtistPage`, the least important part first: the song years, then the similar artists one at a
/// time, the latest release, the albums one at a time and last the songs one at a time. `false` when nothing is left to cut.
pub(super) fn trim_artist_page(page: &mut Outbound) -> bool {
    let Outbound::AppleArtistPage {
        songs,
        albums,
        latest,
        similar,
        years,
        ..
    } = page
    else {
        return false;
    };
    if !years.is_empty() {
        years.clear();
        return true;
    }
    similar.pop().is_some()
        || latest.take().is_some()
        || albums.pop().is_some()
        || songs.pop().is_some()
}

/// Makes an `AppleArtistPage` fit `cap` encoded bytes, escaping included, by [`trim_artist_page`]. `None` when it does not
/// fit even with nothing left to cut.
pub(super) fn fit_artist_page(mut page: Outbound, cap: usize) -> Option<Outbound> {
    while encoded_len(&page) > cap {
        if !trim_artist_page(&mut page) {
            return None;
        }
    }
    Some(page)
}

/// Clips display text on a character boundary so it fits the byte bound.
pub(super) fn clip_text(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_owned();
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

/// Keeps a typed art key only when it still matches the closed handle alphabet and length bound. The serde type already
/// enforces this; the explicit check makes the host strip any malformed key before it can reach a binding or the page.
pub(super) fn valid_browse_art_key(key: Option<AppleBrowseArtKey>) -> Option<AppleBrowseArtKey> {
    key.filter(|key| AppleBrowseArtKey::new(key.as_str()).is_some())
}

/// The most rows a page handed to the page carries, nested shelf items included per shelf, with row and card text
/// clamped so the encoded message stays inside one transport frame.
///
/// A search page is a few typed shelves of up to [`MAX_APPLE_SEARCH_SHELF_ITEMS`] each; its catalog artist, album and
/// playlist cards keep Apple's catalog id (the page opens an artist by it and merges results by it), and album cards a
/// plausible year. The album cards of an artist's singles and of the albums they appear on keep both too, so the page can leave out a release it already
/// shows. Cards of every other view keep a catalog id only on catalog playlists and never a year.
///
/// [`MAX_APPLE_SEARCH_SHELF_ITEMS`]: banana_ipc::MAX_APPLE_SEARCH_SHELF_ITEMS
pub(super) fn bounded_browse_items(
    view: AppleBrowseView,
    items: Vec<AppleBrowseItem>,
) -> Vec<AppleBrowseItem> {
    use banana_core::track::PlainText;
    use banana_ipc::{
        AppleRowAvailability, MAX_APPLE_BROWSE_ROWS, MAX_APPLE_CARD_TEXT_BYTES,
        MAX_APPLE_ROW_TEXT_BYTES, MAX_APPLE_SEARCH_SHELF_ITEMS, MAX_APPLE_SHELF_ITEMS,
    };
    let search = view == AppleBrowseView::Search;
    let singles = matches!(
        view,
        AppleBrowseView::ArtistSingles | AppleBrowseView::ArtistAppearsOn
    );
    fn bound_item(search: bool, singles: bool, item: AppleBrowseItem) -> AppleBrowseItem {
        match item {
            AppleBrowseItem::Song(mut row) => {
                let clip = |text: &PlainText| {
                    PlainText::sanitize(&clip_text(text.as_str(), MAX_APPLE_ROW_TEXT_BYTES))
                };
                row.track.title = clip(&row.track.title);
                row.track.artist = clip(&row.track.artist);
                row.track.album = row.track.album.as_ref().map(clip);
                if matches!(row.track.identity, TrackIdentity::Catalog(_))
                    && matches!(
                        row.availability,
                        AppleRowAvailability::Unavailable | AppleRowAvailability::UploadOnly
                    )
                {
                    row.availability = AppleRowAvailability::Unavailable;
                }
                row.art_key = valid_browse_art_key(row.art_key);
                AppleBrowseItem::Song(row)
            }
            AppleBrowseItem::Card(mut card) => {
                card.title = clip_text(&card.title, MAX_APPLE_CARD_TEXT_BYTES);
                card.subtitle = card
                    .subtitle
                    .map(|text| clip_text(&text, MAX_APPLE_CARD_TEXT_BYTES));
                let catalog = card.reference.provider == ResourceProvider::AppleMusic
                    && card.reference.namespace == ResourceNamespace::Catalog;
                let kind = card.reference.kind;
                let carries_id = kind == ResourceKind::Playlist
                    || (search && matches!(kind, ResourceKind::Artist | ResourceKind::Album))
                    || (singles && kind == ResourceKind::Album);
                card.catalog_id = card
                    .catalog_id
                    .filter(|id| catalog && carries_id && banana_ipc::is_apple_path_id(id));
                card.year = card.year.filter(|year| {
                    (search || singles)
                        && catalog
                        && kind == ResourceKind::Album
                        && (1000..=2999).contains(year)
                });
                card.mix_line = card
                    .mix_line
                    .filter(|_| catalog && kind == ResourceKind::Playlist)
                    .map(|text| clip_text(&text, MAX_APPLE_CARD_TEXT_BYTES));
                card.art_key = valid_browse_art_key(card.art_key);
                AppleBrowseItem::Card(card)
            }
            AppleBrowseItem::Shelf(mut shelf) => {
                shelf.title = clip_text(&shelf.title, MAX_APPLE_CARD_TEXT_BYTES);
                shelf.artist = shelf.artist.and_then(|card| bound_artist(*card));
                shelf.items.truncate(if search {
                    MAX_APPLE_SEARCH_SHELF_ITEMS
                } else {
                    MAX_APPLE_SHELF_ITEMS
                });
                shelf.items = shelf
                    .items
                    .into_iter()
                    .map(|item| bound_item(search, singles, item))
                    .collect();
                AppleBrowseItem::Shelf(shelf)
            }
        }
    }
    items
        .into_iter()
        .take(MAX_APPLE_BROWSE_ROWS)
        .map(|item| bound_item(search, singles, item))
        .collect()
}

/// The artist a shelf title names, or none when the card is not one the page can open.
fn bound_artist(card: AppleBrowseCard) -> Option<Box<AppleBrowseCard>> {
    let reference = &card.reference;
    if reference.provider != ResourceProvider::AppleMusic
        || reference.namespace != ResourceNamespace::Catalog
        || reference.kind != ResourceKind::Artist
        || CatalogId::new(card.catalog_id.clone()?).is_err()
    {
        return None;
    }
    Some(Box::new(AppleBrowseCard {
        title: clip_text(&card.title, banana_ipc::MAX_APPLE_CARD_TEXT_BYTES),
        art_key: valid_browse_art_key(card.art_key),
        reference: card.reference,
        catalog_id: card.catalog_id,
        subtitle: None,
        track_count: None,
        year: None,
        can_add: false,
        can_delete: false,
        mix_line: None,
    }))
}

/// The artists a bounded page can open: its artist cards, inside shelves too, and the artists its shelf titles name.
pub(super) fn page_artists(items: &[AppleBrowseItem]) -> Vec<CatalogId> {
    fn card_artist(card: &AppleBrowseCard) -> Option<CatalogId> {
        let reference = &card.reference;
        (reference.provider == ResourceProvider::AppleMusic
            && reference.namespace == ResourceNamespace::Catalog
            && reference.kind == ResourceKind::Artist)
            .then(|| CatalogId::new(card.catalog_id.clone()?).ok())
            .flatten()
    }
    let mut artists = Vec::new();
    for item in items {
        match item {
            AppleBrowseItem::Card(card) => artists.extend(card_artist(card)),
            AppleBrowseItem::Shelf(shelf) => {
                artists.extend(shelf.artist.as_deref().and_then(card_artist));
                artists.extend(page_artists(&shelf.items));
            }
            AppleBrowseItem::Song(_) => {}
        }
    }
    artists
}

/// Removes one display item from the tail of a page, preferring nested shelf rows so a long shelf is shortened before
/// whole items disappear. Returns false when nothing is left to trim.
pub(super) fn trim_browse_item_tail(items: &mut Vec<AppleBrowseItem>) -> bool {
    if let Some(AppleBrowseItem::Shelf(shelf)) = items.last_mut()
        && !shelf.items.is_empty()
    {
        shelf.items.pop();
        return true;
    }
    items.pop().is_some()
}

fn strip_browse_genres(items: &mut [AppleBrowseItem]) -> bool {
    let mut stripped = false;
    for item in items {
        match item {
            AppleBrowseItem::Song(row) if !row.genre_names.is_empty() => {
                row.genre_names.clear();
                stripped = true;
            }
            AppleBrowseItem::Shelf(shelf) => stripped |= strip_browse_genres(&mut shelf.items),
            _ => {}
        }
    }
    stripped
}

/// Returns the longest prefix of a bounded page that encodes inside one transport frame, with the cursor to forward.
/// Per-row and per-card text limits alone do not bound the encoded JSON because escaping expands quote-heavy text
/// and shelves nest rows, so the real IPC encoder is the authority.
///
/// The worker's opaque cursor names the page after its own full upstream page, not a position inside a trimmed one.
/// Once any row is trimmed, forwarding that cursor would make Load more skip the trimmed rows, and the host cannot
/// mint a mid-page cursor; the cursor is cleared instead, so the list ends cleanly at the forwarded rows with no Load
/// more and no repeated or skipped page. `None` means even an empty page cannot fit and the caller must fail correlated.
pub(super) fn fit_browse_page(
    id: u32,
    generation: u64,
    request: &AppleBrowseRequest,
    collection: &CollectionScope,
    mut items: Vec<AppleBrowseItem>,
    next_cursor: Option<String>,
    total: Option<u32>,
) -> Option<(Vec<AppleBrowseItem>, Option<String>)> {
    let mut cursor = next_cursor;
    let mut checked_genres = false;
    loop {
        let candidate = Outbound::AppleBrowsePage {
            id,
            provider: ResourceProvider::AppleMusic,
            generation,
            view: request.view,
            detail: request.detail.clone(),
            collection: collection.clone(),
            items: items.clone(),
            next_cursor: cursor.clone(),
            total,
        };
        match banana_ipc::encode(&candidate) {
            Ok(_) => return Some((items, cursor)),
            Err(IpcError::TooLarge) => {
                if !checked_genres {
                    checked_genres = true;
                    // Optional suggestions must never cost a song or its continuation.
                    if strip_browse_genres(&mut items) {
                        continue;
                    }
                }
                if cursor.is_some() {
                    // Drop the cursor before trimming: sometimes its bytes alone pushed an otherwise whole page over
                    // the frame cap. If rows still do not fit, the cursor is already gone when trimming begins.
                    cursor = None;
                    continue;
                }
                if !trim_browse_item_tail(&mut items) {
                    return None;
                }
            }
            Err(_) => return None,
        }
    }
}

/// The playable catalog tracks of a browse page, nested shelf rows included.
pub(super) fn playable_browse_tracks(items: &[AppleBrowseItem]) -> Vec<TrackMeta> {
    fn collect(items: &[AppleBrowseItem], out: &mut Vec<TrackMeta>) {
        for item in items {
            match item {
                AppleBrowseItem::Song(row) => {
                    if row.availability == AppleRowAvailability::Playable
                        && matches!(row.track.identity, TrackIdentity::Catalog(_))
                    {
                        out.push(row.track.clone());
                    }
                }
                AppleBrowseItem::Shelf(shelf) => collect(&shelf.items, out),
                AppleBrowseItem::Card(_) => {}
            }
        }
    }
    let mut out = Vec::new();
    collect(items, &mut out);
    out
}
