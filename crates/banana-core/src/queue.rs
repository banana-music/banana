use crate::ids::EntryId;
use crate::track::{SourceRef, TrackMeta};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Group {
    Picks,
    Lane,
    Tail,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub enum Origin {
    /// Play next, or a one-off from Home, search or library.
    Pick,
    /// Added with Add to queue: plays after every pick and the collection lane.
    Queued,
    /// Added by Autoplay. Waits with the Add to queue entries and leaves when the listener starts something else. Moving
    /// it by hand makes it `Queued`.
    Auto,
    /// A related song Banana added after a search pick. It behaves as `Auto`; only its mark on the page differs.
    Related,
    /// A public link picked from SoundCloud.
    SoundCloud {
        #[serde(
            rename = "thumbnailUrl",
            skip_serializing_if = "Option::is_none",
            default
        )]
        thumbnail_url: Option<String>,
        /// For a playlist: the public page of the sound playing now, so the
        /// credit links to the work itself. Set only by the widget transport.
        #[serde(rename = "soundUrl", skip_serializing_if = "Option::is_none", default)]
        sound_url: Option<crate::soundcloud::Permalink>,
        /// Added with Add to queue rather than Play next: it waits in the tail, after every pick and the lane.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        queued: bool,
    },
    /// Dropped into a collection's reorder group. It has no position in the original album or playlist.
    Inserted {
        source: SourceRef,
        group: Group,
        lane_seq: u64,
    },
    /// Came from a collection. `position` is the index in that collection.
    /// `lane_seq` is a monotonic counter assigned when it entered the lane.
    Source {
        source: SourceRef,
        position: u32,
        lane_seq: u64,
    },
}

impl Origin {
    /// Whether Banana added the song itself, for Autoplay or as a related song.
    pub fn is_banana(&self) -> bool {
        matches!(self, Self::Auto | Self::Related)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: EntryId,
    pub track: TrackMeta,
    pub origin: Origin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum RepeatMode {
    #[default]
    Off,
    All,
    One,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MoveDirection {
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum KeepQueueChoice {
    AddOnlyNew,
    AddAll,
    StartInstead,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PromptId(pub u64);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeepQueuePrompt {
    pub id: PromptId,
    pub source: SourceRef,
    pub total: u32,
    /// Batch positions whose identity is current or upcoming.
    pub already_queued: u32,
    pub surviving_picks: u32,
    pub only_new_enabled: bool,
}

/// Personal picks always precede the collection lane; Add to queue entries follow both.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QueueState {
    pub(crate) current: Option<Entry>,
    pub(crate) picks: Vec<Entry>,
    pub(crate) lane: Vec<Entry>,
    /// Add to queue entries: they always play after the picks and the collection lane. Collection rows appended while
    /// this list is non-empty also land here so "added to the end" stays literally true; their origin still names a Source.
    pub(crate) tail: Vec<Entry>,
    pub(crate) lane_source: Option<SourceRef>,
    pub(crate) played: std::collections::BTreeSet<EntryId>,
    /// Entries that could not play at their turn. They keep their row and their mark in Up next, and the music goes past them.
    pub(crate) passed: std::collections::BTreeSet<EntryId>,
}

impl Entry {
    pub(crate) fn group(&self) -> Group {
        match self.origin {
            Origin::SoundCloud { queued: true, .. }
            | Origin::Queued
            | Origin::Auto
            | Origin::Related => Group::Tail,
            Origin::Pick | Origin::SoundCloud { .. } => Group::Picks,
            Origin::Source { .. } => Group::Lane,
            Origin::Inserted { group, .. } => group,
        }
    }

    pub(crate) fn source(&self) -> Option<&SourceRef> {
        match &self.origin {
            Origin::Pick
            | Origin::Queued
            | Origin::Auto
            | Origin::Related
            | Origin::SoundCloud { .. } => None,
            Origin::Source { source, .. } | Origin::Inserted { source, .. } => Some(source),
        }
    }

    pub(crate) fn lane_seq(&self) -> u64 {
        match self.origin {
            Origin::Pick
            | Origin::Queued
            | Origin::Auto
            | Origin::Related
            | Origin::SoundCloud { .. } => 0,
            Origin::Source { lane_seq, .. } | Origin::Inserted { lane_seq, .. } => lane_seq,
        }
    }
}

impl QueueState {
    pub(crate) fn upcoming(&self) -> impl Iterator<Item = &Entry> {
        self.picks.iter().chain(&self.lane).chain(&self.tail)
    }

    /// The upcoming entries that get a turn.
    pub(crate) fn waiting(&self) -> impl Iterator<Item = &Entry> {
        self.upcoming()
            .filter(|entry| !self.passed.contains(&entry.id))
    }

    /// Puts an entry that could not play back at the front of its group, behind the ones that failed before it.
    pub(crate) fn pass_over(&mut self, entry: Entry) {
        self.played.remove(&entry.id);
        self.passed.insert(entry.id);
        let group = entry.group();
        let at = self
            .group(group)
            .iter()
            .take_while(|item| self.passed.contains(&item.id))
            .count();
        self.group_mut(group).insert(at, entry);
    }

    /// The upcoming entries the listener chose, without the ones Banana added.
    pub(crate) fn chosen(&self) -> impl Iterator<Item = &Entry> {
        self.upcoming().filter(|entry| !entry.origin.is_banana())
    }

    pub(crate) fn find(&self, id: EntryId) -> Option<(Group, usize)> {
        [Group::Picks, Group::Lane, Group::Tail]
            .into_iter()
            .find_map(|group| {
                self.group(group)
                    .iter()
                    .position(|entry| entry.id == id)
                    .map(|index| (group, index))
            })
    }

    pub(crate) fn group(&self, group: Group) -> &[Entry] {
        match group {
            Group::Picks => &self.picks,
            Group::Lane => &self.lane,
            Group::Tail => &self.tail,
        }
    }

    pub(crate) fn group_mut(&mut self, group: Group) -> &mut Vec<Entry> {
        match group {
            Group::Picks => &mut self.picks,
            Group::Lane => &mut self.lane,
            Group::Tail => &mut self.tail,
        }
    }

    pub(crate) fn contains_source(&self, source: &SourceRef) -> bool {
        self.lane_source.as_ref() == Some(source)
            || self
                .lane
                .iter()
                .chain(&self.tail)
                .any(|entry| entry.source() == Some(source))
    }

    pub(crate) fn remove(&mut self, id: EntryId) -> Option<Entry> {
        let (group, index) = self.find(id)?;
        Some(self.group_mut(group).remove(index))
    }

    /// How many upcoming entries sit before `group`, for the "moved to N" position.
    pub(crate) fn group_offset(&self, group: Group) -> usize {
        match group {
            Group::Picks => 0,
            Group::Lane => self.picks.len(),
            Group::Tail => self.picks.len() + self.lane.len(),
        }
    }

    /// Where `move_before` would put `id`: its group, its index now and its index after the move. `before` names the entry
    /// it must land just ahead of (same group, same source), or is `None` for the end of its own source run. `None` back
    /// means the move is refused or would change nothing.
    pub(crate) fn move_target(
        &self,
        id: EntryId,
        before: Option<EntryId>,
    ) -> Option<(Group, usize, usize)> {
        let (group, index) = self.find(id)?;
        let items = self.group(group);
        let source = items[index].source();
        let dest = match before {
            Some(target) => {
                let at = items.iter().position(|entry| entry.id == target)?;
                if at == index || items[at].source() != source {
                    return None;
                }
                if index < at { at - 1 } else { at }
            }
            None => items.iter().rposition(|entry| entry.source() == source)?,
        };
        (dest != index).then_some((group, index, dest))
    }

    /// One reorder step for a drag: removes `id` and re-inserts it per `move_target`. Returns its group and new index.
    pub(crate) fn move_before(
        &mut self,
        id: EntryId,
        before: Option<EntryId>,
    ) -> Option<(Group, usize)> {
        let (group, index, dest) = self.move_target(id, before)?;
        let items = self.group_mut(group);
        let entry = items.remove(index);
        items.insert(dest, entry);
        Some((group, dest))
    }
}
