use super::{MAX_TIME_MS, WidgetCommand, WidgetEvent};
use std::{
    cell::Cell,
    time::{Duration, Instant},
};

/// How many events the page may send in a second. Its own are a few. More of them would only keep Banana busy.
const MAX_EVENTS_PER_SECOND: u8 = 40;

/// Counts the events of a page, second by second.
#[derive(Debug)]
pub(super) struct EventLimit(Cell<(Instant, u8)>);

impl EventLimit {
    pub(super) fn new(now: Instant) -> Self {
        Self(Cell::new((now, 0)))
    }

    /// False for an event past the limit of its second, which is dropped.
    pub(super) fn admits(&self, now: Instant) -> bool {
        let (start, count) = self.0.get();
        let (start, count) = if now.duration_since(start) >= Duration::from_secs(1) {
            (now, 0)
        } else {
            (start, count)
        };
        if count >= MAX_EVENTS_PER_SECOND {
            return false;
        }
        self.0.set((start, count + 1));
        true
    }
}

/// Admits only reports for the currently loaded occurrence.
#[derive(Debug, Default)]
pub(super) struct BridgeState {
    ready: bool,
    last_load_id: u32,
    current: Option<u32>,
    last_list_id: u32,
    /// The playlist reading that may still be answered. It is answered once.
    listing: Option<u32>,
}

impl BridgeState {
    pub(super) fn admits_command(&self, command: &WidgetCommand) -> bool {
        self.ready
            && match command {
                WidgetCommand::Load {
                    load_id, volume, ..
                } => *load_id > self.last_load_id && *volume <= 1_000,
                WidgetCommand::Volume { permille } => *permille <= 1_000 && self.current.is_some(),
                WidgetCommand::Seek { position_ms } => {
                    *position_ms <= MAX_TIME_MS && self.current.is_some()
                }
                WidgetCommand::Play
                | WidgetCommand::Pause
                | WidgetCommand::Check
                | WidgetCommand::Tail => self.current.is_some(),
                WidgetCommand::TailVolume { permille } => *permille <= 1_000,
                WidgetCommand::Prepare { .. } | WidgetCommand::TailEnd => true,
                WidgetCommand::Clear | WidgetCommand::Output { .. } => true,
                WidgetCommand::List { list_id, .. } => *list_id > self.last_list_id,
            }
    }

    pub(super) fn sent(&mut self, command: &WidgetCommand) {
        match command {
            WidgetCommand::Load { load_id, .. } => {
                self.last_load_id = *load_id;
                self.current = Some(*load_id);
            }
            WidgetCommand::Clear | WidgetCommand::Tail => self.current = None,
            WidgetCommand::List { list_id, .. } => {
                self.last_list_id = *list_id;
                self.listing = Some(*list_id);
            }
            _ => {}
        }
    }

    pub(super) fn admits_event(&mut self, event: &WidgetEvent) -> bool {
        if *event == (WidgetEvent::BridgeReady {}) {
            return !std::mem::replace(&mut self.ready, true);
        }
        // The page has looked at the frame that these come from. The song that fades out may send a key too.
        if matches!(
            event,
            WidgetEvent::Output { .. }
                | WidgetEvent::MediaKey { .. }
                | WidgetEvent::MediaSeek { .. }
        ) {
            return self.ready;
        }
        if let Some(id) = event.list_id() {
            return self.listing.take_if(|listing| *listing == id).is_some();
        }
        event.load_id().is_some_and(|id| self.current == Some(id))
    }
}

#[cfg(test)]
mod tests {
    use super::{super::WidgetKey, *};
    use banana_api::soundcloud::Permalink;

    #[test]
    fn a_page_that_sends_too_much_is_cut_off_until_the_next_second() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let limit = EventLimit::new(start);
        for second in [0, 1_000, 5_500] {
            for _ in 0..MAX_EVENTS_PER_SECOND {
                assert!(limit.admits(at(second)));
            }
            assert!(!limit.admits(at(second)));
            assert!(!limit.admits(at(second + 999)));
        }
        assert_eq!(MAX_EVENTS_PER_SECOND, 40);
    }

    #[test]
    fn transport_waits_for_bridge_and_only_routes_the_current_load() {
        let mut state = BridgeState::default();
        let load = |load_id| WidgetCommand::Load {
            load_id,
            permalink: Permalink::parse("https://soundcloud.com/artist/track").unwrap(),
            volume: 0,
        };
        assert!(!state.admits_command(&load(1)));
        let ready = WidgetEvent::Ready { load_id: 1 };
        assert!(!state.admits_event(&ready));
        assert!(state.admits_event(&WidgetEvent::BridgeReady {}));
        assert!(!state.admits_event(&WidgetEvent::BridgeReady {}));
        assert!(state.admits_command(&load(1)));
        state.sent(&load(1));
        assert!(state.admits_event(&ready));
        assert!(state.admits_command(&WidgetCommand::Play));
        assert!(!state.admits_command(&WidgetCommand::Volume { permille: 1_001 }));
        assert!(state.admits_command(&load(2)));
        state.sent(&load(2));
        assert!(!state.admits_event(&ready));
        assert!(!state.admits_command(&load(1)));
        state.sent(&WidgetCommand::Clear);
        assert!(!state.admits_command(&WidgetCommand::Pause));
        assert!(!state.admits_event(&WidgetEvent::Finish { load_id: 2 }));
    }

    #[test]
    fn a_media_key_counts_once_the_page_is_there_also_from_a_song_that_fades_out() {
        let mut state = BridgeState::default();
        let key = WidgetEvent::MediaKey {
            key: WidgetKey::Pause,
        };
        let place = WidgetEvent::MediaSeek { position_ms: 1 };
        assert!(!state.admits_event(&key) && !state.admits_event(&place));
        state.admits_event(&WidgetEvent::BridgeReady {});
        state.sent(&WidgetCommand::Load {
            load_id: 1,
            permalink: Permalink::parse("https://soundcloud.com/artist/track").unwrap(),
            volume: 0,
        });
        assert!(state.admits_event(&key) && state.admits_event(&place));
        state.sent(&WidgetCommand::Tail);
        assert!(!state.admits_event(&WidgetEvent::Play { load_id: 1 }));
        assert!(state.admits_event(&key) && state.admits_event(&place));
    }

    #[test]
    fn a_playlist_reading_is_answered_once_and_only_by_its_own_id() {
        let mut state = BridgeState::default();
        let list = |list_id| WidgetCommand::List {
            list_id,
            permalink: Permalink::parse("https://soundcloud.com/artist/sets/list").unwrap(),
        };
        let failed = |list_id| WidgetEvent::ListFailed { list_id };
        let members = |list_id| WidgetEvent::Members {
            list_id,
            total: 0,
            members: Vec::new(),
        };
        assert!(
            !state.admits_command(&list(1)),
            "not before the bridge is ready"
        );
        state.admits_event(&WidgetEvent::BridgeReady {});
        assert!(!state.admits_event(&failed(1)), "nothing was asked yet");
        assert!(state.admits_command(&list(1)));
        state.sent(&list(1));
        assert!(!state.admits_command(&list(1)), "ids only go up");
        assert!(!state.admits_event(&members(2)), "another reading's answer");
        assert!(state.admits_event(&members(1)));
        assert!(
            !state.admits_event(&members(1)),
            "one answer for each reading"
        );
        assert!(!state.admits_event(&failed(1)));
        // A reading does not disturb the song that plays, and a song's events are not a listing's.
        let load = WidgetCommand::Load {
            load_id: 1,
            permalink: Permalink::parse("https://soundcloud.com/artist/track").unwrap(),
            volume: 0,
        };
        state.sent(&load);
        state.sent(&list(2));
        assert!(state.admits_event(&WidgetEvent::Ready { load_id: 1 }));
        assert!(state.admits_event(&failed(2)));
        assert!(state.admits_command(&WidgetCommand::Play));
    }
}
