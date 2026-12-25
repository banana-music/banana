//! The Apple Music songs of the queue when their account goes away. The songs of other sources stay, in their order.
//!
//! A sign-out takes every Apple song out for good. An expired sign-in sets them aside: nothing outside this file reaches them
//! until the caller confirmed the same account, and then they go back, paused.

use super::*;

/// Every Apple song of the session, with the places they had.
pub(super) struct AppleSongs {
    current: Option<(Entry, u32)>,
    stand_in: Option<StandIn>,
    picks: RemovedRows,
    lane: RemovedRows,
    tail: RemovedRows,
    history: RemovedRows,
    /// The newest entry that stayed in the history: the current song would have followed it.
    history_end: Option<EntryId>,
    /// Those of the round of Repeat all: in front of the song it started on, and from there on.
    round_ahead: RemovedRows,
    round: RemovedRows,
    /// Which songs of `lane` belong to a next round that had not begun.
    waiting: BTreeSet<EntryId>,
    lane_source: Option<SourceRef>,
    /// The Apple lists whose name was hidden, each with the nameless one that stands for it meanwhile.
    hidden: Vec<(SourceRef, SourceRef)>,
    /// The whole queue as it was and as it was left without them. A queue nobody touched meanwhile comes back exactly.
    whole: Option<(Rounds, Rounds)>,
}

/// The queue with everything Repeat all knows about it.
#[derive(Clone, PartialEq)]
struct Rounds {
    queue: QueueState,
    round: Round,
    next_round: BTreeMap<EntryId, EntryId>,
    shuffle: bool,
    repeat: RepeatMode,
}

/// The song that became current when the current one was taken out.
#[derive(Debug)]
struct StandIn {
    id: EntryId,
    group: Group,
    was_played: bool,
}

impl AppleSongs {
    /// How many of them the listener saw in the queue.
    fn shown(&self) -> u32 {
        (usize::from(self.current.is_some()) + self.picks.len() + self.lane.len() + self.tail.len())
            as u32
    }

    /// The listener cleared Up next, so nothing goes back there.
    pub(super) fn clear_upcoming(&mut self) {
        self.picks = RemovedRows::default();
        self.lane = RemovedRows::default();
        self.tail = RemovedRows::default();
        self.whole = None;
    }

    /// The listener started something new, so the songs Autoplay had picked before do not come back.
    pub(super) fn drop_autoplay(&mut self) {
        let autos: BTreeSet<_> = (self.tail.entries())
            .filter(|entry| entry.origin.is_banana())
            .map(|entry| entry.id)
            .collect();
        self.tail.retain(|id| !autos.contains(&id));
    }
}

/// The titles never reach a log.
impl std::fmt::Debug for AppleSongs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "AppleSongs({})", self.shown())
    }
}

/// Whether the song belongs to the Apple account. A new kind of song has to be decided here.
fn of_apple(identity: &TrackIdentity) -> bool {
    match identity {
        TrackIdentity::Catalog(_) | TrackIdentity::LibraryUpload(_) => true,
        TrackIdentity::Local(_) | TrackIdentity::SoundCloud(_) | TrackIdentity::Addon(_) => false,
    }
}

fn is_apple(track: &TrackMeta) -> bool {
    of_apple(&track.identity)
}

impl Session {
    pub(super) fn remove_apple(&mut self, reason: WipeReason, changes: &mut Changes) {
        let aside = self.apple_aside.take();
        let removed = aside.map_or(0, |songs| songs.shown()) + self.take_apple(changes).shown();
        changes.state = true;
        changes.wiped = Some(reason);
        changes.say(NoticeKind::AppleCleared { reason, removed }, None);
    }

    pub(super) fn set_apple_aside(&mut self, changes: &mut Changes) {
        if self.apple_aside.is_some() {
            return;
        }
        // Their reasons go with them, so the ones that were passed over come back as songs that get a turn.
        let apple: Vec<EntryId> = self
            .queue
            .upcoming()
            .filter(|entry| is_apple(&entry.track))
            .map(|entry| entry.id)
            .collect();
        for id in apple {
            self.queue.passed.remove(&id);
        }
        let before = self.rounds();
        let mut songs = self.take_apple(changes);
        songs.whole = Some((before, self.rounds()));
        self.apple_aside = Some(songs);
        changes.state = true;
        changes.say(NoticeKind::AppleSetAside, None);
    }

    fn rounds(&self) -> Rounds {
        Rounds {
            queue: self.queue.clone(),
            round: self.round.clone(),
            next_round: self.next_round.clone(),
            shuffle: self.shuffle,
            repeat: self.repeat,
        }
    }

    /// Takes every Apple song out of whatever could show or play it. If one was current, the next song that is left takes its
    /// place, paused; another current song plays on.
    fn take_apple(&mut self, changes: &mut Changes) -> AppleSongs {
        let current = self
            .queue
            .current
            .take_if(|entry| is_apple(&entry.track))
            .map(|entry| (entry, self.position_ms));
        let played = &self.queue.played;
        let take = |items: &mut Vec<Entry>| {
            let apple = items
                .iter()
                .filter(|entry| is_apple(&entry.track))
                .map(|entry| entry.id)
                .collect();
            RemovedRows::take(items, &apple, played)
        };
        let waiting = self
            .queue
            .lane
            .iter()
            .filter(|entry| is_apple(&entry.track) && self.next_round.contains_key(&entry.id))
            .map(|entry| entry.id)
            .collect();
        let mut from_start = self.round.songs.split_off(self.round.ahead);
        let round_ahead = take(&mut self.round.songs);
        let round = take(&mut from_start);
        self.round.ahead = self.round.songs.len();
        self.round.songs.append(&mut from_start);
        self.round.apple_aside = true;
        let mut songs = AppleSongs {
            current,
            stand_in: None,
            picks: take(&mut self.queue.picks),
            lane: take(&mut self.queue.lane),
            tail: take(&mut self.queue.tail),
            history: self.history.edit(take),
            history_end: self.history.last(),
            round_ahead,
            round,
            waiting,
            lane_source: None,
            hidden: Vec::new(),
            whole: None,
        };
        songs.hidden = self.nameless_lists(&songs);
        self.rename_lists(&songs.hidden);
        songs.lane_source = self.queue.lane_source.clone();
        // A late report about a song handed to a player before must not bring it back.
        for window in &mut self.windows {
            window.retain(|entry| !is_apple(&entry.track));
        }
        self.unavailable.retain(|identity, _| !of_apple(identity));
        // The labels and the stored rows of these steps can hold Apple songs.
        self.undo.clear();
        self.replaced_rounds.clear();
        self.evicted_through = self.last_undo;
        self.pending
            .take_if(|pending| pending.tracks.iter().any(is_apple));
        if songs.current.is_some() {
            self.playing = false;
            self.refill();
            let next = self.queue.waiting().next().map(|entry| entry.id);
            if let Some(id) = next
                && let Some((group, _)) = self.queue.find(id)
                && let Some(entry) = self.queue.remove(id)
            {
                songs.stand_in = Some(StandIn {
                    id,
                    group,
                    was_played: self.queue.played.contains(&id),
                });
                self.start(entry, false, changes);
            } else {
                self.stand_still(0);
            }
        }
        if songs.shown() > 0 {
            changes.load();
        }
        songs
    }

    /// The same account is back: its songs return to their places. Nothing starts to play by itself.
    pub(super) fn restore_apple(&mut self, changes: &mut Changes) {
        let Some(mut songs) = self.apple_aside.take() else {
            return;
        };
        let untouched = songs.current.is_none() || self.stand_in_untouched(songs.stand_in.as_ref());
        match songs.whole.take() {
            Some((before, after)) if untouched && after == self.rounds() => {
                self.queue = before.queue;
                self.round = before.round;
                self.next_round = before.next_round;
                if let Some((_, position_ms)) = songs.current.take() {
                    self.stand_still(position_ms);
                }
            }
            _ => self.put_back(&mut songs),
        }
        let cap = self.config.history_cap.min(HISTORY_CAP);
        self.history.edit(|items| {
            songs.history.restore(items);
            items.drain(..items.len().saturating_sub(cap));
        });
        for (name, nameless) in &mut songs.hidden {
            std::mem::swap(name, nameless);
        }
        self.rename_lists(&songs.hidden);
        changes.load();
    }

    /// The queue changed meanwhile: each song goes back next to the one it followed.
    fn put_back(&mut self, songs: &mut AppleSongs) {
        let same_lane = songs.lane_source == self.queue.lane_source;
        let still_waits = songs
            .waiting
            .iter()
            .any(|id| self.next_round.contains_key(id));
        if !still_waits {
            // A next round made meanwhile lacks these songs: it is made again below.
            self.take_back_next_round();
        }
        if let Some((entry, position_ms)) = songs.current.take() {
            if self.stand_in_untouched(songs.stand_in.as_ref()) {
                if let Some(stand_in) = songs.stand_in.take()
                    && let Some(waiting) = self.queue.current.take()
                {
                    if !stand_in.was_played {
                        self.queue.played.remove(&stand_in.id);
                        self.round.retain(|id| id != stand_in.id);
                    }
                    self.queue.group_mut(stand_in.group).insert(0, waiting);
                }
                self.queue.current = Some(entry);
                self.stand_still(position_ms);
            } else {
                // The listener went on to another song, as if from this one.
                songs.history.push_last(entry, songs.history_end);
            }
        }
        std::mem::take(&mut songs.picks).restore(&mut self.queue.picks);
        std::mem::take(&mut songs.tail).restore(&mut self.queue.tail);
        // Another collection has replaced the lane these came from.
        if same_lane {
            if self.round.apple_aside && !still_waits {
                // The next round they waited in was taken back, and they are still in the round it repeats.
                songs.lane.retain(|id| !songs.waiting.contains(&id));
            }
            std::mem::take(&mut songs.lane).restore(&mut self.queue.lane);
        }
        if std::mem::take(&mut self.round.apple_aside) {
            let mut from_start = self.round.songs.split_off(self.round.ahead);
            std::mem::take(&mut songs.round_ahead).restore(&mut self.round.songs);
            std::mem::take(&mut songs.round).restore(&mut from_start);
            self.round.ahead = self.round.songs.len();
            self.round.songs.append(&mut from_start);
        }
        self.refill();
    }

    /// The lists that may be the Apple account's, such as one of its playlists: their name goes with their songs. A list that
    /// still has a song of another source is the listener's own and keeps its name; a song dropped between the rows is not of
    /// the list. One without any song left could be either, so its name goes too.
    fn nameless_lists(&mut self, songs: &AppleSongs) -> Vec<(SourceRef, SourceRef)> {
        let stay: Vec<&SourceRef> = self
            .queue
            .current
            .iter()
            .chain(self.queue.upcoming())
            .chain(&self.round.songs)
            .chain(self.history.iter())
            .filter_map(|entry| match &entry.origin {
                Origin::Source { source, .. } => Some(source),
                _ => None,
            })
            .collect();
        let rows = [
            &songs.picks,
            &songs.lane,
            &songs.tail,
            &songs.history,
            &songs.round_ahead,
            &songs.round,
        ];
        let mut lists: Vec<SourceRef> = Vec::new();
        for source in rows
            .into_iter()
            .flat_map(RemovedRows::entries)
            .chain(songs.current.iter().map(|(entry, _)| entry))
            .chain(self.queue.current.iter())
            .chain(self.queue.upcoming())
            .chain(&self.round.songs)
            .chain(self.history.iter())
            .chain(self.windows.iter().flatten())
            .filter_map(Entry::source)
            .chain(&self.queue.lane_source)
            .chain(self.open_list.iter().map(|open| &open.source))
        {
            if !stay.contains(&source) && !lists.contains(source) {
                lists.push(source.clone());
            }
        }
        // A number of its own, so that a later expiry does not take the rows of an earlier one for its own.
        self.lane_seq += 1;
        let seq = self.lane_seq;
        lists
            .into_iter()
            .enumerate()
            .map(|(index, list)| {
                let nameless = SourceRef {
                    kind: list.kind,
                    id: SourceId::new(format!("list-{seq}-{index}")).expect("a short valid id"),
                    title: PlainText::sanitize(""),
                };
                (list, nameless)
            })
            .collect()
    }

    /// Gives the lists of what is left in the session their second name.
    fn rename_lists(&mut self, names: &[(SourceRef, SourceRef)]) {
        if names.is_empty() {
            return;
        }
        let rename = |source: &mut SourceRef| {
            if let Some((_, name)) = names.iter().find(|(old, _)| old == source) {
                *source = name.clone();
            }
        };
        let of_entry = |entry: &mut Entry| {
            if let Origin::Source { source, .. } | Origin::Inserted { source, .. } =
                &mut entry.origin
            {
                rename(source);
            }
        };
        self.queue.lane_source.iter_mut().for_each(rename);
        self.open_list
            .iter_mut()
            .for_each(|open| rename(&mut open.source));
        self.history
            .edit(|items| items.iter_mut().for_each(of_entry));
        self.queue
            .current
            .iter_mut()
            .chain(&mut self.queue.picks)
            .chain(&mut self.queue.lane)
            .chain(&mut self.queue.tail)
            .chain(&mut self.round.songs)
            .chain(self.windows.iter_mut().flatten())
            .for_each(of_entry);
    }

    fn stand_in_untouched(&self, stand_in: Option<&StandIn>) -> bool {
        self.queue.current.as_ref().map(|entry| entry.id) == stand_in.map(|entry| entry.id)
            && !self.playing
            && self.position_ms == 0
    }

    fn stand_still(&mut self, position_ms: u32) {
        self.playing = false;
        self.external_started = false;
        self.apple_started = false;
        self.seek_preview = None;
        self.ended = false;
        self.awaiting_handoff = false;
        self.replaying_current = false;
        self.position_ms = position_ms;
    }

    /// Whether the Apple sign-in expired, so that its songs wait and no other can come in.
    pub fn apple_set_aside(&self) -> bool {
        self.apple_aside.is_some()
    }

    /// Whether the command would bring in an Apple song while the sign-in of its account has expired.
    pub(super) fn is_apple_locked(&self, command: &Command) -> bool {
        self.apple_set_aside()
            && match command {
                Command::PlayNext { track }
                | Command::PlayNextRun { track, .. }
                | Command::AddToEnd { track }
                | Command::AppendAutoplay { track, .. }
                | Command::AppendArtistTrack { track }
                | Command::QueueSoundCloud { track, .. }
                | Command::PlayNow { track, .. } => is_apple(track),
                Command::InsertBefore { tracks, .. }
                | Command::StartCollection { tracks, .. }
                | Command::StartList { tracks, .. }
                | Command::ExtendList { tracks, .. } => tracks.iter().any(is_apple),
                Command::QueueSoundCloudPlaylist { songs, .. } => {
                    songs.iter().any(|song| is_apple(&song.track))
                }
                // Named one by one, so a new command that adds songs has to be decided here. The pending question holds no
                // Apple song by now: take_apple dropped it.
                Command::ResolveKeepQueue { .. }
                | Command::ClearQueue
                | Command::HoldQueue { .. }
                | Command::Move { .. }
                | Command::MoveTo { .. }
                | Command::Remove { .. }
                | Command::RemoveMany { .. }
                | Command::Jump { .. }
                | Command::Next
                | Command::Previous
                | Command::TogglePlay
                | Command::SeekPreview { .. }
                | Command::SeekCommit { .. }
                | Command::SeekCancel
                | Command::SetShuffle { .. }
                | Command::SetRepeat { .. }
                | Command::Undo { .. }
                | Command::RetryEntry { .. }
                | Command::SkipUnavailable { .. }
                | Command::SetVolume { .. } => false,
            }
    }
}
