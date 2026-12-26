//! Banana's menu bar on macOS.
//!
//! macOS sends the shortcuts through the menus: without an Edit menu Cmd+C and Cmd+V do nothing in the page, and without
//! Quit Banana Cmd+Q does nothing either. Every item is one of the system's own actions, so there are no menu events to
//! handle. Close asks the window to close, as its red button does, and Quit lets the event loop save before it ends.

use tao::event_loop::EventLoopWindowTarget;
use tray_icon::menu::{self, AboutMetadata, Menu, PredefinedMenuItem, Submenu};

const APP: &str = "Banana";
const WINDOW: &str = "Window";

/// One line of a menu.
enum Line {
    /// The name on the screen and the system action behind it. The names are written out here because the library would
    /// use the name of the process, as in "Quit banana".
    Item(&'static str, fn(Option<&str>) -> PredefinedMenuItem),
    Separator,
}

use Line::{Item, Separator};

/// The menus from left to right. macOS shows the first one under the app's name.
const MENUS: [(&str, &[Line]); 3] = [
    (
        APP,
        &[
            Item("About Banana", about),
            Separator,
            Item("Hide Banana", PredefinedMenuItem::hide),
            Item("Hide Others", PredefinedMenuItem::hide_others),
            Item("Show All", PredefinedMenuItem::show_all),
            Separator,
            Item("Quit Banana", PredefinedMenuItem::quit),
        ],
    ),
    (
        "Edit",
        &[
            Item("Undo", PredefinedMenuItem::undo),
            Item("Redo", PredefinedMenuItem::redo),
            Separator,
            Item("Cut", PredefinedMenuItem::cut),
            Item("Copy", PredefinedMenuItem::copy),
            Item("Paste", PredefinedMenuItem::paste),
            Item("Select All", PredefinedMenuItem::select_all),
        ],
    ),
    (
        WINDOW,
        &[
            Item("Minimize", PredefinedMenuItem::minimize),
            Item("Zoom", PredefinedMenuItem::zoom),
            Item("Toggle Full Screen", PredefinedMenuItem::fullscreen),
            Separator,
            Item("Close", PredefinedMenuItem::close_window),
        ],
    ),
];

/// Builds the menus and puts them in the menu bar. Keep the menu until Banana ends: dropping it empties the bar.
///
/// It asks for the event loop only because the loop must be there first. tao has to be the one that creates the app
/// object, and the menus can only be made on the loop's thread.
pub fn install<T: 'static>(_event_loop: &EventLoopWindowTarget<T>) -> menu::Result<Menu> {
    let bar = Menu::new();
    let mut window = None;
    for (title, lines) in MENUS {
        let submenu = Submenu::new(title, true);
        for line in lines {
            submenu.append(&match line {
                Item(name, action) => action(Some(name)),
                Separator => PredefinedMenuItem::separator(),
            })?;
        }
        bar.append(&submenu)?;
        if title == WINDOW {
            window = Some(submenu);
        }
    }
    bar.init_for_nsapp();
    // macOS lists the open windows in this menu. It has to come after `init_for_nsapp`: before that the call does nothing.
    if let Some(window) = window {
        window.set_as_windows_menu_for_nsapp();
    }
    Ok(bar)
}

fn about(name: Option<&str>) -> PredefinedMenuItem {
    PredefinedMenuItem::about(name, Some(about_panel()))
}

/// What the About panel shows. The icon and the copyright come from the app's own files.
fn about_panel() -> AboutMetadata {
    AboutMetadata {
        name: Some(APP.into()),
        version: Some(env!("CARGO_PKG_VERSION").into()),
        ..AboutMetadata::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menus_and_their_lines_are_in_order() {
        let names = MENUS.map(|(title, lines)| {
            let lines = lines.iter().map(|line| match line {
                Item(name, _) => *name,
                Separator => "-",
            });
            (title, lines.collect::<Vec<_>>())
        });
        let expected = [
            (
                "Banana",
                vec![
                    "About Banana",
                    "-",
                    "Hide Banana",
                    "Hide Others",
                    "Show All",
                    "-",
                    "Quit Banana",
                ],
            ),
            (
                "Edit",
                vec!["Undo", "Redo", "-", "Cut", "Copy", "Paste", "Select All"],
            ),
            (
                "Window",
                vec!["Minimize", "Zoom", "Toggle Full Screen", "-", "Close"],
            ),
        ];
        assert_eq!(names, expected);
    }

    /// Without a name the library writes its own on an item, and that one tells which action the item has. This needs no
    /// menu, so it can run off the main thread.
    #[test]
    fn every_name_has_the_action_it_promises() {
        let own_name =
            |action: fn(Option<&str>) -> PredefinedMenuItem| action(None).text().replace('&', "");
        // The library puts the name of the process where Banana's belongs.
        let quit = own_name(PredefinedMenuItem::quit);
        let process = quit.strip_prefix("Quit").unwrap();
        for line in MENUS.iter().flat_map(|(_, lines)| lines.iter()) {
            let Item(name, action) = line else { continue };
            let expected = match *name {
                "Close" => "Close Window".to_owned(),
                name => name.replace(" Banana", process),
            };
            assert_eq!(own_name(*action), expected, "{name}");
        }
    }

    #[test]
    fn the_about_panel_shows_banana_and_its_version() {
        let panel = about_panel();
        assert_eq!(panel.name.as_deref(), Some("Banana"));
        assert_eq!(panel.version.as_deref(), Some(env!("CARGO_PKG_VERSION")));
    }
}
