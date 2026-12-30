//! What Banana adds to the menu of its icon in the Dock: the five buttons that Windows shows under the picture of the window
//! in the taskbar (`taskbar.rs`), in the same order. A menu has no pictures for on and off, so Shuffle and Repeat have a check
//! mark, and Repeat also says which of its two ways is on.
//!
//! Its events come through the handler that `Tray::new` sets, which asks [`action`] for the two lines that only this menu has.
//! The other three are lines of the tray menu and keep their ids and names.

use banana_core::{queue::RepeatMode, session::QueueSnapshot};
use banana_os::{TRAY_MENU_ITEMS, TrayAction};
use banana_win32::dock_menu;
use tray_icon::menu::{CheckMenuItem, Menu, MenuItem};

const SHUFFLE_ID: &str = "shuffle";
const REPEAT_ID: &str = "repeat";

/// The menu in the Dock, until this is dropped.
pub struct DockMenu {
    shuffle: CheckMenuItem,
    repeat: CheckMenuItem,
    _shown: dock_menu::DockMenu,
}

impl std::fmt::Debug for DockMenu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DockMenu").finish_non_exhaustive()
    }
}

impl DockMenu {
    /// On the main thread, once the event loop is there. An error is a fixed text for the log: Banana runs without this menu.
    pub fn new() -> Result<Self, &'static str> {
        let shuffle = CheckMenuItem::with_id(SHUFFLE_ID, "Shuffle", true, false, None);
        let repeat = CheckMenuItem::with_id(REPEAT_ID, "Repeat", true, false, None);
        let menu = Menu::new();
        menu.append_items(&[
            &shuffle,
            &as_in_the_tray(TrayAction::Previous)?,
            &as_in_the_tray(TrayAction::PlayPause)?,
            &as_in_the_tray(TrayAction::Next)?,
            &repeat,
        ])
        .map_err(|_| "its lines could not be made")?;
        Ok(Self {
            shuffle,
            repeat,
            _shown: dock_menu::DockMenu::new(menu)?,
        })
    }

    /// Shows what is on. A click turns the mark of its line by itself, before the core has said anything, so every line is set
    /// each time and not only when the core's answer differs from the last one.
    pub fn on_snapshot(&self, snapshot: &QueueSnapshot) {
        let marks = Marks::from_snapshot(snapshot);
        self.shuffle.set_checked(marks.shuffle);
        self.shuffle.set_enabled(marks.can_change);
        let (name, on) = repeat_line(marks.repeat);
        self.repeat.set_text(name);
        self.repeat.set_checked(on);
        self.repeat.set_enabled(marks.can_change);
    }
}

/// What a click on one of the two lines that are not in the tray menu asks for.
pub(crate) fn action(id: &str) -> Option<TrayAction> {
    match id {
        SHUFFLE_ID => Some(TrayAction::ToggleShuffle),
        REPEAT_ID => Some(TrayAction::CycleRepeat),
        _ => None,
    }
}

fn as_in_the_tray(wanted: TrayAction) -> Result<MenuItem, &'static str> {
    TRAY_MENU_ITEMS
        .iter()
        .find(|(_, _, action)| *action == wanted)
        .map(|(id, name, _)| MenuItem::with_id(id, name, true, None))
        .ok_or("the tray menu lacks a line of it")
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Marks {
    shuffle: bool,
    repeat: RepeatMode,
    /// The core takes neither while it is locked and says nothing back, so the mark that a click turned would stay wrong.
    can_change: bool,
}

impl Marks {
    fn from_snapshot(snapshot: &QueueSnapshot) -> Self {
        match snapshot {
            QueueSnapshot::Open {
                shuffle, repeat, ..
            } => Self {
                shuffle: *shuffle,
                repeat: *repeat,
                can_change: true,
            },
            QueueSnapshot::Locked { .. } => Self::default(),
        }
    }
}

/// The name of the line and whether it has a mark. The names of the two ways are those of the button on Windows.
fn repeat_line(mode: RepeatMode) -> (&'static str, bool) {
    match mode {
        RepeatMode::Off => ("Repeat", false),
        RepeatMode::All => ("Repeat: all", true),
        RepeatMode::One => ("Repeat: one song", true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::tests::open;

    // The menu itself needs the main thread, which tests do not have here: tests/mac_dock_menu.rs opens it.

    #[test]
    fn the_marks_in_the_dock_say_what_the_core_says() {
        assert_eq!(
            Marks::from_snapshot(&open(true, 0)),
            Marks {
                can_change: true,
                ..Marks::default()
            }
        );
        let mut on = open(false, 0);
        let QueueSnapshot::Open {
            shuffle, repeat, ..
        } = &mut on
        else {
            unreachable!();
        };
        (*shuffle, *repeat) = (true, RepeatMode::One);
        assert_eq!(
            Marks::from_snapshot(&on),
            Marks {
                shuffle: true,
                repeat: RepeatMode::One,
                can_change: true,
            }
        );
        assert_eq!(
            Marks::from_snapshot(&QueueSnapshot::Locked { rev: 2 }),
            Marks::default()
        );
    }

    #[test]
    fn repeat_in_the_dock_tells_its_two_ways_apart() {
        let lines = [RepeatMode::Off, RepeatMode::All, RepeatMode::One].map(repeat_line);
        assert_eq!(
            lines,
            [
                ("Repeat", false),
                ("Repeat: all", true),
                ("Repeat: one song", true)
            ]
        );
    }

    #[test]
    fn the_lines_of_the_dock_mean_what_the_buttons_on_windows_mean() {
        assert_eq!(action(SHUFFLE_ID), Some(TrayAction::ToggleShuffle));
        assert_eq!(action(REPEAT_ID), Some(TrayAction::CycleRepeat));
        for id in ["", "show", "quit", "now_playing"] {
            assert_eq!(action(id), None, "{id}");
        }
        // The tray menu has neither, so one id never means two things.
        for (id, _, _) in TRAY_MENU_ITEMS {
            assert_eq!(action(id), None, "{id}");
        }
    }
}
