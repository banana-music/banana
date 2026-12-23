//! Covers of the host's own queue. The router tells the Apple worker which songs play now and next, on every queue change
//! and whether or not a panel shows them, and passes on what the worker says about their covers.
//!
//! An entry's cover belongs to the entry, never to the page it was queued from. The page gets opaque tokens and local
//! `/art/` paths only, and only what changed. Everything carries the account number it was asked in: an answer of an
//! earlier account, already on its way when that account left, is dropped here.

use super::Router;
use super::apple::{AppleRequest, is_art_path};
use banana_core::ids::{EntryId, TrackIdentity};
use banana_core::queue::Entry;
use banana_core::session::QueueSnapshot;
use banana_core::track::TrackMeta;
use banana_ipc::{
    AppleArtDemand, AppleArtMiss, ArtPage, ArtRecord, ArtSlot, ArtStatus, ArtistArtKind,
    MAX_ART_RECORDS, Outbound, PageArtBinding, QueueArtBinding,
};
use std::collections::HashMap;

/// The songs after the playing one whose covers are kept and downloaded whether or not anything shows them.
pub const QUEUE_ART_NEXT: usize = 25;
/// The songs after the playing one whose covers have a token, so a page that scrolls there can ask for them.
pub const QUEUE_ART_ROWS: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueArtPlace {
    Current,
    /// One of the first [`QUEUE_ART_NEXT`] after it.
    Next,
    /// Further down: named, and downloaded only while a page shows it.
    Later,
}

/// One Apple song of the queue.
#[derive(Clone, Debug, PartialEq)]
pub struct QueueArtRow {
    pub entry: EntryId,
    pub track: TrackMeta,
    pub place: QueueArtPlace,
}

#[derive(Debug)]
pub(super) struct QueueArt {
    /// Rises when the account goes.
    account: u32,
    /// The session revision the rows were read at.
    seen: Option<u64>,
    rows: Vec<QueueArtRow>,
    /// The worker forgot the rows (a new sign-in) or has to: they are sent again even when they did not change.
    due: bool,
    /// What the page was told about each entry.
    told: HashMap<EntryId, ArtRecord>,
}

impl Default for QueueArt {
    fn default() -> Self {
        Self {
            account: 1,
            seen: None,
            rows: Vec::new(),
            due: false,
            told: HashMap::new(),
        }
    }
}

/// Only a held picture has a path, and only a path of the host's own form.
fn checked(mut record: ArtRecord) -> ArtRecord {
    if record.state == ArtStatus::Ready && !record.art_url.as_deref().is_some_and(is_art_path) {
        record.state = ArtStatus::Registered;
    }
    if record.state != ArtStatus::Ready {
        record.art_url = None;
    }
    record
}

impl Router {
    /// Tells the Apple worker about the queue when it changed. Called once per turn of the core thread, so every way a queue
    /// can change is covered: a pick, a mix, a playlist, a restore, a move, a skip or a wipe.
    pub fn sync_queue_art(&mut self) {
        if !self.apple.enabled {
            return;
        }
        let revision = self.session.resume_revision();
        if self.apple.queue_art.seen == Some(revision) && !self.apple.queue_art.due {
            return;
        }
        let (current, upcoming) = self.session.queue_entries();
        let entries: Vec<(&Entry, QueueArtPlace)> = current
            .map(|entry| (entry, QueueArtPlace::Current))
            .into_iter()
            .chain(
                upcoming
                    .take(QUEUE_ART_ROWS)
                    .enumerate()
                    .map(|(index, entry)| {
                        let place = if index < QUEUE_ART_NEXT {
                            QueueArtPlace::Next
                        } else {
                            QueueArtPlace::Later
                        };
                        (entry, place)
                    }),
            )
            .filter(|(entry, _)| matches!(entry.track.identity, TrackIdentity::Catalog(_)))
            .collect();
        let art = &mut self.apple.queue_art;
        art.seen = Some(revision);
        // The revision also moves with the playing position, so the songs are copied only when they changed.
        let same = art.rows.len() == entries.len()
            && art.rows.iter().zip(&entries).all(|(row, (entry, place))| {
                row.entry == entry.id && row.place == *place && row.track == entry.track
            });
        if !std::mem::take(&mut art.due) && same {
            return;
        }
        let rows: Vec<QueueArtRow> = entries
            .into_iter()
            .map(|(entry, place)| QueueArtRow {
                entry: entry.id,
                track: entry.track.clone(),
                place,
            })
            .collect();
        art.told
            .retain(|entry, _| rows.iter().any(|row| row.entry == *entry));
        art.rows.clone_from(&rows);
        self.apple.requests.push(AppleRequest::QueueArt {
            account: art.account,
            rows,
        });
    }

    /// Gives a current song without a picture of its own the cover the page draws for its entry: the player can name none,
    /// or its download can fail.
    pub(super) fn queue_cover(&self, snapshot: &mut QueueSnapshot) {
        if let QueueSnapshot::Open {
            current: Some(view),
            ..
        } = snapshot
            && view.art_url.is_none()
            && let Some(art) = self.apple.queue_art.told.get(&view.entry.id)
        {
            view.art_url.clone_from(&art.art_url);
        }
    }

    /// The worker starts over after a sign-in, so it has to hear the queue again.
    pub(super) fn queue_art_due(&mut self) {
        self.apple.queue_art.due = true;
    }

    /// The account went: its covers, tokens and answers on their way mean nothing any more.
    pub(super) fn forget_queue_art(&mut self) -> Option<Outbound> {
        let art = &mut self.apple.queue_art;
        art.account = art.account.wrapping_add(1);
        art.due = true;
        art.rows.clear();
        let told = !std::mem::take(&mut art.told).is_empty();
        told.then(|| Outbound::AppleArtBindings {
            generation: art.account,
            reset: true,
            items: Vec::new(),
        })
    }

    /// Everything the page should know about the queue's covers, for a page that starts or comes back.
    pub(super) fn queue_art_messages(&self) -> Vec<Outbound> {
        let art = &self.apple.queue_art;
        let items = art
            .rows
            .iter()
            .filter_map(|row| {
                Some(QueueArtBinding {
                    entry: row.entry,
                    art: art.told.get(&row.entry)?.clone(),
                })
            })
            .collect();
        self.binding_messages(items, true)
    }

    fn binding_messages(&self, items: Vec<QueueArtBinding>, reset: bool) -> Vec<Outbound> {
        items
            .chunks(MAX_ART_RECORDS)
            .enumerate()
            .map(|(index, items)| Outbound::AppleArtBindings {
                generation: self.apple.queue_art.account,
                reset: reset && index == 0,
                items: items.to_vec(),
            })
            .collect()
    }

    pub(super) fn queue_art_bindings(
        &mut self,
        account: u32,
        items: Vec<QueueArtBinding>,
    ) -> Vec<Outbound> {
        let art = &mut self.apple.queue_art;
        if account != art.account {
            return Vec::new();
        }
        let items = items
            .into_iter()
            .filter(|item| art.rows.iter().any(|row| row.entry == item.entry))
            .map(|item| QueueArtBinding {
                art: checked(item.art),
                ..item
            })
            .collect::<Vec<_>>()
            .into_iter()
            .filter(|item| {
                art.told.insert(item.entry, item.art.clone()).as_ref() != Some(&item.art)
            })
            .collect();
        self.binding_messages(items, false)
    }

    /// Whether `page` is one the host sent and still holds, and `slot` an item it named there.
    fn names_slot(&self, scope: Option<u64>, page: &ArtPage, slot: &ArtSlot) -> bool {
        match (page, slot) {
            (
                ArtPage::Browse {
                    generation,
                    collection,
                },
                ArtSlot::Item { key, id },
            ) => scope
                .and_then(|scope| self.apple.browse_art.get(&scope))
                .is_some_and(|held| {
                    held.generation == *generation
                        && held.collection == *collection
                        && held.keys.get(key) == Some(id)
                }),
            (
                ArtPage::Search { query },
                ArtSlot::Picture {
                    role: ArtistArtKind::Song,
                    id,
                },
            ) => self
                .apple
                .search_art
                .iter()
                .any(|(known, ids)| known == query && ids.contains(id.as_str())),
            (ArtPage::Artist { request }, ArtSlot::Picture { role, id }) => {
                self.apple.artist_art.iter().any(|(known, pictures)| {
                    known == request && pictures.contains(&(*role, id.as_str().to_owned()))
                })
            }
            _ => false,
        }
    }

    /// Passes on the covers of one page's items, in messages of at most [`MAX_ART_RECORDS`].
    pub(super) fn page_art(
        &mut self,
        account: u32,
        scope: Option<u64>,
        page: &ArtPage,
        items: Vec<PageArtBinding>,
    ) -> Vec<Outbound> {
        if account != self.apple.queue_art.account {
            return Vec::new();
        }
        let items: Vec<PageArtBinding> = items
            .into_iter()
            .filter(|item| self.names_slot(scope, page, &item.slot))
            .map(|item| PageArtBinding {
                art: checked(item.art),
                ..item
            })
            .collect();
        items
            .chunks(MAX_ART_RECORDS)
            .map(|items| Outbound::AppleArtPage {
                generation: account,
                page: page.clone(),
                items: items.to_vec(),
            })
            .collect()
    }

    pub(super) fn art_state(&mut self, account: u32, records: Vec<ArtRecord>) -> Vec<Outbound> {
        let art = &mut self.apple.queue_art;
        if account != art.account {
            return Vec::new();
        }
        let records: Vec<ArtRecord> = records.into_iter().map(checked).collect();
        for record in &records {
            for told in art.told.values_mut() {
                if told.token == record.token {
                    told.clone_from(record);
                }
            }
        }
        records
            .chunks(MAX_ART_RECORDS)
            .map(|items| Outbound::AppleArtState {
                generation: account,
                items: items.to_vec(),
            })
            .collect()
    }

    /// What the page shows now. The worker knows which tokens it gave out, and refuses any other.
    pub(super) fn art_demand(&mut self, demand: &AppleArtDemand) {
        if demand.generation == self.apple.queue_art.account {
            self.apple
                .requests
                .push(AppleRequest::ArtDemand(demand.clone()));
        }
    }

    pub(super) fn art_miss(&mut self, miss: &AppleArtMiss) {
        if miss.generation == self.apple.queue_art.account {
            self.apple
                .requests
                .push(AppleRequest::ArtMiss(miss.clone()));
        }
    }
}
