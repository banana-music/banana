//! What `tray.rs` puts in the menu bar of a Mac, from the same art as in the Windows tray and at the same moments: the dark
//! tile, the yellow one while music plays, and the frozen one with the Christmas theme.
//!
//! The dark tile is a template image: macOS draws it in black or white, whichever the menu bar asks for, as it does with the
//! icons beside it. A template has a shape and no colors, so the bars on the tile are holes in it. The other two say
//! something with their color, so they keep it.

use std::io::Cursor;
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

/// The art has this many pixels on each side.
const SIZE: u32 = 32;
/// Pixels for one point, so the icon is 16 points high, as Apple's own are, and sharp on every screen.
const SCALE: f64 = 2.0;
/// How red the tile is at most, and how red its bars are. That is what tells them apart.
const TILE_RED: u32 = 26;
const BAR_RED: u32 = 255;

const DARK: &[u8] = include_bytes!("../../../assets/brand/app-icons/png/dark/icon-dark-32.png");
const YELLOW: &[u8] =
    include_bytes!("../../../assets/brand/app-icons/png/yellow/icon-yellow-32.png");
const FROZEN: &[u8] =
    include_bytes!("../../../assets/brand/seasonal/christmas-ice/app-icons/png/icon-frozen-32.png");

/// Gives a new icon its first look, before any music plays.
pub(crate) fn first(
    builder: TrayIconBuilder,
    christmas: bool,
) -> Result<TrayIconBuilder, &'static str> {
    let icon = image(false, christmas)?;
    Ok(if is_template(false, christmas) {
        builder.with_icon_templated(icon)
    } else {
        builder.with_icon(icon)
    })
}

pub(crate) fn show(tray: &TrayIcon, playing: bool, christmas: bool) -> Result<(), &'static str> {
    let icon = Some(image(playing, christmas)?);
    let shown = if is_template(playing, christmas) {
        tray.set_icon_templated(icon)
    } else {
        tray.set_icon(icon)
    };
    shown.map_err(|_| "TrayIcon::set_icon")
}

/// Whether macOS picks the color.
fn is_template(playing: bool, christmas: bool) -> bool {
    !playing && !christmas
}

fn image(playing: bool, christmas: bool) -> Result<Icon, &'static str> {
    pixels(playing, christmas)
        .and_then(|pixels| Icon::from_rgba_with_scale(pixels, SIZE, SIZE, SCALE).ok())
        .ok_or("tray icon image")
}

fn pixels(playing: bool, christmas: bool) -> Option<Vec<u8>> {
    let art = if christmas {
        FROZEN
    } else if playing {
        YELLOW
    } else {
        DARK
    };
    let mut pixels = decode(art)?;
    if is_template(playing, christmas) {
        cut_out_the_bars(&mut pixels);
    }
    Some(pixels)
}

/// The art as RGBA, or `None` when it is not what [`SIZE`] says.
fn decode(art: &[u8]) -> Option<Vec<u8>> {
    let mut reader = png::Decoder::new(Cursor::new(art)).read_info().ok()?;
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut pixels).ok()?;
    let is_as_expected = (info.width, info.height) == (SIZE, SIZE)
        && (info.color_type, info.bit_depth) == (png::ColorType::Rgba, png::BitDepth::Eight);
    is_as_expected.then_some(pixels)
}

/// Makes the dark tile black and its bars clear. Their soft edges are half of each and stay soft.
fn cut_out_the_bars(pixels: &mut [u8]) {
    for pixel in pixels.chunks_exact_mut(4) {
        let (red, alpha) = (u32::from(pixel[0]), u32::from(pixel[3]));
        let tile = (BAR_RED - red).min(BAR_RED - TILE_RED);
        let alpha = alpha * tile / (BAR_RED - TILE_RED);
        pixel.copy_from_slice(&[0, 0, 0, u8::try_from(alpha).unwrap_or(u8::MAX)]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(pixels: &[u8], x: usize, y: usize) -> [u8; 4] {
        let start = (y * SIZE as usize + x) * 4;
        pixels[start..start + 4].try_into().unwrap()
    }

    /// The middle of the tallest bar, the tile above it and the corner outside the tile.
    const BAR: (usize, usize) = (16, 11);
    const TILE: (usize, usize) = (16, 4);
    const CORNER: (usize, usize) = (0, 0);

    #[test]
    fn the_quiet_icon_is_a_black_tile_with_its_bars_cut_out() {
        let pixels = pixels(false, false).unwrap();
        assert!(is_template(false, false));
        // A template counts only by how solid it is. A color in it would be a mistake.
        assert!(pixels.chunks_exact(4).all(|pixel| pixel[..3] == [0, 0, 0]));
        assert_eq!(at(&pixels, TILE.0, TILE.1)[3], 255);
        assert_eq!(at(&pixels, CORNER.0, CORNER.1)[3], 0);
        assert!(at(&pixels, BAR.0, BAR.1)[3] < 16);
        // Both can be told apart at a glance: the bars are neither a dot nor most of the tile.
        let clear = (4..28)
            .flat_map(|y| (3..29).map(move |x| (x, y)))
            .filter(|(x, y)| at(&pixels, *x, *y)[3] < 128)
            .count();
        assert!((60..200).contains(&clear), "{clear}");
    }

    #[test]
    fn the_icon_has_its_own_color_while_music_plays_and_at_christmas() {
        assert!(!is_template(true, false));
        let playing = pixels(true, false).unwrap();
        assert_eq!(playing, decode(YELLOW).unwrap());
        let [red, _, blue, alpha] = at(&playing, TILE.0, TILE.1);
        assert!(alpha == 255 && red > 200 && blue < 120, "it is yellow");

        // As on Windows, Christmas stands in for both.
        let frozen = decode(FROZEN).unwrap();
        for playing in [false, true] {
            assert!(!is_template(playing, true));
            assert_eq!(pixels(playing, true).unwrap(), frozen);
        }
        assert_ne!(playing, frozen);
    }

    #[test]
    fn every_icon_can_be_made_and_art_of_another_size_cannot() {
        for (playing, christmas) in [(false, false), (true, false), (false, true), (true, true)] {
            assert!(image(playing, christmas).is_ok(), "{playing} {christmas}");
        }
        let other = include_bytes!("../../../assets/brand/app-icons/png/dark/icon-dark-16.png");
        assert_eq!(decode(other), None);
        assert_eq!(decode(b"no picture"), None);
    }
}
