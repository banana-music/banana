//! Desktop policy for the four Windows thumbnail buttons.

use banana_core::session::QueueSnapshot;
use banana_os::TrayAction;
use banana_win32::taskbar::{ThumbnailButton, ThumbnailToolbar};

const PREVIOUS: u16 = 0x5101;
const PLAY_PAUSE: u16 = 0x5102;
const NEXT: u16 = 0x5103;
const SHUFFLE: u16 = 0x5104;

const PREVIOUS_ICON: u16 = 101;
const PLAY_ICON: u16 = 102;
const PAUSE_ICON: u16 = 103;
const NEXT_ICON: u16 = 104;
const SHUFFLE_ICON: u16 = 105;
const SHUFFLE_ON_ICON: u16 = 106;

pub const ICONS: [u16; 6] = [
    PREVIOUS_ICON,
    PLAY_ICON,
    PAUSE_ICON,
    NEXT_ICON,
    SHUFFLE_ICON,
    SHUFFLE_ON_ICON,
];

pub fn action(id: u16) -> Option<TrayAction> {
    match id {
        PREVIOUS => Some(TrayAction::Previous),
        PLAY_PAUSE => Some(TrayAction::PlayPause),
        NEXT => Some(TrayAction::Next),
        SHUFFLE => Some(TrayAction::ToggleShuffle),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Controls {
    pause: bool,
    shuffle: bool,
}

impl Controls {
    fn from_snapshot(snapshot: &QueueSnapshot) -> Self {
        match snapshot {
            QueueSnapshot::Open {
                current,
                playing,
                play_pending,
                shuffle,
                ..
            } => Self {
                pause: current.is_some() && (*playing || *play_pending),
                shuffle: *shuffle,
            },
            QueueSnapshot::Locked { .. } => Self::default(),
        }
    }

    fn buttons(self) -> [ThumbnailButton; 4] {
        let (play_icon, play_tip) = if self.pause {
            (PAUSE_ICON, "Pause")
        } else {
            (PLAY_ICON, "Play")
        };
        let (shuffle_icon, shuffle_tip) = if self.shuffle {
            (SHUFFLE_ON_ICON, "Shuffle: on")
        } else {
            (SHUFFLE_ICON, "Shuffle: off")
        };
        [
            ThumbnailButton {
                id: PREVIOUS,
                icon: PREVIOUS_ICON,
                tooltip: "Previous",
            },
            ThumbnailButton {
                id: PLAY_PAUSE,
                icon: play_icon,
                tooltip: play_tip,
            },
            ThumbnailButton {
                id: NEXT,
                icon: NEXT_ICON,
                tooltip: "Next",
            },
            ThumbnailButton {
                id: SHUFFLE,
                icon: shuffle_icon,
                tooltip: shuffle_tip,
            },
        ]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operation {
    Add,
    Update,
}

#[derive(Debug, Default)]
struct ToolbarState {
    desired: Controls,
    ready: bool,
    applied: Option<Controls>,
}

impl ToolbarState {
    fn hidden(&mut self) {
        self.ready = false;
    }

    fn created(&mut self) {
        self.ready = true;
        self.applied = None;
    }

    fn sync(
        &mut self,
        apply: impl FnOnce(Operation, &[ThumbnailButton]) -> Result<(), &'static str>,
    ) -> Result<(), &'static str> {
        if !self.ready || self.applied == Some(self.desired) {
            return Ok(());
        }
        let operation = if self.applied.is_none() {
            Operation::Add
        } else {
            Operation::Update
        };
        apply(operation, &self.desired.buttons())?;
        self.applied = Some(self.desired);
        Ok(())
    }
}

#[derive(Debug, Default)]
pub struct TaskbarControls(ToolbarState);

impl TaskbarControls {
    pub fn hidden(&mut self) {
        self.0.hidden();
    }

    pub fn created(&mut self, toolbar: &ThumbnailToolbar) -> Result<(), &'static str> {
        // Each notification starts a new taskbar button lifetime, including Explorer restarts.
        self.0.created();
        self.sync(toolbar)
    }

    pub fn on_snapshot(
        &mut self,
        toolbar: &ThumbnailToolbar,
        snapshot: &QueueSnapshot,
    ) -> Result<(), &'static str> {
        self.0.desired = Controls::from_snapshot(snapshot);
        self.sync(toolbar)
    }

    fn sync(&mut self, toolbar: &ThumbnailToolbar) -> Result<(), &'static str> {
        self.0.sync(|operation, buttons| match operation {
            Operation::Add => toolbar.add(buttons),
            Operation::Update => toolbar.update(buttons),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::tests::open;

    #[test]
    fn buttons_map_only_the_four_thumbnail_ids() {
        let buttons = Controls::default().buttons();
        assert_eq!(
            buttons.map(|button| action(button.id)),
            [
                Some(TrayAction::Previous),
                Some(TrayAction::PlayPause),
                Some(TrayAction::Next),
                Some(TrayAction::ToggleShuffle),
            ]
        );
        assert_eq!(action(0), None);
    }

    #[test]
    fn confirmed_and_pending_play_both_offer_pause() {
        let mut pending = open(false, 0);
        let QueueSnapshot::Open {
            play_pending,
            shuffle,
            ..
        } = &mut pending
        else {
            unreachable!();
        };
        *play_pending = true;
        *shuffle = true;
        assert_eq!(
            Controls::from_snapshot(&pending),
            Controls {
                pause: true,
                shuffle: true
            }
        );
        assert!(Controls::from_snapshot(&open(true, 0)).pause);
        assert!(!Controls::from_snapshot(&open(false, 0)).pause);
        assert_eq!(
            Controls::from_snapshot(&QueueSnapshot::Locked { rev: 2 }),
            Controls::default()
        );
    }

    #[test]
    fn toolbar_adds_once_per_creation_and_updates_only_changed_controls() {
        let mut state = ToolbarState::default();
        let mut calls = Vec::new();
        let mut backend = |op, buttons: &[ThumbnailButton]| {
            calls.push((
                op,
                buttons
                    .iter()
                    .map(|b| (b.icon, b.tooltip))
                    .collect::<Vec<_>>(),
            ));
            Ok(())
        };
        state.sync(&mut backend).unwrap();
        state.created();
        state.sync(&mut backend).unwrap();
        state.sync(&mut backend).unwrap();
        state.desired = Controls {
            pause: true,
            shuffle: true,
        };
        state.sync(&mut backend).unwrap();
        state.desired.pause = false;
        state.sync(&mut backend).unwrap();
        state.created();
        state.sync(&mut backend).unwrap();
        state.sync(&mut backend).unwrap();
        assert_eq!(
            calls.iter().map(|(op, _)| *op).collect::<Vec<_>>(),
            [
                Operation::Add,
                Operation::Update,
                Operation::Update,
                Operation::Add,
            ]
        );
        assert_eq!(
            calls[0].1,
            [
                (PREVIOUS_ICON, "Previous"),
                (PLAY_ICON, "Play"),
                (NEXT_ICON, "Next"),
                (SHUFFLE_ICON, "Shuffle: off"),
            ]
        );
        assert_eq!(calls[1].1[1], (PAUSE_ICON, "Pause"));
        assert_eq!(calls[1].1[3], (SHUFFLE_ON_ICON, "Shuffle: on"));
        assert_eq!(calls[2].1[1], (PLAY_ICON, "Play"));
        assert_eq!(calls[2].1, calls[3].1);
    }

    #[test]
    fn hidden_toolbar_waits_to_readd_and_retries_failed_calls() {
        let mut state = ToolbarState::default();
        state.created();
        state.sync(|_, _| Ok(())).unwrap();
        state.hidden();
        state.desired.pause = true;
        state.sync(|_, _| panic!("toolbar is hidden")).unwrap();
        state.created();
        assert_eq!(
            state.sync(|op, _| {
                assert_eq!(op, Operation::Add);
                Err("Explorer unavailable")
            }),
            Err("Explorer unavailable")
        );
        state
            .sync(|op, buttons| {
                assert_eq!(op, Operation::Add);
                assert_eq!(buttons[1].icon, PAUSE_ICON);
                Ok(())
            })
            .unwrap();
        state.desired.shuffle = true;
        assert_eq!(
            state.sync(|op, _| {
                assert_eq!(op, Operation::Update);
                Err("Explorer unavailable")
            }),
            Err("Explorer unavailable")
        );
        state
            .sync(|op, buttons| {
                assert_eq!(op, Operation::Update);
                assert_eq!(buttons[3].icon, SHUFFLE_ON_ICON);
                Ok(())
            })
            .unwrap();
        state.sync(|_, _| panic!("already updated")).unwrap();
    }
}
