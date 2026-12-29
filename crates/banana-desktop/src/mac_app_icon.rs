//! Banana's icon in the Dock. The Christmas theme brings its own, as `app_icon.rs` has it on the windows of Windows.
//!
//! Only this run of Banana draws it, into its own tile in the Dock. The app on the disk stays as it was signed, so the usual
//! icon is there again once Banana ends, and Finder never shows another one.

use banana_os::Frame;
use objc2::{AllocAnyThread, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSAutoresizingMaskOptions, NSImage, NSImageView};
use objc2_foundation::NSData;
use std::io::Cursor;

/// The largest tile in the Dock is 128 points, so this art has a pixel for each of the screen's.
const FROZEN: &[u8] = include_bytes!(
    "../../../assets/brand/seasonal/christmas-ice/app-icons/png/icon-frozen-256.png"
);
/// The art fills its picture. Icons on a Mac have a margin of 100 in 1024 around the tile, also Banana's usual one
/// (tools/macos/package.sh). For 256 pixels of tile that is this much.
const MARGIN: usize = 31;
const RGBA: usize = 4;

/// Which icon the Dock shows. It starts with the app's own.
#[derive(Debug, Default)]
pub struct DockIcon {
    christmas: bool,
}

impl DockIcon {
    /// Shows the icon for the window's theme. The error is a fixed name for the log.
    pub fn follow(&mut self, frame: Frame) -> Result<(), &'static str> {
        self.follow_with(frame, draw)
    }

    /// `draw` hears only of a change. One that failed is tried again with the next theme.
    fn follow_with(
        &mut self,
        frame: Frame,
        draw: impl FnOnce(bool) -> Result<(), &'static str>,
    ) -> Result<(), &'static str> {
        let christmas = frame == Frame::Christmas;
        if self.christmas != christmas {
            draw(christmas)?;
            self.christmas = christmas;
        }
        Ok(())
    }
}

/// Puts the frozen icon in the Dock, or takes it away. Without a view of its own the tile shows the app's icon.
fn draw(christmas: bool) -> Result<(), &'static str> {
    let main = MainThreadMarker::new().ok_or("dock icon thread")?;
    let tile = NSApplication::sharedApplication(main).dockTile();
    if christmas {
        let picture = with_margin(FROZEN).ok_or("dock icon image")?;
        let image = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(&picture))
            .ok_or("dock icon image")?;
        let view = NSImageView::imageViewWithImage(&image, main);
        view.setFrameSize(tile.size());
        view.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        tile.setContentView(Some(&view));
    } else {
        tile.setContentView(None);
    }
    tile.display();
    Ok(())
}

/// The square picture `art` as a PNG with the clear margin around it. `None` when it is no such picture.
fn with_margin(art: &[u8]) -> Option<Vec<u8>> {
    let mut reader = png::Decoder::new(Cursor::new(art)).read_info().ok()?;
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut pixels).ok()?;
    let is_as_expected = info.width == info.height
        && (info.color_type, info.bit_depth) == (png::ColorType::Rgba, png::BitDepth::Eight);
    if !is_as_expected {
        return None;
    }

    let side = usize::try_from(info.width).ok()?;
    let wide = side + 2 * MARGIN;
    let mut picture = vec![0; wide * wide * RGBA];
    for (y, row) in pixels.chunks_exact(side * RGBA).enumerate() {
        let start = ((y + MARGIN) * wide + MARGIN) * RGBA;
        picture[start..start + row.len()].copy_from_slice(row);
    }

    let size = u32::try_from(wide).ok()?;
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, size, size);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(&picture).ok()?;
    writer.finish().ok()?;
    Some(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dock_changes_only_with_christmas_and_a_failed_change_is_tried_again() {
        let mut icon = DockIcon::default();
        let mut drawn = Vec::new();
        let mut follow = |frame, works: bool| {
            icon.follow_with(frame, |christmas| {
                drawn.push(christmas);
                if works { Ok(()) } else { Err("dock") }
            })
        };
        // The app's own icon is there already.
        follow(Frame::Dark, true).unwrap();
        follow(Frame::Light, true).unwrap();
        assert_eq!(follow(Frame::Christmas, false), Err("dock"));
        follow(Frame::Christmas, true).unwrap();
        follow(Frame::Christmas, true).unwrap();
        assert_eq!(follow(Frame::Light, false), Err("dock"));
        follow(Frame::Dark, true).unwrap();
        follow(Frame::Black, true).unwrap();
        assert_eq!(drawn, [true, true, false, false]);
    }

    #[test]
    fn the_frozen_icon_has_the_margin_of_the_usual_one() {
        let open = |file: &[u8]| {
            let mut reader = png::Decoder::new(Cursor::new(file)).read_info().unwrap();
            let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
            let side = reader.next_frame(&mut pixels).unwrap().width as usize;
            (side, pixels)
        };
        let (art_side, art) = open(FROZEN);
        let (side, picture) = open(&with_margin(FROZEN).unwrap());
        assert_eq!((art_side, side), (256, 256 + 2 * MARGIN));
        // 824 of 1024, to half a pixel in 256.
        let usual = side as f64 * 824.0 / 1024.0;
        assert!((usual - art_side as f64).abs() < 0.5, "{usual}");

        for y in 0..side {
            for x in 0..side {
                let at = (y * side + x) * RGBA;
                let inside = |n: usize| (MARGIN..MARGIN + art_side).contains(&n);
                let expected = if inside(x) && inside(y) {
                    let from = ((y - MARGIN) * art_side + x - MARGIN) * RGBA;
                    &art[from..from + RGBA]
                } else {
                    &[0; RGBA]
                };
                assert_eq!(&picture[at..at + RGBA], expected, "{x} {y}");
            }
        }
        assert_eq!(with_margin(b"no picture"), None);
    }
}
