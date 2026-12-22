use crate::ids::EntryId;
use crate::queue::{Entry, Group, QueueState};
use crate::track::{PlainText, SourceRef};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct UndoToken(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    deny_unknown_fields,
    rename_all = "camelCase",
    tag = "kind",
    content = "token"
)]
pub enum UndoScope {
    Global,
    Notice(UndoToken),
}

/// What the step undoes, with names for copy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum UndoLabel {
    PlayNext {
        title: PlainText,
    },
    Removal {
        title: PlainText,
    },
    Insertion {
        count: u32,
    },
    Selection {
        count: u32,
    },
    Move {
        title: PlainText,
    },
    Jump {
        skipped: u32,
        first_title: PlainText,
    },
    PlaylistAddition {
        source_title: PlainText,
        added: u32,
    },
    PlaylistChange {
        new_source_title: PlainText,
        previous_source_title: Option<PlainText>,
    },
    SkipUnavailable {
        title: PlainText,
    },
    Clear {
        cleared: u32,
    },
    AutoplayCleared {
        count: u32,
    },
}

/// Each removed row follows the closest surviving entry in its original group.
/// Adjacent rows share an anchor and keep their order, including repeated songs.
#[derive(Clone, Debug, Default)]
pub struct RemovedRows(Vec<RemovedRow>);

#[derive(Clone, Debug)]
struct RemovedRow {
    entry: Entry,
    after: Option<EntryId>,
    was_played: bool,
}

impl RemovedRows {
    pub(crate) fn take(
        items: &mut Vec<Entry>,
        selected: &BTreeSet<EntryId>,
        played: &BTreeSet<EntryId>,
    ) -> Self {
        let mut removed = Vec::new();
        let mut after = None;
        for entry in std::mem::take(items) {
            if selected.contains(&entry.id) {
                // Previous can put an already played occurrence back in Up next.
                removed.push(RemovedRow {
                    was_played: played.contains(&entry.id),
                    entry,
                    after,
                });
            } else {
                after = Some(entry.id);
                items.push(entry);
            }
        }
        Self(removed)
    }

    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    pub(crate) fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.0.iter().map(|row| &row.entry)
    }

    pub(crate) fn retain(&mut self, keep: impl Fn(EntryId) -> bool) {
        self.0.retain(|row| keep(row.entry.id));
    }

    /// Adds a row that stood behind all the others and behind every entry that stayed.
    pub(crate) fn push_last(&mut self, entry: Entry, after: Option<EntryId>) {
        self.0.push(RemovedRow {
            entry,
            after,
            was_played: true,
        });
    }

    pub(crate) fn restore(self, items: &mut Vec<Entry>) {
        if self.0.is_empty() {
            return;
        }
        let present: BTreeSet<_> = items.iter().map(|e| e.id).collect();
        let mut runs: BTreeMap<_, Vec<Entry>> = BTreeMap::new();
        for row in self.0 {
            // If playback passed the anchor, restore its songs at the front.
            let after = row.after.filter(|id| present.contains(id));
            runs.entry(after).or_default().push(row.entry);
        }
        let kept = std::mem::take(items);
        items.extend(runs.remove(&None).into_iter().flatten());
        for entry in kept {
            let id = entry.id;
            items.push(entry);
            if let Some(run) = runs.remove(&Some(id)) {
                items.extend(run);
            }
        }
    }
}

/// Inverse actions keyed by EntryId. Never by title or index.
#[derive(Clone, Debug)]
pub enum UndoAction {
    /// Undo PlayNext / AddToEnd: remove these occurrences if still upcoming.
    RemoveInserted { entries: Vec<EntryId> },
    /// Undo Remove / SkipUnavailable.
    Reinsert {
        entry: Entry,
        group: Group,
        prev_neighbor: Option<EntryId>,
        next_neighbor: Option<EntryId>,
        was_last: bool,
        /// It had played and Previous had put it back in Up next.
        was_played: bool,
    },
    RestoreSelection {
        picks: RemovedRows,
        lane: RemovedRows,
        tail: RemovedRows,
        lane_source: Option<SourceRef>,
    },
    /// Undo Move: swap back if both are still upcoming in the same group.
    Swap { a: EntryId, b: EntryId },
    /// Undo MoveTo: put the entry back just before the neighbour it had (the end of its source run when that neighbour is
    /// gone or it was last), if it is still upcoming.
    MoveBack {
        entry: EntryId,
        before: Option<EntryId>,
    },
    /// Undo Jump or ClearQueue: put the skipped or cleared occurrences back at the front of their groups.
    RestoreSkipped {
        picks: Vec<Entry>,
        lane: Vec<Entry>,
        tail: Vec<Entry>,
        /// Those among them that had played and that Previous had put back in Up next.
        returned: BTreeSet<EntryId>,
    },
    /// Undo StartInstead: remove every added entry still ahead (including one
    /// returned to the queue by Previous) and restore the old lane and source.
    RestoreSource {
        added: Vec<EntryId>,
        previous_lane: Vec<Entry>,
        previous_source: Option<SourceRef>,
        /// Songs of the old lane that had played and that Previous had put back in Up next.
        returned: BTreeSet<EntryId>,
    },
    /// Undo a new start that took Banana's songs out of Up next: the song before it plays again from where it was, with
    /// those songs behind it. `source` also puts back a replaced collection. The session applies it.
    RestoreStart {
        started: EntryId,
        previous: Option<Entry>,
        playing: bool,
        position_ms: u32,
        autos: RemovedRows,
        /// The listener's queued song that became the started one, with the place it had.
        taken: Option<Box<(Group, usize, Entry)>>,
        source: Option<Box<UndoAction>>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UndoUnavailable {
    /// A newer edit is on top of the stack.
    Superseded,
    /// Pushed out by a sixth edit.
    Evicted,
    /// Its occurrence already played or is now current.
    AlreadyPlayed,
    /// Applying it would change nothing upcoming.
    NoEffect,
    /// The lane it belonged to was replaced.
    SourceChanged,
}

pub const UNDO_DEPTH: usize = 5;

impl UndoAction {
    fn can_restore(entry: &Entry, returned: &BTreeSet<EntryId>, state: &QueueState) -> bool {
        (returned.contains(&entry.id) || !state.played.contains(&entry.id))
            && state.find(entry.id).is_none()
    }

    /// `id` became the current song, so having been played before this step no longer lets it come back.
    pub(crate) fn played_now(&mut self, id: EntryId) {
        match self {
            Self::Reinsert {
                entry, was_played, ..
            } => *was_played &= entry.id != id,
            Self::RestoreSkipped { returned, .. } => {
                returned.remove(&id);
            }
            Self::RestoreSelection {
                picks, lane, tail, ..
            } => {
                for row in picks.0.iter_mut().chain(&mut lane.0).chain(&mut tail.0) {
                    row.was_played &= row.entry.id != id;
                }
            }
            _ => {}
        }
    }

    /// The neighbour an undone MoveTo goes back before, only while it is still upcoming in the entry's own group and source.
    fn usable_before(
        entry: EntryId,
        before: Option<EntryId>,
        state: &QueueState,
    ) -> Option<EntryId> {
        let target = before?;
        let (group, index) = state.find(entry)?;
        let (target_group, at) = state.find(target)?;
        let items = state.group(group);
        (group == target_group && items[at].source() == items[index].source()).then_some(target)
    }

    pub fn would_change(&self, state: &QueueState) -> Option<UndoUnavailable> {
        use UndoUnavailable::{AlreadyPlayed, NoEffect, SourceChanged};
        match self {
            Self::RestoreStart { started, .. } => state
                .current
                .as_ref()
                .is_none_or(|current| current.id != *started)
                .then_some(AlreadyPlayed),
            Self::RemoveInserted { entries } => {
                if entries.iter().any(|id| state.find(*id).is_some()) {
                    None
                } else if entries.iter().any(|id| state.played.contains(id)) {
                    Some(AlreadyPlayed)
                } else {
                    Some(NoEffect)
                }
            }
            Self::Reinsert {
                entry, was_played, ..
            } => {
                if !was_played && state.played.contains(&entry.id) {
                    Some(AlreadyPlayed)
                } else if entry
                    .source()
                    .is_some_and(|source| !state.contains_source(source))
                {
                    Some(SourceChanged)
                } else if state.find(entry.id).is_some() {
                    Some(NoEffect)
                } else {
                    None
                }
            }
            Self::RestoreSelection {
                picks,
                lane,
                tail,
                lane_source,
            } => {
                if !lane.0.is_empty() && lane_source != &state.lane_source {
                    return Some(SourceChanged);
                }
                let present: BTreeSet<_> = state.upcoming().map(|e| e.id).collect();
                for row in picks.0.iter().chain(&lane.0).chain(&tail.0) {
                    let id = row.entry.id;
                    if state.current.as_ref().is_some_and(|e| e.id == id)
                        || (!row.was_played && state.played.contains(&id))
                    {
                        return Some(AlreadyPlayed);
                    }
                    if present.contains(&id) {
                        return Some(NoEffect);
                    }
                }
                None
            }
            Self::Swap { a, b } => {
                if state.played.contains(a) || state.played.contains(b) {
                    return Some(AlreadyPlayed);
                }
                match (state.find(*a), state.find(*b)) {
                    (Some((group_a, a)), Some((group_b, b)))
                        if group_a == group_b
                            && a != b
                            && state.group(group_a)[a].source()
                                == state.group(group_b)[b].source() =>
                    {
                        None
                    }
                    _ => Some(NoEffect),
                }
            }
            Self::MoveBack { entry, before } => {
                if state.played.contains(entry) {
                    return Some(AlreadyPlayed);
                }
                if state
                    .move_target(*entry, Self::usable_before(*entry, *before, state))
                    .is_some()
                {
                    None
                } else {
                    Some(NoEffect)
                }
            }
            Self::RestoreSkipped {
                picks,
                lane,
                tail,
                returned,
            } => {
                if picks
                    .iter()
                    .chain(lane)
                    .chain(tail)
                    .any(|entry| Self::can_restore(entry, returned, state))
                {
                    None
                } else if picks
                    .iter()
                    .chain(lane)
                    .chain(tail)
                    .any(|entry| state.played.contains(&entry.id))
                {
                    Some(AlreadyPlayed)
                } else {
                    Some(NoEffect)
                }
            }
            Self::RestoreSource {
                added,
                previous_lane,
                previous_source,
                returned,
            } => {
                if previous_source != &state.lane_source
                    || added.iter().any(|id| state.find(*id).is_some())
                    || previous_lane
                        .iter()
                        .filter(|entry| {
                            returned.contains(&entry.id) || !state.played.contains(&entry.id)
                        })
                        .enumerate()
                        .any(|(index, entry)| {
                            state
                                .lane
                                .get(index)
                                .is_none_or(|current| current.id != entry.id)
                        })
                {
                    None
                } else {
                    Some(NoEffect)
                }
            }
        }
    }

    /// The songs this step puts back behind the picks: they play before a next round of Repeat all that waits there.
    pub(crate) fn puts_back(&self) -> Vec<EntryId> {
        match self {
            Self::Reinsert { entry, group, .. } if *group != Group::Picks => vec![entry.id],
            Self::RestoreSelection { lane, tail, .. } => {
                let rows = lane.0.iter().chain(&tail.0);
                rows.map(|row| row.entry.id).collect()
            }
            Self::RestoreSkipped { lane, tail, .. } => {
                lane.iter().chain(tail).map(|entry| entry.id).collect()
            }
            Self::RestoreStart { autos, taken, .. } => {
                let queued = taken.iter().filter(|taken| taken.0 != Group::Picks);
                (autos.0.iter().map(|row| row.entry.id))
                    .chain(queued.map(|taken| taken.2.id))
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    /// The songs a started collection added, also when that start took Banana's songs out of Up next.
    pub(crate) fn added_by_start(&mut self) -> Option<&mut Vec<EntryId>> {
        match self {
            Self::RestoreSource { added, .. } => Some(added),
            Self::RestoreStart {
                source: Some(source),
                ..
            } => source.added_by_start(),
            _ => None,
        }
    }

    pub(crate) fn apply(self, state: &mut QueueState) -> Option<u32> {
        match self {
            Self::RemoveInserted { entries } => {
                for id in entries {
                    state.remove(id);
                }
            }
            Self::Reinsert {
                entry,
                group,
                prev_neighbor,
                next_neighbor,
                was_last,
                ..
            } => {
                let entries = state.group_mut(group);
                // The last song goes back right behind the one it followed, so songs added at the end since stay behind it.
                let index = next_neighbor
                    .and_then(|id| entries.iter().position(|item| item.id == id))
                    .or_else(|| {
                        prev_neighbor
                            .filter(|_| was_last)
                            .and_then(|id| entries.iter().position(|item| item.id == id))
                            .map(|at| at + 1)
                    })
                    .unwrap_or(if was_last { entries.len() } else { 0 });
                entries.insert(index, entry);
            }
            Self::RestoreSelection {
                picks, lane, tail, ..
            } => {
                picks.restore(&mut state.picks);
                lane.restore(&mut state.lane);
                tail.restore(&mut state.tail);
            }
            Self::Swap { a, b } => {
                if let (Some((group, first)), Some((_, second))) = (state.find(a), state.find(b)) {
                    state.group_mut(group).swap(first, second);
                    let offset = match group {
                        Group::Picks => 0,
                        Group::Lane => state.picks.len(),
                        Group::Tail => state.picks.len() + state.lane.len(),
                    };
                    return Some((offset + second + 1) as u32);
                }
            }
            Self::MoveBack { entry, before } => {
                let before = Self::usable_before(entry, before, state);
                if let Some((group, dest)) = state.move_before(entry, before) {
                    return Some((state.group_offset(group) + dest + 1) as u32);
                }
            }
            Self::RestoreSkipped {
                mut picks,
                mut lane,
                mut tail,
                returned,
            } => {
                picks.retain(|entry| Self::can_restore(entry, &returned, state));
                lane.retain(|entry| Self::can_restore(entry, &returned, state));
                tail.retain(|entry| Self::can_restore(entry, &returned, state));
                state.picks.splice(..0, picks);
                state.lane.splice(..0, lane);
                state.tail.splice(..0, tail);
            }
            Self::RestoreSource {
                added,
                mut previous_lane,
                previous_source,
                returned,
            } => {
                for id in added {
                    state.remove(id);
                }
                previous_lane.retain(|entry| {
                    returned.contains(&entry.id) || !state.played.contains(&entry.id)
                });
                let previous_ids: BTreeSet<_> =
                    previous_lane.iter().map(|entry| entry.id).collect();
                state.lane.retain(|entry| !previous_ids.contains(&entry.id));
                previous_lane.append(&mut state.lane);
                state.lane = previous_lane;
                state.lane_source = previous_source;
            }
            // It changes the current song, which only the session can do.
            Self::RestoreStart { .. } => {}
        }
        None
    }
}

impl UndoLabel {
    pub(crate) fn title(&self) -> PlainText {
        let title = match self {
            Self::PlayNext { title }
            | Self::Removal { title }
            | Self::Move { title }
            | Self::SkipUnavailable { title } => title,
            Self::Jump { first_title, .. } => first_title,
            Self::PlaylistAddition { source_title, .. } => source_title,
            Self::PlaylistChange {
                new_source_title, ..
            } => new_source_title,
            Self::Clear { .. }
            | Self::Insertion { .. }
            | Self::Selection { .. }
            | Self::AutoplayCleared { .. } => {
                return PlainText::sanitize("Up next");
            }
        };
        title.clone()
    }
}
