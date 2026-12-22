//! Desktop policy for the five Windows thumbnail buttons. They follow the player bar's order: Shuffle, Previous,
//! Play/Pause, Next, Repeat.

use banana_core::queue::RepeatMode;
use banana_core::session::QueueSnapshot;
use banana_os::TrayAction;
use banana_win32::taskbar::{ThumbnailButton, ThumbnailToolbar};

// Command ids keep their first values, so an id never changes meaning between builds; the order on the taskbar comes
// from `Controls::buttons`, not from these numbers.
const PREVIOUS: u16 = 0x5101;
const PLAY_PAUSE: u16 = 0x5102;
const NEXT: u16 = 0x5103;
const SHUFFLE: u16 = 0x5104;
const REPEAT: u16 = 0x5105;

const PREVIOUS_ICON: u16 = 101;
const PLAY_ICON: u16 = 102;
const PAUSE_ICON: u16 = 103;
const NEXT_ICON: u16 = 104;
const SHUFFLE_ICON: u16 = 105;
const SHUFFLE_ON_ICON: u16 = 106;
const REPEAT_ICON: u16 = 107;
const REPEAT_ALL_ICON: u16 = 108;
const REPEAT_ONE_ICON: u16 = 109;

/// Every icon resource the toolbar loads (ordinals in `banana.rc`, clear of the app icons 1 and 2).
pub const ICONS: [u16; 9] = [
    PREVIOUS_ICON,
    PLAY_ICON,
    PAUSE_ICON,
    NEXT_ICON,
    SHUFFLE_ICON,
    SHUFFLE_ON_ICON,
    REPEAT_ICON,
    REPEAT_ALL_ICON,
    REPEAT_ONE_ICON,
];

/// The shell action for a clicked button. Any id the toolbar did not add is ignored.
pub fn action(id: u16) -> Option<TrayAction> {
    match id {
        SHUFFLE => Some(TrayAction::ToggleShuffle),
        PREVIOUS => Some(TrayAction::Previous),
        PLAY_PAUSE => Some(TrayAction::PlayPause),
        NEXT => Some(TrayAction::Next),
        REPEAT => Some(TrayAction::CycleRepeat),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Controls {
    pause: bool,
    shuffle: bool,
    repeat: RepeatMode,
}

impl Controls {
    fn from_snapshot(snapshot: &QueueSnapshot) -> Self {
        match snapshot {
            QueueSnapshot::Open {
                current,
                playing,
                play_pending,
                shuffle,
                repeat,
                ..
            } => Self {
                pause: current.is_some() && (*playing || *play_pending),
                shuffle: *shuffle,
                repeat: *repeat,
            },
            QueueSnapshot::Locked { .. } => Self::default(),
        }
    }

    fn buttons(self) -> [ThumbnailButton; 5] {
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
        let (repeat_icon, repeat_tip) = match self.repeat {
            RepeatMode::Off => (REPEAT_ICON, "Repeat: off"),
            RepeatMode::All => (REPEAT_ALL_ICON, "Repeat: all"),
            RepeatMode::One => (REPEAT_ONE_ICON, "Repeat: one song"),
        };
        [
            ThumbnailButton {
                id: SHUFFLE,
                icon: shuffle_icon,
                tooltip: shuffle_tip,
            },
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
                id: REPEAT,
                icon: repeat_icon,
                tooltip: repeat_tip,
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
    pub fn for_new_window(&self) -> Self {
        Self(ToolbarState {
            desired: self.0.desired,
            ..ToolbarState::default()
        })
    }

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

    fn with_repeat(mode: RepeatMode) -> QueueSnapshot {
        let mut snapshot = open(false, 0);
        let QueueSnapshot::Open { repeat, .. } = &mut snapshot else {
            unreachable!();
        };
        *repeat = mode;
        snapshot
    }

    #[test]
    fn buttons_follow_the_player_bar_order_and_map_only_their_own_ids() {
        let buttons = Controls::default().buttons();
        assert_eq!(
            buttons.map(|button| action(button.id)),
            [
                Some(TrayAction::ToggleShuffle),
                Some(TrayAction::Previous),
                Some(TrayAction::PlayPause),
                Some(TrayAction::Next),
                Some(TrayAction::CycleRepeat),
            ]
        );
        // Ids are unique, so a click names exactly one button.
        let mut ids = buttons.map(|button| button.id).to_vec();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 5);
        for id in [0, 0x5100, 0x5106, 0xffff] {
            assert_eq!(action(id), None, "{id:#x}");
        }
        // Every icon a button can show is one the toolbar loads.
        for state in [
            Controls::default(),
            Controls {
                pause: true,
                shuffle: true,
                repeat: RepeatMode::All,
            },
            Controls {
                repeat: RepeatMode::One,
                ..Controls::default()
            },
        ] {
            for button in state.buttons() {
                assert!(ICONS.contains(&button.icon), "{}", button.tooltip);
            }
        }
    }

    #[test]
    fn every_toolbar_icon_is_an_embedded_taskbar_resource_with_the_small_sizes() {
        let rc = include_str!("../banana.rc");
        for ordinal in ICONS {
            let prefix = format!("{ordinal} ICON \"../../assets/brand/app-icons/windows/taskbar-");
            assert!(
                rc.lines().any(|line| line.trim().starts_with(&prefix)),
                "{ordinal} is not in banana.rc"
            );
        }
        // The repeat icons carry the same 16, 20, 24 and 32 px cuts as the others, so every scale picks a sharp one.
        for bytes in [
            include_bytes!("../../../assets/brand/app-icons/windows/taskbar-repeat.ico").as_slice(),
            include_bytes!("../../../assets/brand/app-icons/windows/taskbar-repeat-all.ico"),
            include_bytes!("../../../assets/brand/app-icons/windows/taskbar-repeat-one.ico"),
        ] {
            assert_eq!(&bytes[..4], &[0, 0, 1, 0], "not an ICO file");
            let count = usize::from(u16::from_le_bytes([bytes[4], bytes[5]]));
            let sizes: Vec<u8> = (0..count).map(|i| bytes[6 + i * 16]).collect();
            assert_eq!(sizes, [16, 20, 24, 32]);
        }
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
                shuffle: true,
                repeat: RepeatMode::Off,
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
    fn repeat_button_shows_the_core_mode_with_its_own_icon_and_tooltip() {
        let shown = |mode| {
            let button = Controls::from_snapshot(&with_repeat(mode)).buttons()[4];
            (button.id, button.icon, button.tooltip)
        };
        assert_eq!(shown(RepeatMode::Off), (REPEAT, REPEAT_ICON, "Repeat: off"));
        assert_eq!(
            shown(RepeatMode::All),
            (REPEAT, REPEAT_ALL_ICON, "Repeat: all")
        );
        assert_eq!(
            shown(RepeatMode::One),
            (REPEAT, REPEAT_ONE_ICON, "Repeat: one song")
        );
        // A locked session shows repeat off, whatever the last open state was.
        assert_eq!(
            Controls::from_snapshot(&QueueSnapshot::Locked { rev: 3 }).repeat,
            RepeatMode::Off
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
            repeat: RepeatMode::Off,
        };
        state.sync(&mut backend).unwrap();
        state.desired.pause = false;
        state.sync(&mut backend).unwrap();
        state.desired.repeat = RepeatMode::One;
        state.sync(&mut backend).unwrap();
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
                Operation::Update,
                Operation::Add,
            ]
        );
        assert_eq!(
            calls[0].1,
            [
                (SHUFFLE_ICON, "Shuffle: off"),
                (PREVIOUS_ICON, "Previous"),
                (PLAY_ICON, "Play"),
                (NEXT_ICON, "Next"),
                (REPEAT_ICON, "Repeat: off"),
            ]
        );
        assert_eq!(calls[1].1[0], (SHUFFLE_ON_ICON, "Shuffle: on"));
        assert_eq!(calls[1].1[2], (PAUSE_ICON, "Pause"));
        assert_eq!(calls[2].1[2], (PLAY_ICON, "Play"));
        assert_eq!(calls[3].1[4], (REPEAT_ONE_ICON, "Repeat: one song"));
        assert_eq!(calls[3].1, calls[4].1);
    }

    #[test]
    fn hidden_toolbar_waits_to_readd_and_retries_failed_calls() {
        let mut state = ToolbarState::default();
        state.created();
        state.sync(|_, _| Ok(())).unwrap();
        state.hidden();
        state.desired.pause = true;
        state.desired.repeat = RepeatMode::All;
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
                assert_eq!(buttons[2].icon, PAUSE_ICON);
                assert_eq!(buttons[4].icon, REPEAT_ALL_ICON);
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
                assert_eq!(buttons[0].icon, SHUFFLE_ON_ICON);
                Ok(())
            })
            .unwrap();
        state.sync(|_, _| panic!("already updated")).unwrap();
    }
}
