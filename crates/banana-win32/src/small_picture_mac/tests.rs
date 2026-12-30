use super::*;
use std::{borrow::Cow, path::Path};

const ART: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../banana-library/tests/fixtures"
);
const JPEG: &[u8] = include_bytes!("../../../banana-library/tests/fixtures/art/cover64.jpg");

fn png(
    width: u32,
    height: u32,
    alpha: Option<u8>,
    profile: Option<&[u8]>,
    chunk: Option<([u8; 4], &[u8])>,
) -> Vec<u8> {
    let mut info = png::Info::with_size(width, height);
    info.color_type = if alpha.is_some() {
        png::ColorType::Rgba
    } else {
        png::ColorType::Rgb
    };
    info.icc_profile = profile.map(Cow::Borrowed);
    let mut bytes = Vec::new();
    let mut out = png::Encoder::with_info(&mut bytes, info)
        .unwrap()
        .write_header()
        .unwrap();
    if let Some((kind, data)) = chunk {
        out.write_chunk(png::chunk::ChunkType(kind), data).unwrap();
    }
    let pixel = match alpha {
        Some(alpha) => vec![172, 92, 35, alpha],
        None => vec![172, 92, 35],
    };
    out.write_image_data(&pixel.repeat((width * height) as usize))
        .unwrap();
    out.finish().unwrap();
    bytes
}

fn copy_size(bytes: &[u8], edge: u32) -> Option<(u32, u32)> {
    let jpeg = small_jpeg(bytes, edge)?;
    Some(headers::jpeg(&jpeg, 0)?.original)
}

#[test]
fn a_cover_shrinks_to_480_on_its_short_edge_without_growing() {
    for (width, height, expected) in [(900, 600, (720, 480)), (601, 900, (480, 719))] {
        assert_eq!(
            copy_size(&png(width, height, None, None, None), 480),
            Some(expected)
        );
    }
    assert_eq!(copy_size(JPEG, 32), Some((32, 32)));
    assert_eq!(copy_size(&png(480, 900, None, None, None), 480), None);
    assert_eq!(copy_size(&png(4097, 600, None, None, None), 480), None);
    assert_eq!(copy_size(JPEG, 0), None);
}

#[test]
fn a_png_keeps_fully_opaque_pixels_and_refuses_special_chunks() {
    assert_eq!(
        copy_size(&png(640, 600, Some(255), None, None), 480),
        Some((512, 480))
    );
    assert_eq!(copy_size(&png(640, 600, Some(254), None, None), 480), None);
    for chunk in [
        (*b"acTL", &b"\0\0\0\x02\0\0\0\0"[..]),
        (*b"cICP", &[1, 13, 0, 1]),
        (*b"eXIf", b"II*\0"),
        (*b"gAMA", &1u32.to_be_bytes()),
    ] {
        let bytes = png(640, 600, None, None, Some(chunk));
        assert!(headers::read(&bytes, 480).is_none(), "{:?}", chunk.0);
    }
}

#[test]
fn the_jpeg_uses_the_same_profile_and_colour() {
    let p3 = autoreleasepool(|_| {
        NSColorSpace::displayP3ColorSpace()
            .ICCProfileData()
            .unwrap()
            .to_vec()
    });
    let original = png(640, 600, None, Some(&p3), None);
    let jpeg = small_jpeg(&original, 480).unwrap();
    assert_eq!(headers::jpeg(&jpeg, 0).unwrap().profile, Some(p3));
    autoreleasepool(|_| {
        let rgb = NSColorSpace::sRGBColorSpace();
        let sample = |bytes: &[u8]| {
            let image = NSBitmapImageRep::imageRepWithData(&NSData::with_bytes(bytes)).unwrap();
            let color = image
                .colorAtX_y(image.pixelsWide() / 3, image.pixelsHigh() / 3)
                .unwrap()
                .colorUsingColorSpace(&rgb)
                .unwrap();
            [
                color.redComponent(),
                color.greenComponent(),
                color.blueComponent(),
            ]
        };
        for (before, after) in sample(&original).into_iter().zip(sample(&jpeg)) {
            assert!((before - after).abs() <= 0.02, "{before} → {after}");
        }
    });
}

#[test]
fn the_jpeg_checks_its_format_orientation_and_scan_count() {
    let frame = JPEG
        .windows(2)
        .position(|mark| mark == [0xff, 0xc0])
        .unwrap();
    let mut cmyk = JPEG.to_vec();
    cmyk[frame + 9] = 4;
    assert!(headers::read(&cmyk, 32).is_none());
    let mut too_wide = JPEG.to_vec();
    too_wide[frame + 7..frame + 9].copy_from_slice(&4097u16.to_be_bytes());
    assert!(headers::read(&too_wide, 32).is_none());

    let mut exif =
        b"\xff\xe1\0\x22Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x01\0\0\0\0\0\0\0"
            .to_vec();
    let add_exif = |block: &[u8]| [&JPEG[..2], block, &JPEG[2..]].concat();
    assert!(headers::read(&add_exif(&exif), 32).is_some());
    exif[28] = 6;
    assert!(headers::read(&add_exif(&exif), 32).is_none());

    let scan = JPEG
        .windows(2)
        .position(|mark| mark == [0xff, 0xda])
        .unwrap();
    let before = &JPEG[..scan];
    let pixels = &JPEG[scan..JPEG.len() - 2];
    let with_scans = |scans| [before, &pixels.repeat(scans), b"\xff\xd9"].concat();
    assert!(headers::read(&with_scans(100), 32).is_some());
    assert!(headers::read(&with_scans(101), 32).is_none());
    assert!(headers::read(&JPEG[..JPEG.len() - 3], 32).is_none());
}

#[test]
fn a_gif_with_a_jpeg_name_is_rejected() {
    let file =
        std::env::temp_dir().join(format!("banana-cover-mismatch-{}.jpg", std::process::id()));
    std::fs::write(&file, b"GIF89a\x80\x02\x80\x02").unwrap();
    let bytes = std::fs::read(&file).unwrap();
    std::fs::remove_file(file).unwrap();
    assert!(headers::read(&bytes, 480).is_none());
    assert!(small_jpeg(&bytes, 480).is_none());
}

#[test]
fn only_pictures_in_the_library_fixtures_get_copies() {
    let mut copied = Vec::new();
    for folder in ["hostile", "good", "art"] {
        for entry in std::fs::read_dir(Path::new(ART).join(folder)).unwrap() {
            let entry = entry.unwrap();
            let bytes = std::fs::read(entry.path()).unwrap();
            if let Some(size) = copy_size(&bytes, 10) {
                assert_eq!(size.0.min(size.1), 10);
                copied.push(entry.file_name().into_string().unwrap());
            }
        }
    }
    copied.sort();
    assert_eq!(copied, ["cover64.jpg", "cover64.png", "png_named.flac"]);
}

#[test]
#[ignore = "run alone while measuring worker memory"]
fn the_worker_can_make_300_large_copies_in_a_row() {
    let original = png(3001, 3001, None, None, None);
    let jpeg = small_jpeg(&original, 3000).unwrap();
    drop(original);
    std::thread::Builder::new()
        .name("banana-small-art".into())
        .spawn(move || {
            for _ in 0..300 {
                assert_eq!(copy_size(&jpeg, 480), Some((480, 480)));
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn a_jpeg_may_have_bytes_after_its_end() {
    let original = small_jpeg(JPEG, 32).unwrap();
    let padded = [JPEG, b"cover notes after EOI"].concat();
    assert_eq!(small_jpeg(&padded, 32).unwrap(), original);
}

#[test]
fn a_png_may_have_bytes_after_its_end() {
    let image = png(640, 600, None, None, None);
    let original = small_jpeg(&image, 480).unwrap();
    let padded = [&image[..], b"cover notes after IEND"].concat();
    assert_eq!(small_jpeg(&padded, 480).unwrap(), original);
}

fn with_exif(tiff: &[u8]) -> Vec<u8> {
    let length = u16::try_from(2 + 6 + tiff.len()).unwrap().to_be_bytes();
    [
        &JPEG[..2],
        b"\xff\xe1",
        &length,
        b"Exif\0\0",
        tiff,
        &JPEG[2..],
    ]
    .concat()
}

#[test]
fn only_turned_jpeg_exif_prevents_the_copy() {
    assert_eq!(
        copy_size(&with_exif(b"not a TIFF directory"), 32),
        Some((32, 32))
    );
    for little in [true, false] {
        let mut tiff = if little {
            b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec()
        } else {
            b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01".to_vec()
        };
        tiff.extend([0; 8]);
        let orientation = if little { 18 } else { 19 };
        for value in [0, 1, 9] {
            tiff[orientation] = value;
            assert_eq!(
                copy_size(&with_exif(&tiff), 32),
                Some((32, 32)),
                "{little} {value}"
            );
        }
        for value in 2..=8 {
            tiff[orientation] = value;
            assert!(
                small_jpeg(&with_exif(&tiff), 32).is_none(),
                "{little} {value}"
            );
        }
    }
}

fn four_fields(width: u32, height: u32) -> Vec<u8> {
    let pixels: Vec<u8> = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x < width / 2, y < height / 2)))
        .flat_map(|field| match field {
            (true, true) => [255, 0, 0],
            (false, true) => [0, 255, 0],
            (true, false) => [0, 0, 255],
            (false, false) => [255, 255, 255],
        })
        .collect();
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgb);
    let mut out = encoder.write_header().unwrap();
    out.write_image_data(&pixels).unwrap();
    out.finish().unwrap();
    bytes
}

fn corners(image: &[u8]) -> [[f64; 3]; 4] {
    autoreleasepool(|_| {
        let rep = NSBitmapImageRep::imageRepWithData(&NSData::with_bytes(image)).unwrap();
        let x = rep.pixelsWide() / 4;
        let y = rep.pixelsHigh() / 4;
        [(x, y), (x * 3, y), (x, y * 3), (x * 3, y * 3)].map(|(x, y)| {
            let colour = rep.colorAtX_y(x, y).unwrap();
            [
                colour.redComponent(),
                colour.greenComponent(),
                colour.blueComponent(),
            ]
        })
    })
}

#[test]
fn four_corners_keep_their_colours_and_positions() {
    for (width, height) in [(960, 640), (640, 960), (640, 640)] {
        let png = four_fields(width, height);
        let before = corners(&png);
        for colour in [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.], [1., 1., 1.]] {
            assert!(
                before.iter().any(|&corner| similar_colour(corner, colour)),
                "{width}x{height} source: {colour:?} not among {before:?}"
            );
        }
        let jpeg = small_jpeg(&png, 480).unwrap();
        assert_eq!(
            headers::jpeg(&jpeg, 0).unwrap().original,
            (width * 3 / 4, height * 3 / 4)
        );
        for (wanted, got) in before.into_iter().zip(corners(&jpeg)) {
            assert!(
                similar_colour(got, wanted),
                "{width}x{height}: {got:?} != {wanted:?}"
            );
        }
        let smaller = small_jpeg(&jpeg, 320).unwrap();
        for (wanted, got) in before.into_iter().zip(corners(&smaller)) {
            assert!(
                similar_colour(got, wanted),
                "{width}x{height}: {got:?} != {wanted:?}"
            );
        }
    }
}

fn similar_colour(left: [f64; 3], right: [f64; 3]) -> bool {
    left.into_iter()
        .zip(right)
        .all(|(a, b)| (a - b).abs() <= 0.04)
}

#[test]
fn false_dimensions_and_damaged_bytes_do_not_break_the_codec() {
    let png = four_fields(720, 600);
    let jpeg = small_jpeg(&png, 520).unwrap();
    let stands = |image: &[u8]| {
        if let Some(copy) = small_jpeg(image, 100) {
            autoreleasepool(|_| {
                let rep = NSBitmapImageRep::imageRepWithData(&NSData::with_bytes(&copy)).unwrap();
                assert_eq!(rep.pixelsWide().min(rep.pixelsHigh()), 100);
                assert!(rep.colorAtX_y(25, 25).is_some());
            });
        }
    };
    let frame = jpeg
        .windows(2)
        .position(|mark| matches!(mark, [0xff, 0xc0..=0xc2]))
        .unwrap();
    for size in [[0xff; 4], [0x10, 0, 0x10, 0], [0, 1, 0x10, 0], [0; 4]] {
        let mut lying = jpeg.clone();
        lying[frame + 5..frame + 9].copy_from_slice(&size);
        stands(&lying);
    }
    for size in [[0xff; 8], [0, 0, 0x10, 0, 0, 0, 0x10, 0], [0; 8]] {
        let mut lying = png.clone();
        lying[16..24].copy_from_slice(&size);
        stands(&lying);
    }
    for whole in [&png[..], &jpeg[..]] {
        assert!(small_jpeg(whole, 100).is_some());
        for at in (0..whole.len()).step_by(whole.len() / 80) {
            stands(&whole[..at]);
            let mut damaged = whole.to_vec();
            damaged[at] ^= 0x55;
            stands(&damaged);
        }
    }
}
