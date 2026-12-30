//! Make small local covers on the artwork worker using an offscreen AppKit bitmap.

use objc2::{
    AnyThread,
    rc::{Retained, autoreleasepool},
    runtime::AnyObject,
};
use objc2_app_kit::{
    NSBitmapImageFileType, NSBitmapImageRep, NSColorSpace, NSColorSpaceModel,
    NSDeviceRGBColorSpace, NSGraphicsContext, NSImageCompressionFactor, NSImageInterpolation,
    NSImageRepLoadStatus,
};
use objc2_foundation::{NSData, NSDictionary, NSNumber, NSPoint, NSRect, NSSize};

#[path = "small_picture_mac/headers.rs"]
mod headers;

pub fn small_jpeg(picture: &[u8], edge: u32) -> Option<Vec<u8>> {
    let checked = headers::read(picture, edge)?;
    autoreleasepool(|_| {
        // A decoder can still reject a structurally valid file. Objective-C exceptions need their own
        // catch, separate from the Rust panic guard on the artwork worker.
        // Ignore bytes after the end marker, as Windows' decoder does.
        objc2::exception::catch(|| copy(&picture[..checked.encoded_len], &checked))
            .ok()
            .flatten()
    })
}

fn copy(picture: &[u8], checked: &headers::Picture) -> Option<Vec<u8>> {
    let space = if let Some(profile) = &checked.profile {
        NSColorSpace::initWithICCProfileData(NSColorSpace::alloc(), &NSData::with_bytes(profile))?
    } else {
        NSColorSpace::sRGBColorSpace()
    };
    if space.colorSpaceModel() != NSColorSpaceModel::RGB {
        return None;
    }

    let source = NSBitmapImageRep::initForIncrementalLoad(NSBitmapImageRep::alloc());
    if source.incrementalLoadFromData_complete(&NSData::with_bytes(picture), true)
        != NSImageRepLoadStatus::Completed.0
        || !layout_matches(&source, checked.original)
        || !matches!(
            source.colorSpace().colorSpaceModel(),
            NSColorSpaceModel::RGB | NSColorSpaceModel::Gray
        )
    {
        return None;
    }

    let target = bitmap(checked.small)?.bitmapImageRepByRetaggingWithColorSpace(&space)?;
    if !layout_matches(&target, checked.small)
        || target.bitsPerPixel() != 32
        || target.bytesPerRow() != checked.small.0 as isize * 4
    {
        return None;
    }

    let size = NSSize::new(f64::from(checked.small.0), f64::from(checked.small.1));
    target.setSize(size);
    let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&target)?;
    let drawn = {
        let _previous = CurrentGraphicsContext(NSGraphicsContext::currentContext());
        NSGraphicsContext::setCurrentContext(Some(&context));
        context.setImageInterpolation(NSImageInterpolation::High);
        source.drawInRect(NSRect::new(NSPoint::ZERO, size))
    };
    if !drawn {
        return None;
    }

    let mut jpeg = encode(&target)?;
    let saved = headers::jpeg(&jpeg, 0)?;
    if saved.original != checked.small
        || (checked.profile.is_some() && saved.profile != checked.profile)
    {
        return None;
    }
    jpeg.truncate(saved.encoded_len);
    Some(jpeg)
}

fn layout_matches(rep: &NSBitmapImageRep, (width, height): (u32, u32)) -> bool {
    if rep.pixelsWide() != width as isize || rep.pixelsHigh() != height as isize || rep.isPlanar() {
        return false;
    }
    let bits = rep.bitsPerPixel();
    (1..=64).contains(&bits)
        && ((width as isize * bits + 7) / 8..=width as isize * 8 + 64).contains(&rep.bytesPerRow())
}

// The current context is local to this worker. Restore it even if a drawing call unwinds.
struct CurrentGraphicsContext(Option<Retained<NSGraphicsContext>>);

impl Drop for CurrentGraphicsContext {
    fn drop(&mut self) {
        NSGraphicsContext::setCurrentContext(self.0.as_deref());
    }
}

#[allow(unsafe_code)]
fn bitmap((width, height): (u32, u32)) -> Option<Retained<NSBitmapImageRep>> {
    let (width, height) = (isize::try_from(width).ok()?, isize::try_from(height).ok()?);
    // SAFETY: Null planes ask AppKit to own the memory. Both dimensions are positive and bounded,
    // with four 8-bit samples per pixel and exactly four bytes per pixel in each row.
    unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            width,
            height,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            width * 4,
            32,
        )
    }
}

#[allow(unsafe_code)]
fn encode(rep: &NSBitmapImageRep) -> Option<Vec<u8>> {
    let quality = NSNumber::numberWithDouble(0.9);
    let value: &AnyObject = &quality;
    // SAFETY: The AppKit key takes an NSNumber compression factor between zero and one.
    // The dictionary owns that number, and the bitmap owns its pixels.
    unsafe {
        let properties = NSDictionary::from_slices(&[NSImageCompressionFactor], &[value]);
        rep.representationUsingType_properties(NSBitmapImageFileType::JPEG, &properties)
    }
    .map(|data| data.to_vec())
}

#[cfg(test)]
#[path = "small_picture_mac/tests.rs"]
mod tests;
