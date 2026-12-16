//! System tray icon and menu (tray-icon 0.28.0, muda 0.22.2).
//!
//! The menu comes from `banana_os::TRAY_MENU_ITEMS`, so ids, labels and order
//! have one source. Events map back through `banana_os::tray_menu_id_to_action`.
//!
//! Integration surface for `main.rs`:
//!
//! 1. Call [`Tray::new`] once on the main thread, after the window exists and
//!    while the tao event loop is about to run. The tray window needs this
//!    thread's message loop.
//! 2. Keep the returned [`Tray`] alive for the whole run. Dropping it removes
//!    the icon.
//! 3. `dispatch` runs on the main thread, inside the window procedure of the
//!    tray's hidden window, so it must be cheap and must not block. Forward
//!    the action through the event loop proxy, and ignore the send result.
//!    The closure must never panic.
//! 4. [`Tray`] is not `Send` (it holds an `Rc`), so it lives on the main thread
//!    for its whole life and must not be moved into the core thread or the
//!    bridge. The only thing that leaves the main thread is the proxy.
//!
//! Failure policy: a tray failure is non-fatal. If [`Tray::new`] returns an
//! error, log the error text by name (no secrets are involved), continue
//! without a tray icon and keep the window usable. There is no tray exit code.
//!
//! `MenuEvent::set_event_handler` replaces any earlier handler. The
//! `TrayIconEvent::set_event_handler` slot is a `OnceLock`: only the first
//! call in a process takes effect, so a second `Tray::new` keeps the first
//! tray handler and its dispatch closure.

use banana_ipc::TrayActionWire;
use banana_os::{TRAY_MENU_ITEMS, TrayAction, tray_menu_id_to_action};
use std::sync::Arc;
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::shell::TRAY_ICON_ORDINAL;

const ICON_SIZE: u32 = 32;
/// The tray cut of the brand icon is drawn for 16 px.
const TRAY_ICON_PX: u32 = 16;
const TOOLTIP: &str = "Banana";

/// The tray icon. Keeps the native icon alive until it is dropped.
pub struct Tray {
    _icon: TrayIcon,
}

impl std::fmt::Debug for Tray {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tray").finish_non_exhaustive()
    }
}

impl Tray {
    /// Registers the event handlers, then builds the icon with its menu.
    /// Left clicks on the icon map to [`TrayAction::ShowWindow`]. The menu opens
    /// on right click. An `Err` is non-fatal for the app: log it and run without
    /// a tray icon (see the module docs).
    pub fn new(dispatch: impl Fn(TrayAction) + Send + Sync + 'static) -> Result<Self, String> {
        let dispatch = Arc::new(dispatch);

        let menu_dispatch = Arc::clone(&dispatch);
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            if let Some(action) = tray_menu_id_to_action(event.id.as_ref()) {
                menu_dispatch(action);
            }
        })));
        let click_dispatch = Arc::clone(&dispatch);
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if let Some(action) = tray_event_to_action(&event) {
                click_dispatch(action);
            }
        }));

        let menu = Menu::new();
        for (id, label) in menu_entries() {
            menu.append(&MenuItem::with_id(id, label, true, None))
                .map_err(|_| "Banana could not build its tray menu.".to_owned())?;
        }
        let icon = tray_icon_image()?;
        let tray = TrayIconBuilder::new()
            .with_icon(icon)
            .with_tooltip(TOOLTIP)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
            .map_err(|_| "Banana could not create its tray icon.".to_owned())?;
        Ok(Self { _icon: tray })
    }
}

/// The tray image: the dark tile embedded by `banana.rc` at 16x16, or the
/// built-in RGBA disc when the resource is missing, so a resource failure
/// never costs the user the tray.
fn tray_icon_image() -> Result<Icon, String> {
    Icon::from_resource(TRAY_ICON_ORDINAL, Some((TRAY_ICON_PX, TRAY_ICON_PX))).or_else(|_| {
        Icon::from_rgba(icon_rgba(), ICON_SIZE, ICON_SIZE)
            .map_err(|_| "Banana could not build its tray icon.".to_owned())
    })
}

/// Menu entries as (id, label), in display order.
pub fn menu_entries() -> impl Iterator<Item = (&'static str, &'static str)> {
    TRAY_MENU_ITEMS.iter().map(|(id, label, _)| (*id, *label))
}

/// Maps a tray action to its IPC wire name.
pub fn tray_to_wire(action: TrayAction) -> TrayActionWire {
    match action {
        TrayAction::ShowWindow => TrayActionWire::ShowWindow,
        TrayAction::PlayPause => TrayActionWire::PlayPause,
        TrayAction::Next => TrayActionWire::Next,
        TrayAction::Previous => TrayActionWire::Previous,
        TrayAction::Quit => TrayActionWire::Quit,
    }
}

/// A left button release on the icon shows the window. Everything else is ignored.
pub fn tray_event_to_action(event: &TrayIconEvent) -> Option<TrayAction> {
    match event {
        TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } => Some(TrayAction::ShowWindow),
        _ => None,
    }
}

/// 32x32 RGBA pixels: a yellow disc with a dark center, transparent outside.
pub fn icon_rgba() -> Vec<u8> {
    const YELLOW: [u8; 4] = [250, 204, 21, 255];
    const BROWN: [u8; 4] = [120, 80, 10, 255];
    const CLEAR: [u8; 4] = [0, 0, 0, 0];
    let mut rgba = Vec::with_capacity((ICON_SIZE * ICON_SIZE * 4) as usize);
    let size = ICON_SIZE as i32;
    for y in 0..size {
        for x in 0..size {
            // Pixel centers against the middle of the grid, in half pixels squared.
            let dx = 2 * x + 1 - size;
            let dy = 2 * y + 1 - size;
            let distance = dx * dx + dy * dy;
            let pixel = if distance <= 30 * 30 {
                if distance <= 12 * 12 { BROWN } else { YELLOW }
            } else {
                CLEAR
            };
            rgba.extend_from_slice(&pixel);
        }
    }
    rgba
}

#[cfg(test)]
mod tests {
    use super::*;
    use tray_icon::Rect;
    use tray_icon::TrayIconId;
    use tray_icon::dpi::PhysicalPosition;

    fn click(button: MouseButton, button_state: MouseButtonState) -> TrayIconEvent {
        TrayIconEvent::Click {
            id: TrayIconId::new("banana"),
            position: PhysicalPosition::new(0.0, 0.0),
            rect: Rect::default(),
            button,
            button_state,
        }
    }

    #[test]
    fn t_tray_actions_map_to_their_wire_names() {
        let cases = [
            (TrayAction::ShowWindow, TrayActionWire::ShowWindow),
            (TrayAction::PlayPause, TrayActionWire::PlayPause),
            (TrayAction::Next, TrayActionWire::Next),
            (TrayAction::Previous, TrayActionWire::Previous),
            (TrayAction::Quit, TrayActionWire::Quit),
        ];
        for (action, wire) in cases {
            assert_eq!(tray_to_wire(action), wire);
        }
    }

    #[test]
    fn t_menu_entries_follow_the_contract_order_and_map_back() {
        let entries: Vec<_> = menu_entries().collect();
        assert_eq!(
            entries,
            [
                ("show", "Show"),
                ("play_pause", "Play/Pause"),
                ("next", "Next"),
                ("previous", "Previous"),
                ("quit", "Quit"),
            ]
        );
        let actions: Vec<_> = entries
            .iter()
            .map(|(id, _)| tray_menu_id_to_action(id))
            .collect();
        assert_eq!(
            actions,
            [
                Some(TrayAction::ShowWindow),
                Some(TrayAction::PlayPause),
                Some(TrayAction::Next),
                Some(TrayAction::Previous),
                Some(TrayAction::Quit),
            ]
        );
        assert_eq!(tray_menu_id_to_action("unknown"), None);
        assert_eq!(tray_menu_id_to_action(""), None);
    }

    #[test]
    fn t_left_button_release_shows_the_window_and_other_clicks_do_nothing() {
        assert_eq!(
            tray_event_to_action(&click(MouseButton::Left, MouseButtonState::Up)),
            Some(TrayAction::ShowWindow)
        );
        for (button, state) in [
            (MouseButton::Left, MouseButtonState::Down),
            (MouseButton::Right, MouseButtonState::Up),
            (MouseButton::Middle, MouseButtonState::Up),
        ] {
            assert_eq!(tray_event_to_action(&click(button, state)), None);
        }
        let hover = TrayIconEvent::Enter {
            id: TrayIconId::new("banana"),
            position: PhysicalPosition::new(0.0, 0.0),
            rect: Rect::default(),
        };
        assert_eq!(tray_event_to_action(&hover), None);
    }

    #[test]
    fn t_icon_buffer_is_a_valid_two_tone_32x32_rgba_image() {
        let rgba = icon_rgba();
        assert_eq!(rgba.len(), 32 * 32 * 4);
        let pixel = |x: usize, y: usize| &rgba[(y * 32 + x) * 4..(y * 32 + x) * 4 + 4];
        assert_eq!(pixel(0, 0)[3], 0, "corner is transparent");
        assert_eq!(pixel(16, 16)[3], 255, "center is opaque");
        assert_ne!(
            pixel(16, 16),
            pixel(16, 3),
            "center and rim differ in color"
        );
        assert_eq!(pixel(16, 3)[3], 255, "rim is opaque");
        Icon::from_rgba(rgba, 32, 32).expect("tray-icon accepts the buffer");
    }
}
