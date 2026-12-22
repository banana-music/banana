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
    cycle_log: RemovedRows,
    lane_source: Option<SourceRef>,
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
        self.apple_aside = Some(self.take_apple(changes));
        changes.state = true;
        changes.say(NoticeKind::AppleSetAside, None);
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
        let mut songs = AppleSongs {
            current,
            stand_in: None,
            picks: take(&mut self.queue.picks),
            lane: take(&mut self.queue.lane),
            tail: take(&mut self.queue.tail),
            history: self.history.edit(take),
            history_end: self.history.last(),
            cycle_log: take(&mut self.cycle_log),
            lane_source: self.queue.lane_source.clone(),
        };
        // A late report about a song handed to a player before must not bring it back.
        for window in &mut self.windows {
            window.retain(|entry| !is_apple(&entry.track));
        }
        self.unavailable.retain(|identity, _| !of_apple(identity));
        // The labels and the stored rows of these steps can hold Apple songs.
        self.undo.clear();
        self.evicted_through = self.last_undo;
        self.pending
            .take_if(|pending| pending.tracks.iter().any(is_apple));
        if songs.current.is_some() {
            self.playing = false;
            self.refill();
            let next = self.queue.upcoming().next().map(|entry| entry.id);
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
        let same_lane = songs.lane_source == self.queue.lane_source;
        if let Some((entry, position_ms)) = songs.current.take() {
            if self.stand_in_untouched(songs.stand_in.as_ref()) {
                if let Some(stand_in) = songs.stand_in.take()
                    && let Some(waiting) = self.queue.current.take()
                {
                    if !stand_in.was_played {
                        self.queue.played.remove(&stand_in.id);
                        self.cycle_log.retain(|entry| entry.id != stand_in.id);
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
        songs.picks.restore(&mut self.queue.picks);
        songs.tail.restore(&mut self.queue.tail);
        // Another collection has replaced the lane these came from.
        if same_lane {
            songs.lane.restore(&mut self.queue.lane);
            songs.cycle_log.restore(&mut self.cycle_log);
        }
        let cap = self.config.history_cap.min(HISTORY_CAP);
        self.history.edit(|items| {
            songs.history.restore(items);
            items.drain(..items.len().saturating_sub(cap));
        });
        changes.load();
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
                | Command::AppendArtistTrack { track }
                | Command::QueueSoundCloud { track, .. }
                | Command::PlayNow { track, .. } => is_apple(track),
                Command::InsertBefore { tracks, .. } | Command::StartCollection { tracks, .. } => {
                    tracks.iter().any(is_apple)
                }
                // Named one by one, so a new command that adds songs has to be decided here. The pending question holds no
                // Apple song by now: take_apple dropped it.
                Command::ResolveKeepQueue { .. }
                | Command::ClearQueue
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
