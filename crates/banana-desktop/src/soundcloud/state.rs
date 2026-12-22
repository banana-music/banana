use super::{MAX_TIME_MS, WidgetCommand, WidgetEvent};

/// Admits only reports for the currently loaded occurrence.
#[derive(Debug, Default)]
pub(super) struct BridgeState {
    ready: bool,
    last_load_id: u32,
    current: Option<u32>,
}

impl BridgeState {
    pub(super) fn admits_command(&self, command: &WidgetCommand) -> bool {
        self.ready
            && match command {
                WidgetCommand::Load {
                    load_id, volume, ..
                } => *load_id > self.last_load_id && *volume <= 100,
                WidgetCommand::Volume { percent } => *percent <= 100 && self.current.is_some(),
                WidgetCommand::Seek { position_ms } => {
                    *position_ms <= MAX_TIME_MS && self.current.is_some()
                }
                WidgetCommand::Play | WidgetCommand::Pause | WidgetCommand::Check => {
                    self.current.is_some()
                }
                WidgetCommand::Clear => true,
            }
    }

    pub(super) fn sent(&mut self, command: &WidgetCommand) {
        match command {
            WidgetCommand::Load { load_id, .. } => {
                self.last_load_id = *load_id;
                self.current = Some(*load_id);
            }
            WidgetCommand::Clear => self.current = None,
            _ => {}
        }
    }

    pub(super) fn admits_event(&mut self, event: &WidgetEvent) -> bool {
        if *event == (WidgetEvent::BridgeReady {}) {
            return !std::mem::replace(&mut self.ready, true);
        }
        event.load_id().is_some_and(|id| self.current == Some(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use banana_api::soundcloud::Permalink;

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
        assert!(!state.admits_command(&WidgetCommand::Volume { percent: 101 }));
        assert!(state.admits_command(&load(2)));
        state.sent(&load(2));
        assert!(!state.admits_event(&ready));
        assert!(!state.admits_command(&load(1)));
        state.sent(&WidgetCommand::Clear);
        assert!(!state.admits_command(&WidgetCommand::Pause));
        assert!(!state.admits_event(&WidgetEvent::Finish { load_id: 2 }));
    }
}
