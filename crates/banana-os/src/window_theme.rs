//! The window themes and their backgrounds. Each system paints its own window with them.

/// Window background for the dark theme, matching `--bg` in `ui/styles/tokens.css` (`#0E0D0B`).
pub const DARK_BACKGROUND: (u8, u8, u8, u8) = (14, 13, 11, 255);
/// Window background for the light theme, matching `--bg` in `ui/styles/tokens.css` (`#F7F3EA`).
pub const LIGHT_BACKGROUND: (u8, u8, u8, u8) = (247, 243, 234, 255);
/// Window background for the Blackout theme, matching `--bg` in `ui/js/logic/blackout.js` (`#000000`).
pub const BLACK_BACKGROUND: (u8, u8, u8, u8) = (0, 0, 0, 255);
/// Window background for the Christmas theme, matching `--bg` in `ui/js/logic/christmas.js` (`#0b1524`).
pub const CHRISTMAS_BACKGROUND: (u8, u8, u8, u8) = (11, 21, 36, 255);

/// Which palette the page asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Frame {
    #[default]
    Dark,
    Light,
    Black,
    Christmas,
}

impl Frame {
    /// The color the window shows around the page and until the page draws.
    pub const fn background(self) -> (u8, u8, u8, u8) {
        match self {
            Self::Dark => DARK_BACKGROUND,
            Self::Light => LIGHT_BACKGROUND,
            Self::Black => BLACK_BACKGROUND,
            Self::Christmas => CHRISTMAS_BACKGROUND,
        }
    }
}
