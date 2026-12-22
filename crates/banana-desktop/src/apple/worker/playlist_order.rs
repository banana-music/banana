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
    /// Every entry of the playlist is among the rows, and it was read when no addition from here could still be missing from it.
    whole: bool,
}

impl ListOrder {
    /// Takes in one more page. A page that does not follow the ones before it, or a row without a library id, ends it.
    pub(super) fn with_page(
        before: Option<Self>,
        offset: u32,
        items: &[AppleBrowseItem],
        hidden: usize,
        next: Option<u32>,
        surely_last: bool,
    ) -> Option<Self> {
        let mut order = if offset == 0 {
            Self {
                rows: Vec::new(),
                hidden: 0,
                next: Some(0),
                whole: false,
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
        order.whole = next.is_none() && surely_last && order.hidden == 0;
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

/// What Banana changed in a playlist a moment ago. Apple's list must show all of it before it goes back. An old list would lose
/// what was added since, or bring back what was removed.
pub(super) struct RecentEdit {
    at: Instant,
    /// The songs added since the last new order. They stand at the end.
    added: Vec<CatalogId>,
    /// The songs taken out, also when nobody knows whether Apple did it.
    removed: Vec<(LibraryId, Option<CatalogId>)>,
    /// What the list held before `added`, without what was removed since. `None` when nobody knows: then an old list cannot be
    /// told from the new one, for example when the song added was the last one already.
    known: Option<Vec<LibraryId>>,
}

impl RecentEdit {
    fn shows_in(&self, fresh: &[PlaylistEntry]) -> bool {
        if self.known.is_none() && !self.added.is_empty() {
            return false;
        }
        let Some(start) = fresh.len().checked_sub(self.added.len()) else {
            return false;
        };
        let (before, end) = fresh.split_at(start);
        let mut missing: HashMap<&LibraryId, usize> = HashMap::new();
        for id in self.known.iter().flatten() {
            *missing.entry(id).or_default() += 1;
        }
        for entry in before {
            if let Some(count) = missing.get_mut(&entry.library_id) {
                *count = count.saturating_sub(1);
            }
        }
        end.iter()
            .zip(&self.added)
            .all(|(entry, song)| entry.catalog.as_ref() == Some(song))
            && missing.values().all(|count| *count == 0)
            && !fresh
                .iter()
                .any(|entry| self.removed.iter().any(|(id, _)| *id == entry.library_id))
    }
}

/// The last playlist made here with songs in it: when, and the editable playlists there were before. Apple does not tell its id,
/// so one that was not among them may be it, and Apple may not show all of its songs yet.
pub(super) struct RecentPlaylist {
    at: Instant,
    before: HashSet<String>,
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
        let write = |read: OrderRead, sent: Vec<LibraryId>| Write::Reorder {
            playlist: read.playlist,
            row: read.row,
            after: read.after,
            sent,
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
                out.push(told(request, &write(read, Vec::new()), result));
            }
            OrderStep::Send(entries) => {
                let result = self.catalog.reorder_playlist(&read.playlist, &entries);
                let sent = entries.into_iter().map(|entry| entry.library_id).collect();
                let write = write(read, sent);
                match result {
                    Ok(pending) => {
                        self.waiting.push(Waiting::Write(request, write, pending));
                    }
                    Err(CatalogError::TooManyInFlight) => {
                        out.push(told(request, &write, AppleFavoriteResult::AppleBusy));
                    }
                    Err(error) => out.extend(failed(request, &write, &error)),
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
        let added = page.entries.len();
        read.entries.extend(page.entries);
        if too_long(read.entries.len()) || page.total.is_some_and(|total| too_long(total as usize))
        {
            return OrderStep::Tell(AppleFavoriteResult::CannotReorder);
        }
        let changed = page.total != read.total;
        let first = read.entries.len() == added;
        if page.total.is_none() && (page.more || !first) {
            // Without a count nobody sees that the list changed between two pages.
            return OrderStep::Tell(AppleFavoriteResult::CannotReorder);
        }
        if page.more && !changed {
            return self.ask_order_page(read);
        }
        let key = BrowseCollectionKey::Tracks(DetailTarget::LibraryPlaylist(
            read.playlist.as_str().to_owned(),
        ));
        let edit = self.recent_edit(&read.playlist);
        let whole = edit.is_none_or(|edit| edit.shows_in(&read.entries));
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
            return OrderStep::Tell(if order.is_some() && !whole {
                AppleFavoriteResult::AppleBusy
            } else {
                AppleFavoriteResult::NotListed
            });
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
        if self.browse.made.as_ref().is_some_and(|made| {
            made.at.elapsed() < EDIT_TIME && !made.before.contains(read.playlist.as_str())
        }) {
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

    /// Whether a list read now can lack a song that was added here.
    pub(super) fn additions_settled(&self, key: &BrowseCollectionKey) -> bool {
        let BrowseCollectionKey::Tracks(DetailTarget::LibraryPlaylist(id)) = key else {
            return true;
        };
        self.browse
            .edits
            .get(id)
            .is_none_or(|edit| edit.added.is_empty() || edit.at.elapsed() >= EDIT_TIME)
    }

    fn recent_edit(&self, playlist: &LibraryId) -> Option<&RecentEdit> {
        self.browse
            .edits
            .get(playlist.as_str())
            .filter(|edit| edit.at.elapsed() < EDIT_TIME)
    }

    /// A new playlist with songs in it is about to be sent, or was just answered.
    pub(super) fn note_new_playlist(&mut self, write: &Write) {
        if !matches!(write, Write::NewPlaylist { songs, .. } if !songs.is_empty()) {
            return;
        }
        let at = Instant::now();
        match &mut self.browse.made {
            Some(made) if made.at.elapsed() < EDIT_TIME => made.at = at,
            made => {
                *made = Some(RecentPlaylist {
                    at,
                    before: self.browse.editable.clone(),
                });
            }
        }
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
                removed: Vec::new(),
                known: None,
            });
        edit.at = Instant::now();
        let key = BrowseCollectionKey::Tracks(DetailTarget::LibraryPlaylist(id));
        let order = self
            .browse
            .collections
            .get_mut(&key)
            .map(|collection| &mut collection.order);
        match write {
            Write::AddToPlaylist { songs, .. } => {
                // Apple may give a song that comes back the id it had.
                edit.removed
                    .retain(|(_, song)| song.as_ref().is_none_or(|song| !songs.contains(song)));
                if let Some(order) = order.and_then(Option::as_mut) {
                    if order.whole && edit.known.is_none() && edit.added.is_empty() {
                        let rows = order.rows.iter().map(|row| &row.id);
                        edit.known = Some(rows.cloned().collect());
                    }
                    order.whole = false;
                }
                edit.added.extend(songs.iter().cloned());
            }
            Write::RemoveSong { song, .. } => {
                let catalog = order
                    .as_ref()
                    .and_then(|order| order.as_ref()?.rows.iter().find(|row| row.id == *song))
                    .and_then(|row| row.catalog.clone());
                edit.added.retain(|added| Some(added) != catalog.as_ref());
                if let Some(known) = &mut edit.known {
                    known.retain(|id| id != song);
                }
                edit.removed.push((song.clone(), catalog));
                if let Some(slot) = order {
                    if let Some(order) = slot.as_mut().filter(|_| done) {
                        order.rows.retain(|row| row.id != *song);
                        // What stands behind the rows moved up, so the next page does not follow them.
                        order.next = None;
                    } else {
                        *slot = None;
                    }
                }
            }
            Write::Reorder {
                row, after, sent, ..
            } => {
                // In the old order or the new one, it holds these.
                edit.known = Some(sent.clone());
                edit.added.clear();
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
