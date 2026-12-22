//! The order of a library playlist.
//!
//! Apple takes a new order only as the whole list, and what is missing from it leaves the playlist. So the page names one row and
//! the row it goes behind, and the worker reads everything the playlist holds from Apple right before it sends anything. It sends
//! only when what it read starts exactly as the page shows it. Apple may answer with an old list for a moment after a change, so
//! after one from here it waits, and looks again before it gives up.

use super::*;
use banana_api::apple_json::{PlaylistEntry, PlaylistOrderPage};
use banana_apple::protocol::{MAX_COMMAND_BYTES, MAX_PLAYLIST_ORDER};

/// How long the reading may go on. No further page is asked for after this. With [`WRITE_WAIT`] and the time of two requests this
/// stays below the time the page itself waits.
const ORDER_TIME: Duration = Duration::from_secs(20);
/// How long after a change from here Apple gets before the playlist is read, and between two looks.
const SETTLE_TIME: Duration = Duration::from_millis(1500);
/// How long a change from here explains that Apple's list is not the one the page shows.
const EDIT_TIME: Duration = Duration::from_secs(120);
/// How often the playlist is read after such a change.
const ORDER_LOOKS: u8 = 3;

#[derive(Clone, Debug)]
struct OrderRow {
    key: String,
    id: LibraryId,
    catalog: Option<CatalogId>,
}

/// The rows of a library playlist from its start, in the order the page shows them now. It outlives the pages they came from.
#[derive(Clone, Debug)]
pub(super) struct ListOrder {
    rows: Vec<OrderRow>,
    /// Entries among them that the page does not show.
    hidden: usize,
    /// Where the next page starts.
    next: Option<u32>,
}

impl ListOrder {
    /// Takes in one more page. A page that does not follow the ones before it, or a row without a library id, ends it.
    pub(super) fn with_page(
        before: Option<Self>,
        offset: u32,
        items: &[AppleBrowseItem],
        hidden: usize,
        next: Option<u32>,
    ) -> Option<Self> {
        let mut order = if offset == 0 {
            Self {
                rows: Vec::new(),
                hidden: 0,
                next: Some(0),
            }
        } else {
            before?
        };
        if order.next != Some(offset) {
            return None;
        }
        for item in items {
            let AppleBrowseItem::Song(song) = item else {
                return None;
            };
            order.rows.push(OrderRow {
                key: song.occurrence_key.clone(),
                id: song.track.library_id.clone()?,
                catalog: match &song.track.identity {
                    TrackIdentity::Catalog(id) => Some(id.clone()),
                    _ => None,
                },
            });
        }
        order.hidden += hidden;
        order.next = next;
        Some(order)
    }

    fn at(&self, key: &str) -> Option<usize> {
        self.rows.iter().position(|row| row.key == key)
    }

    /// Where the moved row stands in `fresh` and where it goes, or `None` when `fresh` does not start as the page shows it.
    fn places(
        &self,
        fresh: &[PlaylistEntry],
        row: &str,
        after: Option<&str>,
    ) -> Option<(usize, usize)> {
        let start = fresh.get(..self.rows.len() + self.hidden)?;
        let mut places = Vec::with_capacity(self.rows.len());
        for (at, entry) in start.iter().enumerate() {
            if self
                .rows
                .get(places.len())
                .is_some_and(|row| row.id == entry.library_id)
            {
                places.push(at);
            }
        }
        if places.len() != self.rows.len() {
            return None;
        }
        let from = places[self.at(row)?];
        let after = match after {
            Some(after) => Some(places[self.at(after)?]),
            None => None,
        };
        Some((from, target(from, after)))
    }

    fn apply(&mut self, row: &str, after: Option<&str>) -> bool {
        let Some(from) = self.at(row) else {
            return false;
        };
        let after = match after {
            Some(after) => match self.at(after) {
                Some(after) => Some(after),
                None => return false,
            },
            None => None,
        };
        move_entry(&mut self.rows, from, target(from, after));
        true
    }
}

/// The place an entry has after it left `from` and went right behind the one at `after`.
fn target(from: usize, after: Option<usize>) -> usize {
    match after {
        None => 0,
        Some(after) if after < from => after + 1,
        Some(after) => after,
    }
}

fn move_entry<T>(list: &mut Vec<T>, from: usize, to: usize) {
    let entry = list.remove(from);
    list.insert(to, entry);
}

/// A change Banana made in a playlist: when, and which songs it added. Apple's list must hold them before it goes back, or the new
/// order would take them out again.
pub(super) struct RecentEdit {
    at: Instant,
    added: Vec<CatalogId>,
}

/// Everything a playlist holds, read page by page before its new order is sent.
pub(super) struct OrderRead {
    playlist: LibraryId,
    row: String,
    after: Option<String>,
    began: Instant,
    looks: u8,
    entries: Vec<PlaylistEntry>,
    total: Option<u32>,
    pending: Option<Pending<PlaylistOrderPage>>,
}

impl OrderRead {
    pub(super) fn new(playlist: LibraryId, row: String, after: Option<String>) -> Self {
        Self {
            playlist,
            row,
            after,
            began: Instant::now(),
            looks: 1,
            entries: Vec::new(),
            total: None,
            pending: None,
        }
    }
}

enum OrderStep {
    Wait,
    Tell(AppleFavoriteResult),
    Send(Vec<PlaylistEntry>),
}

impl<P: HelperPort> Worker<P> {
    /// Goes on with reading a playlist, and sends its new order once all of it is there and fits what the page shows.
    pub(super) fn read_order(
        &mut self,
        request: u32,
        mut read: OrderRead,
        out: &mut Vec<WorkerOut>,
    ) {
        let step = self.order_step(&mut read);
        let write = |read: OrderRead| Write::Reorder {
            playlist: read.playlist,
            row: read.row,
            after: read.after,
        };
        match step {
            OrderStep::Wait => self.waiting.push(Waiting::WriteCheck(
                request,
                WriteCheck::BeforeReorder(read),
            )),
            OrderStep::Tell(result) => {
                let why = match result {
                    AppleFavoriteResult::NotListed => "the list is not the one shown",
                    AppleFavoriteResult::CannotReorder => "the list is too long or not whole",
                    _ => "the list could not be read",
                };
                out.push(WorkerOut::Log(format!(
                    "apple playlist order not sent: {why}"
                )));
                out.push(told(request, &write(read), result));
            }
            OrderStep::Send(entries) => {
                match self.catalog.reorder_playlist(&read.playlist, &entries) {
                    Ok(pending) => {
                        self.waiting
                            .push(Waiting::Write(request, write(read), pending));
                    }
                    Err(CatalogError::TooManyInFlight) => {
                        out.push(told(request, &write(read), AppleFavoriteResult::AppleBusy));
                    }
                    Err(error) => out.extend(failed(request, &write(read), &error)),
                }
            }
        }
    }

    fn order_step(&self, read: &mut OrderRead) -> OrderStep {
        let page = match &read.pending {
            None => return self.ask_order_page(read),
            Some(pending) => match pending.try_result() {
                None => return OrderStep::Wait,
                Some(page) => page,
            },
        };
        read.pending = None;
        let page = match page {
            Ok(page) => page,
            Err(error) => return OrderStep::Tell(not_read(&error)),
        };
        if read.entries.is_empty() {
            read.total = page.total;
        }
        let too_long = |count: usize| count > MAX_PLAYLIST_ORDER;
        read.entries.extend(page.entries);
        if too_long(read.entries.len()) || page.total.is_some_and(|total| too_long(total as usize))
        {
            return OrderStep::Tell(AppleFavoriteResult::CannotReorder);
        }
        let changed = page.total != read.total;
        if page.more && !changed {
            return self.ask_order_page(read);
        }
        let key = BrowseCollectionKey::Tracks(DetailTarget::LibraryPlaylist(
            read.playlist.as_str().to_owned(),
        ));
        let edit = self.recent_edit(&read.playlist);
        let whole = edit.is_none_or(|edit| {
            edit.added.iter().all(|song| {
                read.entries
                    .iter()
                    .any(|e| e.catalog.as_ref() == Some(song))
            })
        });
        let order = self
            .browse
            .collections
            .get(&key)
            .and_then(|collection| collection.order.as_ref());
        let places = order
            .filter(|_| whole && !changed)
            .and_then(|order| order.places(&read.entries, &read.row, read.after.as_deref()));
        let Some((from, to)) = places else {
            // Apple may still answer with the list from before the last change made here.
            if order.is_some() && edit.is_some() && read.looks < ORDER_LOOKS {
                read.looks += 1;
                read.entries.clear();
                read.total = None;
                return OrderStep::Wait;
            }
            return OrderStep::Tell(AppleFavoriteResult::NotListed);
        };
        let mut entries = std::mem::take(&mut read.entries);
        move_entry(&mut entries, from, to);
        // The line to the helper has a limit in bytes too: three around each id, and room for the rest of the line.
        let bytes: usize = entries
            .iter()
            .map(|entry| entry.library_id.as_str().len() + 3 + if entry.video { 4 } else { 0 })
            .sum();
        if entries.len() < 2 || bytes + 512 > MAX_COMMAND_BYTES {
            return OrderStep::Tell(AppleFavoriteResult::CannotReorder);
        }
        OrderStep::Send(entries)
    }

    fn ask_order_page(&self, read: &mut OrderRead) -> OrderStep {
        if read.began.elapsed() >= ORDER_TIME {
            return OrderStep::Tell(AppleFavoriteResult::AppleBusy);
        }
        let looked = SETTLE_TIME * u32::from(read.looks);
        if read.entries.is_empty()
            && self.recent_edit(&read.playlist).is_some_and(|edit| {
                edit.at.elapsed() < looked || read.began.elapsed() + SETTLE_TIME < looked
            })
        {
            return OrderStep::Wait;
        }
        let Ok(offset) = u32::try_from(read.entries.len()) else {
            return OrderStep::Tell(AppleFavoriteResult::CannotReorder);
        };
        match self.catalog.library_playlist_order(&read.playlist, offset) {
            Ok(pending) => {
                read.pending = Some(pending);
                OrderStep::Wait
            }
            Err(CatalogError::TooManyInFlight) => OrderStep::Wait,
            Err(error) => OrderStep::Tell(not_read(&error)),
        }
    }

    fn recent_edit(&self, playlist: &LibraryId) -> Option<&RecentEdit> {
        self.browse
            .edits
            .get(playlist.as_str())
            .filter(|edit| edit.at.elapsed() < EDIT_TIME)
    }

    /// Keeps what a change of a playlist means for its next new order. `done` is false when nobody knows whether Apple made it.
    pub(super) fn note_edit(&mut self, write: &Write, done: bool) {
        let (Write::AddToPlaylist { playlist, .. }
        | Write::RemoveSong { playlist, .. }
        | Write::Reorder { playlist, .. }) = write
        else {
            return;
        };
        self.browse
            .edits
            .retain(|_, edit| edit.at.elapsed() < EDIT_TIME);
        let id = playlist.as_str().to_owned();
        let edit = self
            .browse
            .edits
            .entry(id.clone())
            .or_insert_with(|| RecentEdit {
                at: Instant::now(),
                added: Vec::new(),
            });
        edit.at = Instant::now();
        let key = BrowseCollectionKey::Tracks(DetailTarget::LibraryPlaylist(id));
        let order = self
            .browse
            .collections
            .get_mut(&key)
            .map(|collection| &mut collection.order);
        match write {
            Write::AddToPlaylist { songs, .. } => edit.added.extend(songs.iter().cloned()),
            Write::RemoveSong { song, .. } => {
                if let Some(slot) = order {
                    if let Some(order) = slot.as_mut().filter(|_| done) {
                        for row in order.rows.iter().filter(|row| row.id == *song) {
                            edit.added
                                .retain(|added| Some(added) != row.catalog.as_ref());
                        }
                        order.rows.retain(|row| row.id != *song);
                        // What stands behind the rows moved up, so the next page does not follow them.
                        order.next = None;
                    } else {
                        *slot = None;
                    }
                }
            }
            Write::Reorder { row, after, .. } => {
                if let Some(slot) = order {
                    let known = slot
                        .as_mut()
                        .is_some_and(|order| done && order.apply(row, after.as_deref()));
                    if !known {
                        *slot = None;
                    }
                }
            }
            _ => {}
        }
    }
}

/// What a failed read before a new order means. Nothing was sent, so no outcome is unknown.
fn not_read(error: &CatalogError) -> AppleFavoriteResult {
    match error {
        CatalogError::Decode | CatalogError::ResponseTooLarge => AppleFavoriteResult::CannotReorder,
        error => match outcome(error) {
            AppleFavoriteResult::Unconfirmed => AppleFavoriteResult::AppleBusy,
            told => told,
        },
    }
}
